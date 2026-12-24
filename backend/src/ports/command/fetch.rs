//! Downloads the game of a recipe in `ports/<id>`, unless this very version is there.
//!
//! Only files the archive brought are replaced or deleted: the receipt names them. The rest is the player's. A
//! run that is cut leaves a receipt without a hash, so the next one does it all again.
//
// ponytail: the store of `emulators` would undo a cut install. Its receipts are not those of the present
// `gamecore-port`, and a person runs this command and runs it again.

use std::{
    collections::HashSet,
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
    time::Duration,
};

use jiff::ZonedDateTime;
use platform::files;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use zip::ZipArchive;

use super::{Desk, recipes::Recipe, refused};
use crate::{
    emulators,
    foundation::{download::Fetch, errors::Result, text::size_text, url::Url},
    ports::permission::hex,
};

const RECEIPTS: &str = ".receipts";
const DOWNLOADS: &str = ".downloads";
const LOCK: &str = ".lock";
/// GitHub keeps the files of a release elsewhere.
const HOSTS: [&str; 3] =
    ["github.com", "objects.githubusercontent.com", "release-assets.githubusercontent.com"];
/// The largest of them, on a slow line.
const LIMIT: Duration = Duration::from_secs(2 * 3600);
const LARGEST: u64 = 4 << 30;
/// A PC misbehaves on a full disk.
const SPARE_ROOM: u64 = 200 << 20;

/// `.receipts/<id>.json`, as the present edition writes it.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Receipt {
    schema: u32,
    dir: String,
    version: String,
    /// Empty: not finished.
    sha256: String,
    installed_at: String,
    /// With `/`.
    files: Vec<String>,
    #[serde(flatten)]
    others: Map<String, Value>,
}

impl Desk<'_> {
    pub fn fetch(&mut self, id: &str, recipe: &Recipe, folder: &Path) -> Result<()> {
        let root = self.app.paths.ports();
        fs::create_dir_all(root.join(RECEIPTS))?;
        fs::create_dir_all(root.join(DOWNLOADS))?;
        // Let go by the system when this program ends.
        let lock = File::options().append(true).create(true).open(root.join(LOCK))?;
        lock.try_lock().map_err(|_| refused("another install is running"))?;

        let receipt = root.join(RECEIPTS).join(format!("{id}.json"));
        let before = read_receipt(&receipt)?;
        let is_there = before.as_ref().is_some_and(|before| before.sha256 == recipe.sha256);
        if !is_there || !folder.join(&recipe.entry).is_file() {
            let archive = root.join(DOWNLOADS).join(format!("{id}.zip"));
            self.download(recipe, &archive)?;
            self.say("unpacking, which can take a few minutes")?;
            let after = Receipt {
                schema: 1,
                dir: id.to_owned(),
                version: recipe.version.clone(),
                sha256: recipe.sha256.clone(),
                installed_at: ZonedDateTime::now().strftime("%Y-%m-%dT%H:%M:%S%:z").to_string(),
                ..Receipt::default()
            };
            install(&archive, folder, &receipt, before, after)?;
            fs::remove_file(&archive)?;
        }
        if !recipe.runtimes.is_empty() {
            let app = self.app;
            let mut say = |line: &str| drop(self.say(line));
            // The game may start without it, and only an administrator can install it.
            if let Err(error) = emulators::install_cpp_runtime(app, &root.join(DOWNLOADS), &mut say) {
                let why = error.words();
                self.say(format!("{why}. Get it yourself: https://aka.ms/vc14/vc_redist.x64.exe"))?;
            }
        }
        // At once: a second profile can only follow a save folder that exists.
        for save in &recipe.saves {
            fs::create_dir_all(folder.join(save))?;
        }
        for (name, content) in &recipe.files {
            let path = folder.join(name);
            if !path.exists() {
                fs::create_dir_all(path.parent().unwrap_or(folder))?;
                files::write_atomically(&path, &content_of(content)?)?;
            }
        }
        Ok(())
    }

    /// Nothing when a run that was cut had already brought the whole file.
    fn download(&mut self, recipe: &Recipe, archive: &Path) -> Result<()> {
        if sha256_of(archive).is_ok_and(|sha256| sha256 == recipe.sha256) {
            return Ok(());
        }
        let url = Url::new(recipe.url.clone());
        let fetch = Fetch { url: &url, headers: &[], limit: LIMIT, max_bytes: LARGEST, hosts: Some(&HOSTS) };
        let app = self.app;
        let mut next = 0;
        let brought = app.http.to_file(&fetch, archive, |done, total| {
            if let Some(total) = total.filter(|total| *total > 0 && done * 10 >= total * next) {
                let _ = self.say(format!("downloading: {} % of {}", done * 100 / total, size_text(total)));
                next = done * 10 / total + 1;
            }
            true
        });
        let sha256 =
            brought.map_err(|error| refused(format!("could not download {}: {error}", recipe.name)))?;
        if hex(&sha256) != recipe.sha256 {
            fs::remove_file(archive)?;
            return Err(refused("the download does not match its checksum"));
        }
        Ok(())
    }
}

fn content_of(content: &Value) -> Result<Vec<u8>> {
    if let Some(text) = content.as_str() {
        return Ok(text.as_bytes().to_vec());
    }
    let mut bytes = Vec::new();
    let style = serde_json::ser::PrettyFormatter::with_indent(b"    ");
    content.serialize(&mut serde_json::Serializer::with_formatter(&mut bytes, style))?;
    Ok(bytes)
}

