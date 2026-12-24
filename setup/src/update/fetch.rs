//! First half, in the server's account: finds the newest release, fetches it, checks it, and hands it over.
//! It changes nothing on the PC, so it may be ended at any time.

use std::{
    fs,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail};
use platform::{Os, files};
use serde::Deserialize;

use super::{
    apply::MAX_UNPACKED,
    last::{Ending, Last},
    plan::{self, Phase, Plan},
    spoken,
};
use crate::{
    archive, download,
    record::Record,
    release::{self, version_key},
    server::Server,
    settings::Settings,
    signature,
    system::{Said, Say, SystemSetup},
};

pub const LATEST: &str = "https://api.github.com/repos/p4v1c/gamecore/releases/latest";
/// Several times what a release weighs today.
const MAX_BYTES: u64 = 2_000_000_000;
const MAX_TEXT: u64 = 1_000_000;
const LOOK_EVERY: Duration = Duration::from_millis(300);
/// For the second half to unpack the release and try it, on the slowest disk.
const PREPARING: Duration = Duration::from_secs(600);

#[derive(Debug)]
pub struct Request {
    /// Where GitHub describes the newest release.
    pub latest: String,
    /// Installs the same version again.
    pub is_forced: bool,
    /// How long a game may still be played before the update gives up.
    pub patience: Duration,
}

impl Default for Request {
    fn default() -> Self {
        Self { latest: LATEST.to_owned(), is_forced: false, patience: Duration::from_secs(300) }
    }
}

#[derive(Debug, Deserialize)]
struct Release {
    #[serde(default)]
    tag_name: String,
    #[serde(default)]
    assets: Vec<Asset>,
}

#[derive(Debug, Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    size: u64,
    /// GitHub's own: `sha256:<hex>`.
    #[serde(default)]
    digest: Option<String>,
}

/// `false`: there is nothing newer. When it comes back with `true` the second half has everything it needs
/// and GameCore is about to stop.
pub fn update(system: &dyn SystemSetup, request: &Request, say: Say) -> Result<bool> {
    let (os, state) = (system.facts().os, system.state_dir());
    let settings = installed(system)?;
    if Plan::read(&state)?.is_some_and(|plan| plan.phase == Phase::Swapping) {
        bail!("another update was cut before its end: restart the PC, which puts it right, then try again");
    }
    let current = release::version_in(&settings.root)?.unwrap_or_default();
    let found = download::text(&request.latest, MAX_TEXT)?;
    let found: Release = serde_json::from_str(&found).context("GitHub's answer is not a release")?;
    say(Said::Line(format!("Installed: {}. Newest: {}.", spoken(&current), spoken(&found.tag_name))));
    if version_key(&found.tag_name) <= version_key(&current) && !request.is_forced {
        say(Said::Line("GameCore is up to date.".to_owned()));
        return Ok(false);
    }

    let archive = system.download_dir().join(release::asset(os));
    let fetched = fetch(&found, os, &archive, say);
    let handed = fetched.and_then(|()| {
        wait_for_the_game(&Server::new(settings.port), request.patience, say)?;
        follow(&state, say, || system.hand_over(&archive))
    });
    // The second half has its own copy.
    for left in [archive.clone(), signature_of(&archive)] {
        let _ = fs::remove_file(left);
    }
    handed?;
    say(Said::Line(format!(
        "GameCore {} is ready. The console restarts by itself to install it; if it does not come back, the version before does.",
        spoken(&found.tag_name)
    )));
    Ok(true)
}

/// The newest release, checked and unpacked in `folder`: for an installer that came without one.
pub fn unpacked(system: &dyn SystemSetup, latest: &str, folder: &Path, say: Say) -> Result<PathBuf> {
    let os = system.facts().os;
    let (archive, tree) = (folder.join(release::asset(os)), folder.join("release"));
    let found = download::text(latest, MAX_TEXT)
        .context("the newest GameCore cannot be asked for: is this PC connected to the internet?")?;
    let found: Release = serde_json::from_str(&found).context("GitHub's answer is not a release")?;
    plan::remove(&tree)?;
    let done = fetch(&found, os, &archive, say).and_then(|()| {
        fs::create_dir_all(&tree)?;
        need_room(&tree, archive::unpacked_size(&archive)?)?;
        say(Said::Line("Unpacking...".to_owned()));
        archive::unpack(&archive, &tree, 0, MAX_UNPACKED)?;
        release::check(&tree, os, Some(&found.tag_name))
    });
    for left in [&archive, &signature_of(&archive)] {
        let _ = fs::remove_file(left);
    }
    if done.is_err() {
        let _ = plan::remove(&tree);
    }
    done.map(|_| tree)
}

/// The install the record describes: nobody guesses which folder to replace, nor takes it from the caller.
pub fn installed(system: &dyn SystemSetup) -> Result<Settings> {
    let state = system.state_dir();
    let Some(settings) = Settings::installed(&Record::open(&state)?, &system.facts())? else {
        bail!("{} does not say where GameCore is installed: run the installer once", state.display());
    };
    if settings.root.join(".git").exists() {
        bail!("{} is a source checkout: update it with git", settings.root.display());
    }
    Ok(settings)
}

pub fn signature_of(archive: &Path) -> PathBuf {
    let mut name = archive.as_os_str().to_owned();
    name.push(".sig");
    name.into()
}

