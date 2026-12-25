//! `gamecore check-packs`: what is wrong in a folder of packs, for whoever writes them. The server itself
//! only leaves out a pack it cannot read. Spec 07 §1.1, §4.

use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
    process::ExitCode,
    sync::LazyLock,
};

use platform::{Os, files, roots::Roots};
use regex::Regex;
use serde_json::Value;

use super::{
    Bios, Install, LaunchKind, Pack, PackOrigin, SeedPattern,
    loader::{Fault, Found, read_pack},
    merge::app_ids,
    seed::{BINARY, files_of},
};
use crate::foundation::{PackId, paths::Paths};

/// `gamecore check-packs [folder]`. Without a folder: the packs of the program.
pub fn check_command(args: &[String]) -> ExitCode {
    let folder = args.first().map_or_else(|| Paths::new(Roots::find()).shipped_packs(), PathBuf::from);
    match check(&folder) {
        Ok((0, _)) => {
            eprintln!("check-packs: no pack in {}", folder.display());
            ExitCode::FAILURE
        }
        Ok((count, problems)) if problems.is_empty() => {
            println!("check-packs: {count} pack(s) OK");
            ExitCode::SUCCESS
        }
        Ok((_, problems)) => {
            for problem in &problems {
                eprintln!("check-packs: {problem}");
            }
            eprintln!("\ncheck-packs: {} problem(s)", problems.len());
            ExitCode::FAILURE
        }
        Err(error) => {
            eprintln!("check-packs: {}: {error}", folder.display());
            ExitCode::FAILURE
        }
    }
}

/// How many packs there are, and one line per fault.
fn check(folder: &Path) -> io::Result<(usize, Vec<String>)> {
    let mut folders = Vec::new();
    for entry in fs::read_dir(folder)? {
        let path = entry?.path();
        let is_hidden = path.file_name().is_none_or(|name| name.to_string_lossy().starts_with(['_', '.']));
        if path.is_dir() && !is_hidden {
            folders.push(path);
        }
    }
    folders.sort();
    let [linux, windows] = [Os::Linux, Os::Windows].map(|system| on(system, &folders));
    // What is wrong on both is said once.
    let mut problems: Vec<String> = linux
        .iter()
        .map(|problem| if windows.contains(problem) { problem.clone() } else { format!("{problem} [linux]") })
        .collect();
    let of_windows = windows.iter().filter(|problem| !linux.contains(problem));
    problems.extend(of_windows.map(|problem| format!("{problem} [windows]")));
    problems.sort();
    Ok((folders.len(), problems))
}

struct Problems(Vec<String>);

impl Problems {
    fn add(&mut self, pack: impl std::fmt::Display, problem: impl std::fmt::Display) {
        self.0.push(format!("{pack}: {problem}"));
    }

    fn check(&mut self, is_right: bool, pack: &Pack, problem: &str) {
        if !is_right {
            self.add(&pack.id, problem);
        }
    }
}

fn on(system: Os, folders: &[PathBuf]) -> Vec<String> {
    let mut problems = Problems(Vec::new());
    let mut packs = BTreeMap::new();
    for folder in folders {
        if json_of(folder).is_ok_and(|json| written_for(&json).is_some_and(|only| only != system)) {
            continue;
        }
        match read_pack(folder, PackOrigin::Shipped, system) {
            Ok(Some(found)) => {
                packs.insert(found.pack.id.clone(), found);
            }
            Ok(None) => {}
            Err(fault) => {
                let name = folder.file_name().unwrap_or_default().to_string_lossy();
                let reason = match fault {
                    Fault::Held(error) => error.to_string(),
                    Fault::Wrong(reason) => reason,
                };
                problems.add(name, reason);
            }
        }
    }
    for found in packs.values() {
        let pack = &*found.pack;
        problems.check(found.logo().is_some(), pack, "no logo.png or logo.svg");
        check_consoles(pack, &mut problems);
        check_bios(pack, &mut problems);
        check_rights(pack, &mut problems);
        check_links(pack, &packs, &mut problems);
        match strings_of(&found.folder, system) {
            Ok(strings) => {
                check_app_ids(pack, &strings, &mut problems);
                if system == Os::Windows {
                    check_windows(pack, &strings, &mut problems);
                }
            }
            Err(error) => problems.add(&pack.id, error),
        }
        if let Err(error) = check_seed(found, system, &mut problems) {
            problems.add(&pack.id, format!("seed: {error}"));
        }
    }
    check_shared_places(&packs, &mut problems);
    problems.0
}

