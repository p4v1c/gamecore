use std::fs;

use super::*;
use crate::media::testing::{Bench, KEYS, consoles, image, picture, record, screenscraper_game};

const NES: &str = "Nintendo Entertainment System";
const URL: &str = "https://neoclone.screenscraper.fr/api2/mediaJeu.php?devid=a&ssid=b&media=";

fn answering(url: &str) -> (u16, Vec<u8>) {
    match url {
        url if url.contains("systemesListe") => consoles(),
        url if url.contains("jeuInfos") => {
            let of = |type_: &str| json!({"type": type_, "region": "eu", "url": format!("{URL}{type_}")});
            screenscraper_game("Some Game", json!([of("box-2D"), of("video")]), Value::Null)
        }
        _ => (404, vec![]),
    }
}

// spec 03 R16
#[test]
fn a_manifest_lists_everything_downloads_nothing_and_holds_no_key() {
    let bench = Bench::new(&KEYS);
    bench.tell(answering);
    let game = bench.game("nes", "Some Game (Europe).nes", json!({"mediaAlias": ["nes"]}), Some(b"rom"));
    let found = manifest(&bench.app, &game, false).unwrap();
    assert_eq!(
        (found.source.as_str(), found.lang.as_str(), &found.game_id),
        ("screenscraper", "en", &json!("77"))
    );
    assert!(found.media.values().all(|medium| medium.deferred));
    let folder = game.folder(&bench.app.paths);
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);
    let written = fs::read_to_string(folder.join("game.json")).unwrap();
    for secret in ["devid", "ssid", "secret", "devname", "member"] {
        assert!(!written.contains(secret), "{secret}: {written}");
    }
    assert_eq!(found.parsed["ss_candidates"], json!([3]));
    assert_eq!(found.parsed["region"], json!("eu"));
    bench.asked();
    assert!(manifest(&bench.app, &game, false).unwrap().cached);
    assert!(bench.asked().is_empty());
}

#[test]
fn a_quota_used_up_during_a_refresh_loses_nothing() {
    let bench = Bench::new(&KEYS);
    let game = bench.game("nes", "Some Game.nes", json!({"mediaAlias": ["nes"]}), Some(b"rom"));
    let known = json!({"found": true, "lang": "en", "source": "launchbox", "notes": ["old"],
        "media": {"box-front": {"file": "box-front.png", "bytes": 9999}}});
    let folder = bench.manifest(&game, known.clone());
    fs::write(folder.join("box-front.png"), picture(1)).unwrap();
    bench.tell(|_| (430, vec![]));
    let found = manifest(&bench.app, &game, true).unwrap();
    assert!(found.found && found.notes.len() == 2);
    assert!(folder.join("box-front.png").is_file());
    let written: Value = serde_json::from_slice(&fs::read(folder.join("game.json")).unwrap()).unwrap();
    assert_eq!(written, known);
}

/// "No account" counted as "could not ask": every visit of the grid searched the index again.
#[test]
fn a_refusal_is_remembered_without_an_account_and_forgotten_with_one() {
    let bench = Bench::new(&[]);
    let metadata = record(1, "Tetris", NES);
    bench.index(&metadata, None);
    let game = bench.game("nes", "Unknown Thing.nes", json!({"launchbox": [NES]}), None);
    let refused = manifest(&bench.app, &game, false).unwrap();
    assert!(!refused.found && !refused.unreachable && !refused.cached);
    assert_eq!(refused.tiers_tried, ["launchbox"]);
    assert!(manifest(&bench.app, &game, false).unwrap().cached);
    let told = bench.read_manifest(&game);
    assert!(!told.is_complete(&game.folder(&bench.app.paths), "en", &["screenscraper", "launchbox"]));
}

// spec 03 R22
#[test]
fn without_a_source_there_is_no_manifest_at_all() {
    let bench = Bench::new(&[]);
    let game = bench.game("nes", "Some Game.nes", json!({}), None);
    assert!(manifest(&bench.app, &game, false).is_none());
    let bench = Bench::new(&KEYS);
    // spec 03 R31
    assert!(manifest(&bench.app, &bench.game("nes", "readme.md", json!({}), None), false).is_none());
    assert!(bench.asked().is_empty());
}

