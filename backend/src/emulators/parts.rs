//! One download in one folder of `emulators/`. Most programs are one part; RetroArch and each of its cores
//! are separate ones, so that a second console brings its core only.

use std::{
    collections::BTreeSet,
    fs::{self, File},
    path::{Path, PathBuf},
};

use zip::ZipArchive;

use super::{
    archive,
    builds::{self, Build, RETROARCH_UNUSED, Source},
    store::{self, Origin, Store},
    web::{self, Expected},
};
use crate::{
    App,
    foundation::{Error, errors::Result},
    packs::{Install, ProgramFolder},
};

const ZIP: &[u8] = b"PK";
const SEVENZ: &[u8] = b"7z\xbc\xaf\x27\x1c";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    /// Of its receipt.
    pub name: String,
    /// In the lines the player reads.
    pub label: String,
    /// Under `emulators/`.
    pub dir: String,
    /// The file that proves it is there, relative to `dir`.
    pub entry: String,
    pub source: Source,
    kind: PartKind,
    keep: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PartKind {
    Archive {
        /// Folders left out, at any depth.
        without: &'static [&'static str],
    },
    /// The download is the program, such as an AppImage. It starts with these bytes.
    Program(&'static [u8]),
}

const WHOLE: PartKind = PartKind::Archive { without: &[] };

/// `None`: the program does not come from an archive. The last one is what the console runs on: a core
/// rather than RetroArch.
pub fn parts_of(install: &Install) -> Result<Option<Vec<Part>>> {
    let part = match install {
        Install::Github { repo, asset, version, sha256, program } => in_folder(
            program,
            Source::Github {
                repo: repo.clone(),
                asset: asset.clone(),
                tag: version.clone(),
                sha256: sha256.clone(),
            },
        ),
        Install::Url { url, version, sha256, program } => {
            in_folder(program, Source::Pinned(Build::pinned(url, version, sha256, 0)))
        }
        Install::GithubAsset { repo, asset, dest, magic, version, sha256, .. } => {
            let (dir, entry) = dest
                .rsplit_once('/')
                .ok_or_else(|| Error::conflict(format!("install.dest: {dest} has no folder of its own")))?;
            let source = release(repo, asset, version.as_deref(), sha256.as_deref());
            Part { kind: PartKind::Program(magic_of(magic)?), ..part(dir, entry, source) }
        }
        Install::GithubArchive { repo, asset, asset_pattern, dest, entrypoint, version, sha256, .. } => {
            let asset = asset_pattern.as_ref().unwrap_or(asset);
            part(dest, entrypoint, release(repo, asset, version.as_deref(), sha256.as_deref()))
        }
        Install::Retroarch { core } => {
            let whole = Part {
                kind: PartKind::Archive { without: RETROARCH_UNUSED },
                ..part("retroarch", "retroarch.exe", builds::retroarch())
            };
            let entry = format!("{core}_libretro.dll");
            let core = Part {
                name: format!("retroarch.core.{core}"),
                label: core.clone(),
                ..part("retroarch/cores", &entry, Source::Core(core.clone()))
            };
            return Ok(Some(vec![whole, core]));
        }
        Install::Flatpak { .. } | Install::Pacman { .. } | Install::Stremio {} => return Ok(None),
    };
    Ok(Some(vec![part]))
}

fn in_folder(program: &ProgramFolder, source: Source) -> Part {
    Part { keep: program.keep.clone(), ..part(&program.dir, &program.entry, source) }
}

fn release(repo: &str, asset: &str, version: Option<&str>, sha256: Option<&str>) -> Source {
    Source::Github {
        repo: repo.into(),
        asset: asset.into(),
        tag: version.unwrap_or("latest").into(),
        sha256: sha256.map(str::to_owned),
    }
}

fn part(dir: &str, entry: &str, source: Source) -> Part {
    let dir = dir.trim_end_matches('/');
    // One file per receipt, all in one folder.
    let name = dir.replace('/', ".");
    Part {
        label: name.clone(),
        name,
        dir: dir.into(),
        entry: entry.into(),
        source,
        kind: WHOLE,
        keep: Vec::new(),
    }
}

fn magic_of(name: &str) -> Result<&'static [u8]> {
    match name {
        "ELF" => Ok(b"\x7fELF"),
        "PK" => Ok(ZIP),
        "7z" => Ok(SEVENZ),
        _ => Err(Error::conflict(format!("install.magic: {name} is not known"))),
    }
}

