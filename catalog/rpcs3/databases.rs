//! Two lists RPCS3 downloads only from its window, which a console never opens: the settings it recommends for
//! each game, and its patches. No patch is switched on here: `patch_config.yml` is the player's.

use std::{path::Path, time::Duration};

use platform::files;
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::{config_of, recommended::make_folder_of};
use crate::{
    App,
    emulators::{self, ProgramState},
    foundation::{errors::Result, worker::Slow},
    launch,
};

/// Not in the way of the start of the PC.
const FIRST_LOOK: Duration = Duration::from_secs(30);
/// A PC without a network gets them an hour after it is back.
const EVERY: Duration = Duration::from_secs(3600);
const MAX_AGE: Duration = Duration::from_secs(6 * 3600);
/// Two pages, with their own limits.
const LIMIT: Duration = Duration::from_secs(150);

const PATCH_VERSION: &str = "1.2";
/// It held 2300 games in 2026: a few of them are a page of error.
const MIN_GAMES: usize = 100;

type Check = fn(Vec<u8>) -> Option<Vec<u8>>;
const LISTS: [(&str, &str, Check); 2] = [
    ("GuiConfigs/config_database.dat", "https://api.rpcs3.net/config/?api=v1", of_settings),
    ("patches/patch.yml", "https://rpcs3.net/compatibility?patch&api=v1&v=1.2", of_patches),
];

pub async fn keep_fresh(app: App) {
    let mut wait = FIRST_LOOK;
    loop {
        tokio::time::sleep(wait).await;
        wait = EVERY;
        let of_worker = app.clone();
        let work = move || refresh(&of_worker);
        if let Err(error) = app.workers.run_slow(Slow::Downloads, LIMIT, work).await {
            log::info!("rpcs3: its lists are not refreshed: {}", error.words());
        }
    }
}

/// RPCS3 works with an old list: one that cannot be replaced stays.
fn refresh(app: &App) -> Result<()> {
    let Some((pack, folder)) = config_of(app) else { return Ok(()) };
    let is_idle = !launch::screen_taken(app) && launch::session(app).background.is_empty();
    if !is_idle || emulators::program_state(app, &pack.id) != ProgramState::Installed || !folder.is_dir() {
        return Ok(());
    }
    crate::packs::check_place(app, &folder)?;
    for (name, address, check) in LISTS {
        let file = folder.join(name);
        if is_fresh(&file) {
            continue;
        }
        let done = emulators::page(app, address).and_then(|answer| {
            let list = check(answer).ok_or_else(|| anyhow::anyhow!("the answer is not such a list"))?;
            make_folder_of(&file)?;
            Ok(files::write_atomically(&file, &list)?)
        });
        match done {
            Ok(_) => log::info!("rpcs3: {name} is up to date"),
            Err(error) => log::info!("rpcs3: {name} is not refreshed: {}", error.words()),
        }
    }
    Ok(())
}

/// A date in the future is of a clock that was wrong.
fn is_fresh(file: &Path) -> bool {
    let date = file.metadata().and_then(|about| about.modified());
    date.is_ok_and(|date| date.elapsed().is_ok_and(|age| age < MAX_AGE))
}

fn of_settings(answer: Vec<u8>) -> Option<Vec<u8>> {
    let list: Value = serde_json::from_slice(&answer).ok()?;
    let games = list.get("games")?.as_object()?;
    let usable = games.values().filter(|game| game.get("config").is_some_and(Value::is_string)).count();
    (usable >= MIN_GAMES).then_some(answer)
}

/// The file out of its envelope, checked as RPCS3 does.
#[expect(clippy::needless_pass_by_value, reason = "the other one gives its answer back")]
fn of_patches(answer: Vec<u8>) -> Option<Vec<u8>> {
    let envelope: Value = serde_json::from_slice(&answer).ok()?;
    let text = |name: &str| envelope.get(name)?.as_str();
    let patches = text("patch")?;
    let hash: String = Sha256::digest(patches).iter().map(|byte| format!("{byte:02x}")).collect();
    let is_right = text("version")? == PATCH_VERSION
        && hash.eq_ignore_ascii_case(text("sha256")?)
        && patches.lines().next()?.trim_end() == format!("Version: {PATCH_VERSION}");
    is_right.then(|| patches.as_bytes().to_vec())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use platform::Os;
    use serde_json::json;

    use super::*;
    use crate::packs::testing::{id, shipped};

    fn settings(count: usize) -> Vec<u8> {
        let games: serde_json::Map<String, Value> =
            (0..count).map(|game| (format!("BLES{game:05}"), json!({"config": "Video:\n  A: 1"}))).collect();
        json!({"return_code": 0, "games": games}).to_string().into_bytes()
    }

    fn patches(text: &str) -> Vec<u8> {
        let hash: String = Sha256::digest(text).iter().map(|byte| format!("{byte:02X}")).collect();
        json!({"return_code": 0, "version": "1.2", "sha256": hash, "patch": text}).to_string().into_bytes()
    }

    #[test]
    fn only_a_whole_list_of_the_right_form_replaces_the_one_there() {
        assert!(of_settings(settings(MIN_GAMES)).is_some());
        for wrong in [settings(3), b"<html>".to_vec(), b"{}".to_vec()] {
            assert_eq!(of_settings(wrong), None);
        }
        let text = "Version: 1.2\n\nAnchors:\n";
        assert_eq!(of_patches(patches(text)).unwrap(), text.as_bytes());
        let damaged = String::from_utf8(patches(text)).unwrap().replace("Anchors", "Anchor");
        for wrong in [patches("Version: 1.3\n"), damaged.into_bytes(), b"{}".to_vec()] {
            assert_eq!(of_patches(wrong), None);
        }
    }

    #[test]
    fn the_lists_of_an_installed_rpcs3_are_asked_for_when_they_are_old() {
        for (system, patch) in [(Os::Linux, "patches/patch.yml"), (Os::Windows, "patches\\patch.yml")] {
            let server = shipped(system);
            let (app, web) = (&server.app, crate::emulators::testing::web(&server.app));
            let folder = config_of(app).unwrap().1;
            web.tell(LISTS[0].1, vec![Ok(settings(3)), Ok(settings(MIN_GAMES))]);
            web.tell(LISTS[1].1, vec![Ok(patches("Version: 1.2\n"))]);
            refresh(app).unwrap();
            assert!(web.asked().is_empty(), "nobody plays the PlayStation 3 here");

            crate::packs::write_seed(app, &id("rpcs3"), &[]).unwrap();
            crate::emulators::testing::pretend_installed(app, &id("rpcs3"));
            refresh(app).unwrap();
            assert_eq!(web.asked().len(), 2);
            assert!(!folder.join(LISTS[0].0).exists(), "a page of error is not a list");
            assert_eq!(fs::read(folder.join(patch.replace('\\', "/"))).unwrap(), b"Version: 1.2\n");
            refresh(app).unwrap();
            assert_eq!(web.asked(), [LISTS[0].1], "the other one is fresh");
            assert!(folder.join(LISTS[0].0).is_file());
        }
    }
}