fn check_consoles(pack: &Pack, problems: &mut Problems) {
    let Some(roms) = &pack.roms else { return };
    let mut claimed: Vec<String> = Vec::new();
    for console in &roms.consoles {
        for extension in &console.extensions {
            let extension = extension.to_lowercase();
            if !roms.extensions.iter().any(|listed| listed.to_lowercase() == extension) {
                problems.add(&pack.id, format!("{}: {extension} is not in roms.extensions", console.id));
            }
            if claimed.contains(&extension) {
                problems.add(&pack.id, format!("{extension} is claimed by two consoles"));
            }
            claimed.push(extension);
        }
    }
}

fn check_bios(pack: &Pack, problems: &mut Problems) {
    let Some(Bios { files, any_file, .. }) = &pack.bios else { return };
    problems.check(files.is_empty() == any_file.is_some(), pack, "bios: one of files and anyFile");
}

/// What the Python editions ran or copied for a pack is code of its `hooks.rs` here. Named and not done, a
/// field would only look as if it were.
fn check_rights(pack: &Pack, problems: &mut Problems) {
    let has_ptrace = pack.host_access.as_ref().is_some_and(|access| access.ptrace);
    for (field, is_there) in [
        ("postInstall", !pack.post_install.is_empty()),
        ("services", !pack.services.is_empty()),
        ("sources", !pack.sources.is_empty()),
        ("files", !pack.files.is_empty()),
        ("secrets", !pack.secrets.is_empty()),
        ("hostAccess.ptrace", has_ptrace),
    ] {
        if is_there {
            problems.add(&pack.id, format!("{field}: nothing does it any more, write it in hooks.rs"));
        }
    }
}

/// `sharesEmulator` and `supersededBy` name the right packs. Only the owner writes the emulator's settings:
/// two would undo each other at every pad.
fn check_links(pack: &Pack, packs: &BTreeMap<PackId, Found>, problems: &mut Problems) {
    let of = |id: &PackId| packs.get(id).map(|found| &*found.pack);
    for next in &pack.superseded_by {
        let is_current = of(next).is_some_and(|next| next.superseded_by.is_empty());
        problems.check(is_current, pack, "supersededBy: not the name of a current pack");
    }
    let Some(owner) = &pack.shares_emulator else { return };
    let Some(owner) = of(owner).filter(|owner| owner.shares_emulator.is_none()) else {
        problems.add(&pack.id, "sharesEmulator: not the name of a pack that owns its emulator");
        return;
    };
    let is_same = pack.install == owner.install && pack.launch == owner.launch;
    problems.check(is_same, pack, "sharesEmulator: install or launch is not the owner's");
    let is_bare = pack.config.is_none() && pack.controllers.is_none() && pack.profile_saves.is_none();
    problems.check(is_bare, pack, "sharesEmulator: config, controllers and profileSaves are the owner's");
    let has_seed = packs.get(&pack.id).is_some_and(|found| found.folder.join("seed").exists());
    problems.check(!has_seed, pack, "sharesEmulator: seed is the owner's");
}

/// A launcher that spells an id out goes on starting it once `appIds` has moved past it.
fn check_app_ids(pack: &Pack, strings: &[String], problems: &mut Problems) {
    let ids = app_ids(pack);
    let has_token = strings.iter().any(|text| text.contains("@FLATPAK_") || text.contains("@APPID@"));
    problems.check(!has_token || !ids.is_empty(), pack, "a Flatpak token without install.appIds");
    let Some(launch) = &pack.launch else { return };
    let preferred = launch.prefer_if_present.as_ref().map_or("", |program| &program.args);
    let is_literal = ids.iter().any(|id| launch.args.contains(id) || preferred.contains(id));
    problems.check(!is_literal, pack, "launch.args: an application id instead of @APPID@");
}

/// One folder of games, one Flatpak id and one program folder have one owner.
fn check_shared_places(packs: &BTreeMap<PackId, Found>, problems: &mut Problems) {
    let owner = |pack: &Pack| pack.shares_emulator.clone().unwrap_or_else(|| pack.id.clone());
    let mut roms: BTreeMap<String, &Pack> = BTreeMap::new();
    let mut apps: BTreeMap<&str, &Pack> = BTreeMap::new();
    let mut folders: BTreeMap<&str, &Pack> = BTreeMap::new();
    for pack in packs.values().map(|found| &*found.pack) {
        if let Some(games) = &pack.roms {
            let dir = games.dir.clone().unwrap_or_else(|| format!("emu/{}", pack.id));
            // A pack another took over leaves it its folder.
            let is_taken = pack.superseded_by.is_empty().then(|| roms.insert(dir.clone(), pack)).flatten();
            if let Some(other) = is_taken {
                problems.add(&pack.id, format!("roms.dir: {dir} is {}'s", other.id));
            }
        }
        for id in app_ids(pack) {
            let first = *apps.entry(id).or_insert(pack);
            if owner(first) != owner(pack) {
                problems.add(&pack.id, format!("install.appIds: {id} is {}'s", first.id));
            }
        }
        if let Some(Install::Github { program, .. } | Install::Url { program, .. }) = &pack.install {
            let first = *folders.entry(&program.dir).or_insert(pack);
            if first.install != pack.install {
                problems.add(
                    &pack.id,
                    format!("install.dir: {} is {}'s, installed otherwise", program.dir, first.id),
                );
            }
        }
    }
}

