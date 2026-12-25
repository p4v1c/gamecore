//! Linux: keeps Lutris ready. The newest GE-Proton beside its builds of Wine, and the fast options on where
//! nobody chose. Spec 07 §1.6.

use std::{
    collections::BTreeSet,
    fs::{self, File},
    io,
    path::{Path, PathBuf},
    sync::LazyLock,
    time::Duration,
};

use flate2::read::GzDecoder;
use platform::{PackageSource, files};
use regex::Regex;
use serde_json::{Value, json};
use tokio::time::sleep;

use super::{places::Places, settings};
use crate::{
    App,
    emulators::{
        archive,
        builds::Source,
        web::{self, Expected},
    },
    foundation::{Error, PackId, errors::Result, worker::Slow},
    launch,
    packs::{self, Install},
};

const REPOSITORY: &str = "GloriousEggroll/proton-ge-custom";
/// There is one for each kind of processor.
const SUFFIX: &str = "-x86_64";
const ENDING: &str = ".tar.gz";
/// The archive and what it holds are there together.
const ROOM: u64 = 3 << 30;
const KEPT: usize = 2;
const START: Duration = Duration::from_secs(60);
const DAY: Duration = Duration::from_secs(24 * 3600);
const LOOK_AGAIN: Duration = Duration::from_secs(60);
const LIMIT: Duration = Duration::from_secs(3 * 3600);

static TAG: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"^GE-Proton(\d+)-(\d+)$").ok());

pub async fn keep_ready(app: App) {
    sleep(START).await;
    loop {
        // Half a gigabyte never comes under a game.
        while launch::screen_taken(&app) {
            sleep(LOOK_AGAIN).await;
        }
        let of_worker = app.clone();
        let done = app.workers.run_slow(Slow::Downloads, LIMIT, move || prepare(&of_worker)).await;
        if let Err(error) = done {
            log::warn!("Lutris is not brought up to date: {}", error.words());
        }
        sleep(DAY).await;
    }
}

/// Nothing without Lutris.
pub fn prepare(app: &App) -> Result<()> {
    let pack = PackId::parse("lutris").and_then(|id| packs::pack(app, &id));
    let Some(Install::Flatpak { app_ids }) = pack.as_ref().and_then(|pack| pack.install.as_ref()) else {
        return Ok(());
    };
    let source = PackageSource::Flatpak { app_ids: app_ids.clone(), overrides: Vec::new() };
    if app.machine.packages.is_installed(&source) != Some(true) {
        return Ok(());
    }
    let Some(id) = app.machine.programs.installed_app(app_ids).ok().flatten() else { return Ok(()) };
    let home = &app.paths.roots().home;
    let places = Places::of(home, &id);
    // Where the Python edition wrote it: its builds are ours too.
    let state = home.join(".local/share/gamecore/lutris/state.json");
    let mut ours = read_state(&state);
    let wine = places.wine();
    let newest = bring_newest(app, &wine, &mut ours);
    let is_there = |tag: &&String| wine.join(tag).join("proton").is_file();
    let version = match &newest {
        Ok(tag) => Some(tag.clone()),
        Err(_) => ours.iter().filter(is_there).max_by_key(|tag| number(tag)).cloned(),
    };
    write_state(&state, &ours)?;
    settings::write_defaults(&places.config, version.as_deref(), &ours, &app.paths.roots().data)?;
    for tag in too_old(&ours, &places.config) {
        log::info!("{tag}: a newer one took its place");
        archive::clear(&wine.join(&tag));
        ours.remove(&tag);
    }
    write_state(&state, &ours)?;
    newest.map(drop)
}

fn read_state(path: &Path) -> BTreeSet<String> {
    let state: Value = files::read_shared(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    let tags = state.get("proton").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str);
    // They are names of folders that are deleted one day.
    tags.filter(|tag| number(tag).is_some()).map(str::to_owned).collect()
}

fn write_state(path: &Path, ours: &BTreeSet<String>) -> Result<()> {
    if read_state(path) == *ours {
        return Ok(());
    }
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    let mut tags: Vec<&String> = ours.iter().collect();
    tags.sort_by_key(|tag| number(tag));
    Ok(files::write_atomically(path, json!({"proton": tags}).to_string().as_bytes())?)
}

