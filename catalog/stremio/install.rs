//! Stremio for Windows, by its own installer, without a question. The address and the checksum are those that
//! its own updater reads.

use std::{env, fs, path::Path, time::Duration};

use platform::{Hive, Installers, files};
use serde_json::Value;

use super::{end_running, program};
use crate::{
    App,
    emulators::{
        archive,
        web::{self, Expected},
    },
    foundation::{Error, errors::Result},
};

const NEWEST: &str = "https://www.strem.io/updater/check?product=stremio-shell-ng&arch=x86_64";
const FILES: &str = "https://dl.strem.io/";
const SETUP_LIMIT: Duration = Duration::from_secs(600);
/// It would also start Stremio, put it on the desktop and take the torrents.
const SETUP: [&str; 5] = [
    "/VERYSILENT",
    "/SUPPRESSMSGBOXES",
    "/NORESTART",
    "/NOICONS",
    "/MERGETASKS=!runapp,!desktopicon,!assoctorrent",
];
/// The build that is there, by its checksum.
const RECEIPT: &str = "gamecore-build.txt";
/// In the registry of whoever installed it, or opened it.
const KEYS: [&str; 4] = [
    r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{DD3870DA-AF3C-4C73-B010-72944AB610C6}_is1",
    r"Software\Classes\stremio",
    r"Software\Classes\Stremio5.Url",
    r"Software\Stremio5",
];
/// The values under them that name a place, and the one without a name.
const PLACES: [&str; 5] = ["", "InstallLocation", "UninstallString", "DisplayIcon", "ApplicationIcon"];

pub fn install(app: &App, say: &mut dyn FnMut(&str)) -> Result<()> {
    let (url, checksum) = newest(app)?;
    let program = program(app);
    let folder = app.paths.emulators().join("stremio");
    let receipt = folder.join(RECEIPT);
    if program.is_file() && files::read_shared(&receipt).is_ok_and(|text| text == checksum.as_bytes()) {
        say("Stremio is up to date");
        return Ok(());
    }
    let downloads = app.paths.emulators().join(".downloads");
    fs::create_dir_all(&downloads)?;
    let setup = downloads.join("StremioSetup.exe");
    web::download(app, &url, &setup, Expected { sha256: Some(&checksum), magic: Some(b"MZ") }, say)?;
    end_running(&*app.machine.session_tools);
    say("installing Stremio");
    let mut place = std::ffi::OsString::from("/DIR=");
    place.push(&folder);
    let args: Vec<_> = SETUP.iter().map(Into::into).chain([place]).collect();
    let ran = app.machine.installers.run(&setup, &args, SETUP_LIMIT);
    // Kept by an antivirus that still reads it, the file is no failure.
    let _ = fs::remove_file(&setup);
    let code = ran.map_err(|error| Error::conflict(format!("its installer did not run: {error}")))?;
    if code != 0 || !program.is_file() {
        return Err(Error::conflict(format!("its installer ended with code {code}")));
    }
    // `/NOICONS` leaves this one. Opened from there, Stremio has no keyboard and another account.
    if let Some(folder) = env::var_os("APPDATA") {
        let _ =
            fs::remove_file(Path::new(&folder).join(r"Microsoft\Windows\Start Menu\Programs\Stremio.lnk"));
    }
    files::write_atomically(&receipt, checksum.as_bytes())?;
    Ok(())
}

/// The address and the SHA-256 of the installer of today.
fn newest(app: &App) -> Result<(String, String)> {
    let unreadable = || Error::conflict("Stremio's updater gave an answer GameCore cannot read");
    let read = |address: &str| -> Result<Value> {
        serde_json::from_slice(&web::page(app, address)?).map_err(|_| unreadable())
    };
    let theirs = |url: &Value| -> Result<String> {
        let url = url.as_str().ok_or_else(unreadable)?;
        if url.starts_with(FILES) {
            return Ok(url.to_owned());
        }
        Err(Error::conflict("Stremio's updater sends somewhere else than to the file server of Stremio"))
    };
    let about = read(&theirs(read(NEWEST)?.get("versionDesc").unwrap_or(&Value::Null))?)?;
    let files = about.get("files").and_then(Value::as_array).ok_or_else(unreadable)?;
    let is_ours = |file: &&Value| file.get("os").and_then(Value::as_str) == Some("windows");
    let build = files.iter().find(is_ours).ok_or_else(unreadable)?;
    let checksum = build.get("checksum").and_then(Value::as_str).unwrap_or_default().to_lowercase();
    // Without it the installer would run unchecked.
    if checksum.len() != 64 || !checksum.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(unreadable());
    }
    Ok((theirs(build.get("url").unwrap_or(&Value::Null))?, checksum))
}