fn json_of(folder: &Path) -> Result<Value, String> {
    let bytes = files::read_shared(&folder.join("pack.json")).map_err(|error| error.to_string())?;
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes);
    serde_json::from_slice(bytes).map_err(|error| error.to_string())
}

/// The one system of an old pack without blocks: that of the edition it was written for.
fn written_for(json: &Value) -> Option<Os> {
    let is_flat = !["linux", "windows"].iter().any(|system| json.get(*system).is_some_and(Value::is_object));
    let is_for_windows = json.get("windows") == Some(&Value::Bool(true));
    is_flat.then_some(if is_for_windows { Os::Windows } else { Os::Linux })
}

/// The words of a pack, without the block of the other system.
fn strings_of(folder: &Path, system: Os) -> Result<Vec<String>, String> {
    let mut json = json_of(folder)?;
    if let Some(fields) = json.as_object_mut() {
        fields.shift_remove(match system {
            Os::Linux => "windows",
            Os::Windows => "linux",
        });
    }
    let mut strings = Vec::new();
    let mut left = vec![json];
    while let Some(value) = left.pop() {
        match value {
            Value::String(text) => strings.push(text),
            Value::Array(values) => left.extend(values),
            Value::Object(fields) => left.extend(fields.into_iter().map(|(_, value)| value)),
            _ => {}
        }
    }
    Ok(strings)
}

macro_rules! pattern {
    ($name:ident, $text:expr) => {
        static $name: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new($text).ok());
    };
}