#[test]
fn launchbox_answers_when_screenscraper_does_not_know() {
    let bench = Bench::new(&KEYS);
    bench.index(&(record(1, "Some Game", NES) + &image(1, "Box - Front", "", "a.png")), None);
    let game =
        bench.game("nes", "Some Game.nes", json!({"mediaAlias": ["nes"], "launchbox": [NES]}), Some(b"x"));
    bench.tell(|url| if url.contains("systemesListe") { consoles() } else { (404, vec![]) });
    let found = manifest(&bench.app, &game, false).unwrap();
    assert_eq!((found.source.as_str(), found.notes.len()), ("launchbox", 1));
    assert_eq!(found.media["box-front"].url.as_deref(), Some("https://images.launchbox-app.com/a.png"));
}

/// All the games of a series had the manifest of the first one looked at.
#[test]
fn a_folder_shared_by_a_series_goes_to_the_game_it_was_made_for() {
    let bench = Bench::new(&KEYS);
    bench.tell(answering);
    let game = |name: &str| bench.game("nes", name, json!({}), Some(b"x"));
    let (second, third) = (game("Super Mario Bros. 2.nes"), game("Super Mario Bros. 3.nes"));
    let former = bench.app.paths.media().join("nes/super-mario-bros");
    fs::create_dir_all(&former).unwrap();
    let content =
        json!({"found": true, "lang": "en", "filename": "/old/place/Super Mario Bros. 3.nes", "key": "x"});
    fs::write(former.join("game.json"), content.to_string()).unwrap();
    assert!(!manifest(&bench.app, &second, false).unwrap().cached);
    assert!(former.exists());
    assert!(manifest(&bench.app, &third, false).unwrap().cached);
    assert!(!former.exists());
    assert_ne!(second.folder(&bench.app.paths), third.folder(&bench.app.paths));
}

// spec 03 R34
#[test]
fn the_pc_a_game_needs_is_asked_once_and_never_offline() {
    let bench = Bench::new(&KEYS);
    let known = json!({"found": true, "lang": "en", "meta": {"title": "FIFA 22"}, "media": {}});
    let game = |system: &str, is_pc: bool| {
        let game = bench.game(system, "FIFA 22.lnk", json!({"steamStore": is_pc}), None);
        bench.manifest(&game, known.clone());
        game
    };
    let (pc, other) = (game("pc", true), game("nes", false));
    bench.tell(|_| (0, vec![]));
    assert_eq!(manifest(&bench.app, &pc, false).unwrap().steam, None);
    bench.tell(|_| (200, br#"{"items": [{"id": 1, "name": "FIFA 23"}]}"#.to_vec()));
    bench.asked();
    assert_eq!(manifest(&bench.app, &pc, false).unwrap().steam.unwrap()["appid"], Value::Null);
    assert!(manifest(&bench.app, &pc, false).unwrap().steam.is_some());
    assert_eq!(bench.asked().len(), 1);
    manifest(&bench.app, &other, false).unwrap();
    assert!(bench.asked().is_empty());
}

/// The first game of a series has the same folder name in both editions, and may find another's manifest.
#[test]
fn the_manifest_of_another_game_goes_to_its_own_folder() {
    for has_its_own in [false, true] {
        let bench = Bench::new(&KEYS);
        bench.tell(|_| (404, vec![]));
        let game = |name: &str| bench.game("nes", name, json!({}), Some(b"x"));
        let (first, third) = (game("Super Mario Bros.nes"), game("Super Mario Bros. 3.nes"));
        let of_third = |title: &str| {
            json!({"found": true, "lang": "en", "filename": "/roms/nes/Super Mario Bros. 3.nes",
                "meta": {"title": title}, "media": {"video": {"file": "video.mp4"}}})
        };
        let shared = bench.manifest(&first, of_third("old"));
        fs::write(shared.join("video.mp4"), "x").unwrap();
        if has_its_own {
            bench.manifest(&third, of_third("new"));
        }
        let found = manifest(&bench.app, &first, false).unwrap();
        assert!(!found.found && found.media.is_empty());
        let wanted = if has_its_own { "new" } else { "old" };
        assert_eq!(bench.read_manifest(&third).meta.title, wanted);
        let is_clip_there = third.folder(&bench.app.paths).join("video.mp4").is_file();
        assert_eq!(is_clip_there, !has_its_own);
    }
}
