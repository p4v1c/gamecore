//! Steam for Windows, by the installer of Valve, without a question.
//!
//! Valve publishes no checksum and replaces the file in place: what is checked is the signature Windows itself
//! trusts, and that it is Valve's.

use std::{fs, path::Path, time::Duration};

use platform::{Hive, files};

use super::client::{self, Steam};
use crate::{
    App,
    emulators::web::{self, Expected},
    foundation::{Error, errors::Result},
    packs::processes::family,
};

/// The link of store.steampowered.com/about.
const URL: &str = "https://cdn.akamai.steamstatic.com/client/installer/SteamSetup.exe";
const SIGNER: &str = "Valve Corp.";
const SETUP_LIMIT: Duration = Duration::from_secs(600);
/// 336 MB in December 2026.
const FIRST_START_LIMIT: Duration = Duration::from_secs(900);
const AUTOSTART: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

pub fn install(app: &App, say: &mut dyn FnMut(&str)) -> Result<()> {
    let installers = &*app.machine.installers;
    if client::find(installers).is_some() {
        say("Steam is already installed");
        return Ok(());
    }
    let folder = app.paths.emulators().join(".downloads");
    fs::create_dir_all(&folder)?;
    let setup = folder.join("SteamSetup.exe");
    web::download(app, URL, &setup, Expected { magic: Some(b"MZ"), ..Expected::default() }, say)?;
    let ran = run(app, &setup, say);
    // Kept by an antivirus that still reads it, the file is no failure.
    let _ = fs::remove_file(&setup);
    ran?;
    let program =
        client::find(installers).ok_or_else(|| Error::conflict("its installer ended without Steam"))?;
    // Whatever fails from here, Steam is installed: its tile does the rest.
    say("downloading the rest of Steam, a few minutes");
    let is_ready = first_start(app, &program);
    say(if is_ready { "Steam is ready" } else { "Steam will finish its download when its tile first opens" });
    // Here it starts with its tile, not with the PC.
    if let Err(error) = installers.forget_value(Hive::User, AUTOSTART, "Steam") {
        log::warn!("Steam still starts with the PC: {error}");
    }
    Ok(())
}

fn run(app: &App, setup: &Path, say: &mut dyn FnMut(&str)) -> Result<()> {
    let installers = &*app.machine.installers;
    let failed = |error: platform::Error| Error::conflict(format!("its installer did not run: {error}"));
    let signer = installers.signer(setup).map_err(failed)?;
    if signer.as_deref() != Some(SIGNER) {
        let by = signer.unwrap_or_else(|| "nobody".into());
        return Err(Error::conflict(format!("SteamSetup.exe is not signed by {SIGNER} but by {by}")));
    }
    say("installing Steam");
    match installers.run(setup, &["/S".into()], SETUP_LIMIT).map_err(failed)? {
        0 => Ok(()),
        code => Err(Error::conflict(format!("its installer ended with code {code}"))),
    }
}

/// Steam gets the rest of itself the first time it runs, in a small window made for a mouse: now, where nobody
/// sees it, and not from the tile.
fn first_start(app: &App, program: &Path) -> bool {
    let tools = &*app.machine.session_tools;
    let log = program.with_file_name("logs").join("bootstrap_log.txt");
    // What an older Steam said last.
    let _ = fs::remove_file(&log);
    let is_up = || tools.every_process().iter().any(|process| process.name == "steamwebhelper.exe");
    let mut is_over = || is_up() || app.stopping.is_cancelled() || has_failed(&log);
    if let Err(error) = app.machine.installers.run_unseen(program, "-silent", &mut is_over, FIRST_START_LIMIT)
    {
        log::warn!("the first start of Steam: {error}");
    }
    let limit = Duration::from_secs(60);
    let start = |args: &[&str]| {
        let args: Vec<_> = args.iter().map(Into::into).collect();
        app.machine.installers.run(program, &args, limit).map(drop).map_err(std::io::Error::other)
    };
    if is_up() && (Steam { tools, start: &start }).close() {
        return true;
    }
    for pid in family(&tools.every_process(), client::IMAGE) {
        tools.end(pid);
    }
    false
}

/// Its last word when it cannot get the rest, before a box that waits for a click.
fn has_failed(log: &Path) -> bool {
    let said = files::read_shared(log).unwrap_or_default();
    String::from_utf8_lossy(&said)
        .trim_end()
        .lines()
        .next_back()
        .is_some_and(|line| line.contains("] Error: "))
}