// A path, a token or a drive that means nothing on another PC with Windows.
pattern!(NOT_ON_WINDOWS, r"@HOME@|@FLATPAK_[A-Z]+@|@APPID@|(?:^|\W)/(?:usr|home)/|\b[A-Za-z]:\\");
pattern!(QUOTED, r#""[^"]*""#);
pattern!(PATH_TOKEN, "@(?:EMULATORS|GAMECORE_DATA|GAMECORE_PATH)@");
// Bus, checksum, maker, 0, model, 0, version, driver.
pattern!(PAD_GUID, "(?i)0[1-9a-f]00[0-9a-f]{4}([0-9a-f]{4})0000[0-9a-f]{4}0000[0-9a-f]{8}");
pattern!(HOME_FOLDER, "/home/[a-z][a-z0-9_-]*/");
pattern!(NAMED_BIOS, r"(?im)^[ \t]*BIOS[ \t]*=[ \t]*([^\s=]+\.(?:bin|rom))[ \t]*\r?$");

fn found_in(pattern: &LazyLock<Option<Regex>>, text: &str) -> Option<String> {
    pattern.iter().find_map(|pattern| pattern.find(text)).map(|found| found.as_str().trim().to_owned())
}

/// Everything of an emulator for Windows is in its folder, and its program is what was installed there.
fn check_windows(pack: &Pack, strings: &[String], problems: &mut Problems) {
    for text in strings {
        if let Some(found) = found_in(&NOT_ON_WINDOWS, text) {
            problems.add(&pack.id, format!("{found} means nothing on Windows"));
        }
    }
    let (folder, program) = match &pack.install {
        Some(Install::Github { program, asset, .. }) => {
            let is_of_windows = asset.to_lowercase().contains("win");
            problems.check(is_of_windows, pack, "install.asset: does not name a build for Windows");
            (Some(program.dir.as_str()), Some(format!("@EMULATORS@/{}/{}", program.dir, program.entry)))
        }
        Some(Install::Url { program, .. }) => {
            (Some(program.dir.as_str()), Some(format!("@EMULATORS@/{}/{}", program.dir, program.entry)))
        }
        Some(Install::Retroarch { .. }) => (Some("retroarch"), None),
        _ => (None, None),
    };
    if let Some(folder) = folder {
        let home = format!("@EMULATORS@/{folder}");
        let places = [
            pack.config.as_ref().map(|config| &config.dest),
            pack.bios.as_ref().map(|bios| &bios.dir),
            pack.per_game.as_ref().and_then(|settings| settings.path.as_ref()),
        ];
        let is_home = |place: &&String| {
            place.strip_prefix(&home).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
        };
        problems.check(
            places.iter().flatten().all(is_home),
            pack,
            "config.dest, bios.dir and perGame.path are in the emulator's folder",
        );
    }
    let Some(launch) = &pack.launch else { return };
    if launch.kind == LaunchKind::Retroarch {
        let core = launch.core.as_deref().unwrap_or_default();
        let brought = match &pack.install {
            Some(Install::Retroarch { core }) => format!("/{core}_libretro.dll"),
            _ => String::new(),
        };
        problems.check(core.ends_with(&brought), pack, "launch.core: not the one install.core brings");
        return;
    }
    let path = launch.path.as_deref().unwrap_or_default();
    // An application that is already on the PC may be anywhere.
    let is_ours = program.is_none_or(|program| path == program) || path.starts_with("@GAMECORE_PATH@/");
    problems.check(is_ours, pack, "launch.path: not the program install brings");
    let bare = QUOTED.iter().map(|quoted| quoted.replace_all(&launch.args, "")).next().unwrap_or_default();
    problems.check(
        found_in(&PATH_TOKEN, &bare).is_none(),
        pack,
        "launch.args: a folder goes between double quotes, or a space in it cuts it in two",
    );
}

/// A seed is what a new PC receives: nothing in it may come from the one it was taken from.
fn check_seed(found: &Found, system: Os, problems: &mut Problems) -> anyhow::Result<()> {
    let pack = &*found.pack;
    let files = files_of(&found.folder, system).map_err(|error| anyhow::anyhow!(error.words()))?;
    problems.check(files.is_empty() || pack.config.is_some(), pack, "seed: without config.dest");
    let mut refused = Vec::new();
    for wanted in pack.controllers.iter().flat_map(|pads| &pads.seed_must_not_contain) {
        match Regex::new(&format!("(?m){}", wanted.pattern())) {
            Ok(pattern) => refused.push((pattern, wanted)),
            Err(error) => problems.add(&pack.id, format!("controllers.seedMustNotContain: {error}")),
        }
    }
    for file in files {
        let suffix = file.source.extension().unwrap_or_default().to_string_lossy().to_lowercase();
        if BINARY.contains(&suffix.as_str()) {
            continue;
        }
        let Ok(text) = String::from_utf8(files::read_shared(&file.source)?) else { continue };
        let name = file.name.display();
        // Azahar writes `:` and `,` as `$0` and `$1` inside a binding: that digit would hide the GUID.
        let plain = text.replace("$0", "  ").replace("$1", "  ");
        let pads = PAD_GUID.iter().flat_map(|pattern| pattern.captures_iter(&plain));
        for pad in pads.filter(|pad| pad.get(1).is_some_and(|maker| maker.as_str() != "0000")) {
            problems.add(&pack.id, format!("seed/{name}: {} is the GUID of a pad", &pad[0]));
        }
        if let Some(home) = found_in(&HOME_FOLDER, &text) {
            problems.add(&pack.id, format!("seed/{name}: {home} is somebody's folder: write @HOME@"));
        }
        let is_refused = |found: &regex::Match<'_>, wanted: &SeedPattern| {
            let after = text.get(found.end()..).unwrap_or_default();
            !wanted.exceptions().iter().any(|right| after.starts_with(right))
        };
        let refused = refused
            .iter()
            .find_map(|(pattern, wanted)| pattern.find_iter(&text).find(|found| is_refused(found, wanted)));
        if let Some(line) = refused {
            problems.add(&pack.id, format!("seed/{name}: {:?} matches seedMustNotContain", line.as_str()));
        }
        if let Some(thing) = found_in(&NOT_ON_WINDOWS, &text).filter(|_| system == Os::Windows) {
            problems.add(&pack.id, format!("seed/{name}: {thing} means nothing on Windows"));
        }
        // With `anyFile` the emulator is told the one that is there.
        let declares = |name: &str| {
            pack.bios.as_ref().is_some_and(|bios| {
                bios.any_file.is_some() || bios.files.iter().any(|file| file.file == name)
            })
        };
        for bios in NAMED_BIOS.iter().flat_map(|pattern| pattern.captures_iter(&text)) {
            if !declares(&bios[1]) {
                problems.add(&pack.id, format!("seed/{name}: {} is not in bios.files", &bios[1]));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