fn number(tag: &str) -> Option<(u32, u32)> {
    let found = TAG.as_ref()?.captures(tag)?;
    Some((found.get(1)?.as_str().parse().ok()?, found.get(2)?.as_str().parse().ok()?))
}

/// The name of the newest build, which is there after this.
fn bring_newest(app: &App, wine: &Path, ours: &mut BTreeSet<String>) -> Result<String> {
    let source = Source::Github {
        repo: REPOSITORY.into(),
        asset: format!("GE-Proton*{SUFFIX}{ENDING}"),
        tag: "latest".into(),
        sha256: None,
    };
    let build = source.resolve(app)?;
    let tag = build.name.strip_suffix(ENDING).and_then(|name| name.strip_suffix(SUFFIX)).unwrap_or_default();
    let Some(sha256) = build.sha256.as_deref().filter(|_| number(tag).is_some()) else {
        return Err(Error::conflict(format!("{} comes without a checksum", build.name)));
    };
    if wine.join(tag).join("proton").is_file() {
        return Ok(tag.to_owned());
    }
    fs::create_dir_all(wine)?;
    archive::need_room(wine, ROOM)?;
    let work = Work::new(wine)?;
    let file = work.0.join(&build.name);
    let expected = Expected { sha256: Some(sha256), magic: None };
    web::download(app, &build.url, &file, expected, &mut |line| log::debug!("{line}"))?;
    unpack(&file, &work.0, tag)?;
    // One that is there without its program was cut short, or taken apart by hand.
    let place = wine.join(tag);
    if place.exists() {
        archive::clear(&place);
    }
    fs::rename(work.0.join(format!("{tag}{SUFFIX}")), &place)?;
    log::info!("{tag} is there for the PC games");
    ours.insert(tag.to_owned());
    Ok(tag.to_owned())
}

/// Hidden from Lutris, and gone at the end whatever happens.
struct Work(PathBuf);

impl Work {
    fn new(wine: &Path) -> io::Result<Self> {
        let folder = wine.join(".gamecore-proton");
        if folder.exists() {
            archive::clear(&folder);
        }
        fs::create_dir_all(&folder)?;
        Ok(Self(folder))
    }
}

impl Drop for Work {
    fn drop(&mut self) {
        archive::clear(&self.0);
    }
}

/// One folder with the name of the build, and nothing beside it.
fn unpack(file: &Path, folder: &Path, tag: &str) -> Result<()> {
    let top = format!("{tag}{SUFFIX}");
    let wrong = || Error::conflict(format!("{tag} is not an archive of one build"));
    let mut archive = tar::Archive::new(GzDecoder::new(File::open(file)?));
    for entry in archive.entries()? {
        let mut entry = entry?;
        // `unpack_in` leaves out what would be written elsewhere, also through a link.
        if !entry.path()?.starts_with(&top) || !entry.unpack_in(folder)? {
            return Err(wrong());
        }
    }
    if folder.join(&top).join("proton").is_file() { Ok(()) } else { Err(wrong()) }
}

/// Ours beyond the newest ones, but for one that a game was set to.
fn too_old(ours: &BTreeSet<String>, config: &Path) -> Vec<String> {
    let mut tags: Vec<&String> = ours.iter().collect();
    tags.sort_by_key(|tag| std::cmp::Reverse(number(tag)));
    tags.into_iter().skip(KEPT).filter(|tag| !is_named(config, tag)).cloned().collect()
}

/// `GE-Proton10-1` is not in `GE-Proton10-10`.
fn names(text: &str, tag: &str) -> bool {
    text.match_indices(tag).any(|(at, _)| {
        !text.get(at + tag.len()..).is_some_and(|rest| rest.starts_with(|next: char| next.is_ascii_digit()))
    })
}

/// What cannot be read may name it.
fn is_named(config: &Path, tag: &str) -> bool {
    ["games", "runners"].iter().any(|folder| {
        let entries = match fs::read_dir(config.join(folder)) {
            Ok(entries) => entries,
            Err(error) => return error.kind() != io::ErrorKind::NotFound,
        };
        entries.into_iter().any(|entry| {
            let Ok(path) = entry.map(|entry| entry.path()) else { return true };
            path.extension().is_some_and(|suffix| suffix == "yml")
                && files::read_shared(&path).map_or(true, |text| names(&String::from_utf8_lossy(&text), tag))
        })
    })
}