/// Only of an archive whose signature was checked.
pub fn version_of(archive: &Path) -> Result<String> {
    Ok(String::from_utf8_lossy(&archive::read(archive, release::VERSION)?).trim().to_owned())
}

fn fetch(found: &Release, os: Os, archive: &Path, say: Say) -> Result<()> {
    let name = release::asset(os);
    let asset = |wanted: &str| found.assets.iter().find(|asset| asset.name == wanted);
    let Some(wanted) = asset(name) else { bail!("release {} has no {name}", found.tag_name) };
    let text = |suffix: &str| match asset(&format!("{name}{suffix}")) {
        Some(asset) => download::text(&asset.browser_download_url, 4096),
        None => bail!("release {} has no {name}{suffix}: it cannot be checked", found.tag_name),
    };
    let sum = expected_sum(&text(".sha256")?, wanted.digest.as_deref())?;
    let signed = text(".sig")?;
    signature::check(name, &sum, &signed)?;

    let folder = archive.parent().context("the archive has no folder")?;
    fs::create_dir_all(folder).with_context(|| folder.display().to_string())?;
    need_room(folder, wanted.size)?;
    say(Said::Line(format!("Downloading {name}...")));
    if download::to_file(&wanted.browser_download_url, archive, MAX_BYTES, say)? != sum {
        let _ = fs::remove_file(archive);
        bail!("the download does not match its published SHA-256");
    }
    // Another one would be offered, and installed, again and again.
    let version = version_of(archive)?;
    if version != found.tag_name {
        bail!("the archive says {version}, the release says {}", found.tag_name);
    }
    say(Said::Line("The download is whole, and signed by GameCore.".to_owned()));
    files::write_atomically(&signature_of(archive), signed.trim().as_bytes()).map_err(download::full_disk)
}

/// The two published ones must agree: one of them alone is easier to replace.
fn expected_sum(published: &str, digest: Option<&str>) -> Result<String> {
    let sum = published.split_whitespace().next().unwrap_or_default().to_lowercase();
    if sum.len() != 64 || !sum.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        bail!("the published SHA-256 is not one");
    }
    if let Some(digest) = digest.and_then(|digest| digest.strip_prefix("sha256:"))
        && digest.to_lowercase() != sum
    {
        bail!("the two published SHA-256 disagree");
    }
    Ok(sum)
}

pub fn need_room(folder: &Path, bytes: u64) -> Result<()> {
    let free = files::disk_space(folder).with_context(|| folder.display().to_string())?.free;
    if free < bytes {
        bail!(
            "not enough room on the disk of {}: {} MB are needed, {} MB are free",
            folder.display(),
            bytes / 1_000_000,
            free / 1_000_000
        );
    }
    Ok(())
}

/// The player decides when a game ends: what is not saved in it would be lost.
fn wait_for_the_game(server: &Server, patience: Duration, say: Say) -> Result<()> {
    let end = Instant::now() + patience;
    let Some(name) = server.running_game() else { return Ok(()) };
    say(Said::Line(format!("{name} is running. Close it, and the update goes on.")));
    while server.running_game().is_some() {
        if Instant::now() > end {
            bail!("{name} is still running. Close it, then start the update again");
        }
        thread::sleep(LOOK_EVERY);
    }
    Ok(())
}

/// Starts the second half, and says what it says until it is about to stop GameCore, and this with it.
fn follow(state: &Path, say: Say, start: impl FnOnce() -> Result<()>) -> Result<()> {
    let log = super::log_file(state);
    let mut read = fs::metadata(&log).map_or(0, |found| found.len());
    // The end of another day's update is not the end of this one.
    let before = Last::read(state);
    start()?;
    let end = Instant::now() + PREPARING;
    loop {
        // Asked before the log is read: its last lines are then never missed.
        let has_begun = Plan::read(state).ok().flatten().is_some_and(|plan| plan.phase == Phase::Swapping);
        let last = Last::read(state).filter(|last| Some(last) != before.as_ref());
        say_new_lines(&log, &mut read, say);
        match last {
            Some(last) if last.result == Ending::Installed => return Ok(()),
            Some(last) => bail!("{}", last.detail),
            None if has_begun => return Ok(()),
            None if Instant::now() > end => bail!("the update was handed over and gave no sign of life"),
            None => thread::sleep(LOOK_EVERY),
        }
    }
}

fn say_new_lines(log: &Path, from: &mut u64, say: Say) {
    let mut text = Vec::new();
    let read = fs::File::open(log).and_then(|mut file| {
        // The second half begins a new one when it has grown too long.
        if file.metadata()?.len() < *from {
            *from = 0;
        }
        file.seek(SeekFrom::Start(*from))?;
        file.read_to_end(&mut text)
    });
    if read.is_err() {
        return;
    }
    // A line still being written waits for its end.
    let whole = text.iter().rposition(|byte| *byte == b'\n').map_or(0, |at| at + 1);
    for line in String::from_utf8_lossy(text.get(..whole).unwrap_or_default()).lines() {
        // After the date.
        say(Said::Line(line.split_once("  ").map_or(line, |(_, words)| words).to_owned()));
    }
    *from += whole as u64;
}

#[cfg(test)]
mod tests;