fn sha256_of(file: &Path) -> io::Result<String> {
    let mut file = File::open(file)?;
    let mut hash = Sha256::new();
    let mut chunk = vec![0; 1 << 16];
    loop {
        let read = file.read(&mut chunk)?;
        let Some(bytes) = chunk.get(..read).filter(|bytes| !bytes.is_empty()) else { break };
        hash.update(bytes);
    }
    Ok(hex(&hash.finalize()))
}

/// `None`: never installed by GameCore. One that cannot be read is an error: without it a file of the player's
/// would pass for one of the archive's.
fn read_receipt(path: &Path) -> Result<Option<Receipt>> {
    match files::read_shared(path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|_| refused(format!("{} is damaged. Delete it, then try again.", path.display()))),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(refused(format!("{} could not be read: {error}", path.display()))),
    }
}

fn write_receipt(path: &Path, receipt: &Receipt) -> Result<()> {
    Ok(files::write_atomically(path, &serde_json::to_vec_pretty(receipt)?)?)
}

/// Unpacks the archive over the folder. The archive is the very file of the recipe, so its names are only
/// checked not to leave the folder.
fn install(
    archive: &Path,
    folder: &Path,
    receipt: &Path,
    before: Option<Receipt>,
    mut after: Receipt,
) -> Result<()> {
    let unpacked =
        |error: &dyn std::fmt::Display| refused(format!("the archive could not be unpacked: {error}"));
    let mut zip = ZipArchive::new(File::open(archive)?).map_err(|error| unpacked(&error))?;
    let entries = entries(&mut zip)?;
    let size: u64 = entries.iter().map(|entry| entry.size).sum();
    fs::create_dir_all(folder)?;
    let free = files::disk_space(folder)?.free;
    if free < size + SPARE_ROOM {
        return Err(refused(format!(
            "not enough room on the drive of the data folder: {} needed, {} free",
            size_text(size + SPARE_ROOM),
            size_text(free)
        )));
    }

    let old = before.as_ref().map(|before| before.files.clone()).unwrap_or_default();
    // Windows sees Lib/x.dll and lib/x.dll as one file.
    let identity = |path: &str| files::path_identity(Path::new(path));
    let was_ours: HashSet<String> = old.iter().map(|path| identity(path)).collect();
    // Without a receipt the folder was filled by hand: the names of the archive are ours.
    let is_players =
        |path: &str| before.is_some() && folder.join(path).exists() && !was_ours.contains(&identity(path));
    let put: Vec<&Entry> = entries.iter().filter(|entry| !is_players(&entry.path)).collect();
    let new: HashSet<String> = put.iter().map(|entry| identity(&entry.path)).collect();
    let gone: Vec<&String> = old.iter().filter(|path| !new.contains(&identity(path))).collect();
    for path in put.iter().map(|entry| &entry.path).chain(gone.iter().copied()) {
        refuse_running(&folder.join(path))?;
    }

    // From here on both the old names and the new ones are ours, and nothing is finished.
    let sha256 = std::mem::take(&mut after.sha256);
    after.files =
        put.iter().map(|entry| entry.path.clone()).chain(gone.iter().map(|path| (*path).clone())).collect();
    write_receipt(receipt, &after)?;
    for entry in &put {
        let path = files::long_path(&folder.join(&entry.path));
        fs::create_dir_all(path.parent().unwrap_or(folder))?;
        let mut file = zip.by_index(entry.index).map_err(|error| unpacked(&error))?;
        // Its checksum is looked at when it ends.
        files::copy_atomically(&mut file, &path).map_err(|error| unpacked(&error))?;
    }
    // A name of a receipt that leads out of the folder is not ours.
    for path in gone.into_iter().filter(|path| is_inside(path)) {
        files::remove_or_empty(&folder.join(path))?;
        // The folders it leaves empty. One that is not refuses. A link is the player's, who moved the folder to
        // another disk: Windows would remove it whatever it leads to.
        for parent in Path::new(path).ancestors().skip(1).filter(|parent| *parent != Path::new("")) {
            let parent = folder.join(parent);
            if files::is_link(&parent) || fs::remove_dir(&parent).is_err() {
                break;
            }
        }
    }
    after.sha256 = sha256;
    after.files = put.iter().map(|entry| entry.path.clone()).collect();
    after.files.sort();
    write_receipt(receipt, &after)
}

struct Entry {
    index: usize,
    /// With `/`, without the single folder most archives wrap everything in.
    path: String,
    size: u64,
}

fn entries(zip: &mut ZipArchive<File>) -> Result<Vec<Entry>> {
    let mut entries = Vec::new();
    for index in 0..zip.len() {
        let file = zip.by_index_raw(index)?;
        let path = file.name()?.replace('\\', "/");
        if file.is_dir() || path.ends_with('/') {
            continue;
        }
        if !is_inside(&path) || file.is_symlink() {
            return Err(refused(format!("the archive holds a file that is refused: {path:?}")));
        }
        entries.push(Entry { index, path, size: file.size() });
    }
    let top = entries.first().and_then(|entry| Some(format!("{}/", entry.path.split_once('/')?.0)));
    if let Some(top) = top.filter(|top| entries.iter().all(|entry| entry.path.starts_with(top))) {
        for entry in &mut entries {
            entry.path.drain(..top.len());
        }
    }
    Ok(entries)
}

fn is_inside(path: &str) -> bool {
    !files::names_another_place(path) && !path.split(['/', '\\']).any(|part| part.is_empty() || part == "..")
}

/// Windows opens no file of a running program for writing.
fn refuse_running(file: &PathBuf) -> Result<()> {
    let name = file.to_string_lossy().to_lowercase();
    let is_program = name.ends_with(".exe") || name.ends_with(".dll");
    if is_program && file.is_file() && File::options().write(true).open(file).is_err() {
        return Err(refused("it is running: close it first"));
    }
    Ok(())
}