impl Part {
    /// A page saved under the name of an AppImage is no program.
    pub fn is_present(&self, root: &Path) -> bool {
        let entry = root.join(&self.dir).join(&self.entry);
        match self.kind {
            PartKind::Archive { .. } => entry.is_file(),
            PartKind::Program(magic) => entry.is_file() && web::starts_with(&entry, magic),
        }
    }

    /// What is gone of it: an antivirus can delete a file months later.
    pub fn missing_files(&self, root: &Path) -> Result<Vec<PathBuf>> {
        let receipt = store::read_receipt(root, &self.name)?.unwrap_or_default();
        let files: BTreeSet<&String> = receipt.files.iter().chain([&self.entry]).collect();
        let folder = root.join(&self.dir);
        let is_there = |file: &String| {
            if *file == self.entry { self.is_present(root) } else { folder.join(file).is_file() }
        };
        let is_gone = |file: &&String| **file != builds::RETROARCH_DELETES && !is_there(file);
        Ok(files.into_iter().filter(is_gone).map(|file| folder.join(file)).collect())
    }

    /// Downloads, unpacks and puts in place. Gives the build that is there now.
    pub fn put(&self, app: &App, store: &Store, build: Build, say: &mut dyn FnMut(&str)) -> Result<Build> {
        let mut build = build;
        let mut file = self.download(app, store, &build, say)?;
        if !self.is_what_the_index_says(&file, &build) {
            // libretro rebuilds every morning, and its index follows: a minute later, or hours (seen on 2026-12-24).
            build = self.source.resolve(app)?;
            file = self.download(app, store, &build, say)?;
            if !self.is_what_the_index_says(&file, &build) {
                return Err(Error::conflict("its publisher is renewing it: try again in a few hours"));
            }
        }
        let staged = store.staging(&self.name);
        let staged = match self.kind {
            PartKind::Archive { without } => {
                say(&format!("unpacking {}", build.name));
                let unpacked = archive::unpack(&file, &staged, without)?;
                for program in &unpacked.programs {
                    app.machine.packages.allow_running(program)?;
                }
                unpacked.folder
            }
            PartKind::Program(_) => {
                archive::clear(&staged);
                fs::create_dir_all(&staged)?;
                platform::files::replace_file(&file, &staged.join(&self.entry))?;
                staged
            }
        };
        let _ = fs::remove_file(&file);
        let entry = staged.join(archive::safe_path(&self.entry)?);
        if !entry.is_file() {
            // Asked before anything moves: the version already there keeps working.
            return Err(Error::conflict(format!(
                "{} is not in {}, or an antivirus removed it",
                self.entry, build.name
            )));
        }
        app.machine.packages.allow_running(&entry)?;
        let origin = Origin {
            version: build.version.clone(),
            source_id: build.source_id.clone(),
            url: build.url.clone(),
        };
        store.commit(&self.name, &staged, &self.dir, origin, &self.keep)?;
        if !self.is_present(store.root()) {
            return Err(Error::conflict(format!("{} is missing after the install (antivirus?)", self.entry)));
        }
        Ok(build)
    }

    fn download(
        &self,
        app: &App,
        store: &Store,
        build: &Build,
        say: &mut dyn FnMut(&str),
    ) -> Result<PathBuf> {
        let folder = store.downloads();
        fs::create_dir_all(&folder)?;
        archive::need_room(&folder, build.size)?;
        let magic = match self.kind {
            PartKind::Program(magic) => Some(magic),
            PartKind::Archive { .. } if build.name.to_lowercase().ends_with(".zip") => Some(ZIP),
            PartKind::Archive { .. } if build.name.to_lowercase().ends_with(".7z") => Some(SEVENZ),
            PartKind::Archive { .. } => None,
        };
        let file = folder.join(&build.name);
        web::download(app, &build.url, &file, Expected { sha256: build.sha256.as_deref(), magic }, say)?;
        if build.sha256.is_none() && build.crc().is_none() {
            say(&format!("no published checksum for {}", build.name));
        }
        Ok(file)
    }

    /// A core comes without a hash, but its index has the CRC of what is in the archive: damage shows.
    fn is_what_the_index_says(&self, file: &Path, build: &Build) -> bool {
        let Some(crc) = build.crc() else { return true };
        let found = File::open(file).ok().and_then(|file| ZipArchive::new(file).ok()).and_then(|mut zip| {
            let only = zip.len() == 1;
            let entry = zip.by_index_raw(0).ok()?;
            let name = entry.name().ok()?.into_owned();
            Some(only && name == self.entry && entry.crc32() == crc)
        });
        found.unwrap_or(false)
    }
}