/// Its own uninstaller is not run: it opens a web page, even when told to be silent.
pub fn remove(app: &App) -> Result<()> {
    let folder = app.paths.emulators().join("stremio");
    end_running(&*app.machine.session_tools);
    archive::clear(&folder);
    if folder.exists() {
        return Err(Error::conflict("some of the files of Stremio are in use"));
    }
    let installers = &*app.machine.installers;
    // The owner may have a Stremio of his own, which stays.
    let ours = format!("{}\\", folder.display()).to_lowercase();
    for person in installers.keys(Hive::Users, "").unwrap_or_default() {
        for key in KEYS.map(|key| format!(r"{person}\{key}")) {
            if names(installers, &key, &ours)
                && let Err(error) = installers.forget_key(Hive::Users, &key)
            {
                log::warn!("{key} stays in the registry: {error}");
            }
        }
    }
    Ok(())
}

fn names(installers: &dyn Installers, key: &str, folder: &str) -> bool {
    let is_there = |name: &str| {
        installers.value(Hive::Users, key, name).is_some_and(|value| value.to_lowercase().contains(folder))
    };
    PLACES.into_iter().any(is_there)
        || installers
            .keys(Hive::Users, key)
            .unwrap_or_default()
            .iter()
            .any(|inside| names(installers, &format!(r"{key}\{inside}"), folder))
}

#[cfg(test)]
mod tests {
    use platform::Os;
    use serde_json::json;
    use sha2::{Digest, Sha256};

    use super::*;
    use crate::packs::testing::shipped;

    const ABOUT: &str = "https://dl.strem.io/stremio-shell-ng/v1/version.json";
    const SETUP_FILE: &str = "https://dl.strem.io/stremio-shell-ng/v1/StremioSetup.exe";

    fn publish(app: &App, url: &str, checksum: &str) {
        let web = &app.emulators.web;
        web.tell(NEWEST, vec![Ok(json!({"versionDesc": ABOUT}).to_string().into_bytes())]);
        let files = json!({"files": [{"os": "macos"}, {"os": "windows", "url": url, "checksum": checksum}]});
        web.tell(ABOUT, vec![Ok(files.to_string().into_bytes())]);
        web.tell(SETUP_FILE, vec![Ok(b"MZ setup".to_vec())]);
    }

    fn checksum() -> String {
        Sha256::digest(b"MZ setup").iter().map(|byte| format!("{byte:02x}")).collect()
    }

    #[test]
    fn stremio_is_installed_once_from_its_own_server() {
        let server = shipped(Os::Windows);
        let app = &server.app;
        let pc = app.machine.fake.as_ref().unwrap();
        let runs = || pc.calls().iter().filter(|call| call.contains("run StremioSetup.exe")).count();
        for (url, checksum) in [
            ("https://evil.example/StremioSetup.exe", checksum()),
            (SETUP_FILE, String::new()),
            (SETUP_FILE, "0".repeat(64)),
        ] {
            publish(app, url, &checksum);
            install(app, &mut |_| {}).unwrap_err();
        }
        assert_eq!(runs(), 0);
        publish(app, SETUP_FILE, &checksum());
        pc.happen("installer", &json!({"signer": null, "makes": program(app)})).unwrap();
        install(app, &mut |_| {}).unwrap();
        assert!(program(app).is_file());
        let mut said = Vec::new();
        install(app, &mut |line| said.push(line.to_owned())).unwrap();
        assert_eq!(said, ["Stremio is up to date"]);
    }

    #[test]
    fn removed_it_leaves_nothing_of_ours_and_all_of_the_owners() {
        let server = shipped(Os::Windows);
        let app = &server.app;
        let pc = app.machine.fake.as_ref().unwrap();
        let folder = app.paths.emulators().join("stremio");
        fs::create_dir_all(&folder).unwrap();
        fs::write(program(app), "").unwrap();
        let open = |person: &str, folder: &str| {
            let key = format!(r"{person}\Software\Classes\stremio\shell\open\command");
            let value = format!("\"{folder}\\stremio-shell-ng.exe\" \"%1\"");
            pc.happen("registry", &json!({"hive": "Users", "key": key, "name": "", "value": value})).unwrap();
        };
        open("S-1", &folder.to_string_lossy());
        open("S-2", r"C:\Users\x\Stremio");
        remove(app).unwrap();
        assert!(!folder.exists());
        let has = |person: &str| !app.machine.installers.keys(Hive::Users, person).unwrap().is_empty();
        assert_eq!((has("S-1"), has("S-2")), (false, true));
    }
}