#[cfg(test)]
mod tests {
    use flate2::{Compression, write::GzEncoder};
    use platform::Os;
    use sha2::{Digest, Sha256};

    use super::*;
    use crate::{emulators::testing::pretend_installed, packs::testing};

    fn build(files: &[&str]) -> Vec<u8> {
        let mut tar = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::fast()));
        for name in files {
            let mut header = tar::Header::new_gnu();
            header.set_size(1);
            header.set_mode(0o755);
            // `append_data` refuses the names this must refuse too.
            header.as_mut_bytes()[..name.len()].copy_from_slice(name.as_bytes());
            header.set_cksum();
            tar.append(&header, &b"x"[..]).unwrap();
        }
        tar.into_inner().unwrap().finish().unwrap()
    }

    fn publish(app: &App, tag: &str, archive: Vec<u8>) {
        let name = format!("{tag}-x86_64.tar.gz");
        let url = format!("https://github.com/{REPOSITORY}/releases/download/{tag}/{name}");
        let digest: String = Sha256::digest(&archive).iter().map(|byte| format!("{byte:02x}")).collect();
        let release = json!({"tag_name": tag, "assets": [{"name": name, "browser_download_url": url,
            "size": archive.len(), "digest": format!("sha256:{digest}"), "created_at": "x"}]});
        let latest = format!("https://api.github.com/repos/{REPOSITORY}/releases/latest");
        app.emulators.web.tell(&latest, vec![Ok(release.to_string().into_bytes())]);
        app.emulators.web.tell(&url, vec![Ok(archive)]);
    }

    #[test]
    fn the_newest_proton_comes_and_the_oldest_goes() {
        let server = testing::shipped(Os::Linux);
        let app = &server.app;
        prepare(app).unwrap();
        assert!(app.emulators.web.asked().is_empty(), "Lutris is not installed");
        pretend_installed(app, &testing::id("lutris"));
        let places = Places::of(&app.paths.roots().home, "net.lutris.Lutris");
        let bring = |tag: &str| {
            publish(app, tag, build(&[&format!("{tag}-x86_64/proton")]));
            prepare(app).unwrap();
        };
        let is_there = |tag: &str| places.wine().join(tag).join("proton").is_file();
        let read = || fs::read_to_string(places.config.join("runners/wine.yml")).unwrap();
        bring("GE-Proton9-27");
        assert!(is_there("GE-Proton9-27") && read().contains("version: GE-Proton9-27"));
        app.emulators.web.asked();
        prepare(app).unwrap();
        assert_eq!(app.emulators.web.asked().len(), 1, "nothing is downloaded twice");
        fs::create_dir_all(places.config.join("games")).unwrap();
        fs::write(places.config.join("games/a.yml"), "wine:\n  version: GE-Proton9-27\n").unwrap();
        bring("GE-Proton10-1");
        bring("GE-Proton10-2");
        bring("GE-Proton10-10");
        assert!(read().contains("version: GE-Proton10-10"));
        let there = ["GE-Proton9-27", "GE-Proton10-1", "GE-Proton10-2", "GE-Proton10-10"].map(is_there);
        assert_eq!(there, [true, false, true, true], "a game is set to the first one");
        assert!(!places.wine().join(".gamecore-proton").exists());
    }

    #[test]
    fn an_archive_that_holds_anything_else_is_refused() {
        let server = testing::shipped(Os::Linux);
        let app = &server.app;
        pretend_installed(app, &testing::id("lutris"));
        let places = Places::of(&app.paths.roots().home, "net.lutris.Lutris");
        let good = "GE-Proton10-1-x86_64/proton";
        for files in [&[good, "other/x"][..], &[good, "GE-Proton10-1-x86_64/../../x"], &["x"], &[]] {
            publish(app, "GE-Proton10-1", build(files));
            assert!(prepare(app).is_err(), "{files:?}");
            assert_eq!(fs::read_dir(places.wine()).unwrap().count(), 0, "{files:?}");
        }
        let text = fs::read_to_string(places.config.join("runners/wine.yml")).unwrap();
        assert!(text.contains("esync: true") && !text.contains("version"));
    }
}
