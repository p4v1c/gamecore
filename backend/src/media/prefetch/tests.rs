use std::{
    fs,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
};

use serde_json::json;

use super::*;
use crate::media::testing::{Bench, KEYS, picture, plate, screenscraper_game};

fn id(text: &str) -> SystemId {
    SystemId::parse(text).unwrap()
}

fn names(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

// spec 03 R36
#[tokio::test]
async fn only_new_names_are_looked_at_and_a_system_added_early_is_not_lost() {
    let queue = Queue::default();
    assert_eq!(queue.unseen(&id("nes"), names(&["a", "b"])), ["a", "b"]);
    assert_eq!(queue.unseen(&id("NES"), names(&["a", "b", "c"])), ["c"]);
    assert_eq!(queue.unseen(&id("psp"), names(&["a"])), ["a"]);
    queue.add([id("nes")]);
    queue.wake.notified().await;
    assert_eq!(queue.take(), [id("nes")]);
    assert!(queue.take().is_empty());
    queue.change(|waiting| waiting.seen.clear());
    assert_eq!(queue.unseen(&id("nes"), names(&["a"])), ["a"]);
}

// spec 03 R36
#[tokio::test(flavor = "multi_thread")]
async fn every_cover_comes_before_the_first_picture_beside_them() {
    let bench = Bench::new(&[]);
    let (running, most) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let seen = most.clone();
    bench.tell(move |_| {
        seen.fetch_max(running.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
        thread::sleep(Duration::from_millis(5));
        running.fetch_sub(1, Ordering::SeqCst);
        (200, picture(1))
    });
    let games: Vec<Game> = (0..6)
        .map(|number| {
            let game = bench.game("nes", &format!("Game {number}x.nes"), json!({"libretro": ["N"]}), None);
            bench.manifest(
                &game,
                json!({"found": true, "media": {
                "box-3d": {"deferred": true, "url": format!("https://x/3d/{number}")},
                "map": {"deferred": true, "url": "https://x/map"},
                "box-back": {"blank": true, "url": "https://x/blank"}}}),
            );
            game
        })
        .collect();
    // One that cannot be written stops nobody.
    fs::create_dir_all(games[0].cover(&bench.app.paths, ".png").join("x")).unwrap();
    fetch_all(&bench.app, games.clone()).await;
    let asked = bench.asked();
    let first_beside = asked.iter().position(|url| url.contains("/3d/")).unwrap();
    assert!(asked[..first_beside].iter().filter(|url| url.contains("libretro")).count() >= 6);
    assert_eq!(asked.len() - first_beside, 6, "nothing else after them: {asked:?}");
    assert!(games.iter().skip(1).all(|game| game.cover(&bench.app.paths, ".webp").exists()
        || game.cover(&bench.app.paths, ".png").exists()));
    assert!(most.load(Ordering::SeqCst) <= 3);
    fetch_all(&bench.app, games).await;
    assert!(!bench.asked().iter().any(|url| url.contains("/3d/")));
}

// spec 03 R28
#[tokio::test]
async fn a_plate_kept_as_a_picture_is_found_ahead_of_time() {
    let bench = Bench::new(&[]);
    let game = bench.game("nes", "Some Game.nes", json!({}), None);
    let folder = bench.manifest(
        &game,
        json!({"found": true, "source": "screenscraper",
        "media": {"box-back": {"file": "box-back.png", "bytes": 2000, "url": "https://x/a"}}}),
    );
    fs::write(folder.join("box-back.png"), plate()).unwrap();
    warm(&bench.app, &game).await;
    assert!(bench.read_manifest(&game).media["box-back"].blank);
    assert!(bench.asked().is_empty());
}

/// No row of a real grid says `kind`: nothing was fetched ahead, and the TV had no clip.
#[tokio::test]
async fn a_tile_that_does_not_say_its_kind_has_games() {
    let bench = Bench::new(&[]);
    bench.grid(&["nes"]);
    let tiles = emulator_tiles(&bench.app).await.unwrap();
    assert_eq!(tiles.iter().map(|tile| tile.id.as_str()).collect::<Vec<_>>(), ["nes"]);
}

/// A game that has its cover and its text is not scraped again: nothing else would take its folder over.
#[tokio::test]
async fn the_folder_of_the_present_edition_is_taken_over_ahead_of_time() {
    let bench = Bench::new(&[]);
    let game = bench.game("nes", "Dr. Mario.nes", json!({}), None);
    let former = bench.app.paths.media().join("nes/dr");
    fs::create_dir_all(&former).unwrap();
    fs::write(former.join("game.json"), json!({"found": true, "filename": "Dr. Mario.nes"}).to_string())
        .unwrap();
    warm(&bench.app, &game).await;
    assert!(bench.read_manifest(&game).found);
    assert!(!former.exists());
}

// spec 03 R36
#[tokio::test(flavor = "multi_thread")]
async fn the_covers_of_every_console_come_before_the_pictures_of_the_first() {
    let bench = Bench::new(&KEYS);
    let systems = ["aaa", "bbb"];
    bench.grid(&systems);
    for system in systems {
        bench.game(system, &format!("{system} Game.nes"), json!({}), Some(b"x"));
    }
    bench.tell(|url| match url {
        url if url.contains("jeuInfos") => {
            let of =
                |type_: &str| json!({"type": type_, "region": "eu", "url": format!("https://x/{type_}")});
            let name = if url.contains("aaa") { "aaa Game" } else { "bbb Game" };
            screenscraper_game(name, json!([of("box-2D"), of("box-3D")]), json!(null))
        }
        url if url.contains("/box-") => (200, picture(1)),
        _ => (404, vec![]),
    });
    work_on(&bench.app, systems.map(id).into()).await;
    let asked = bench.asked();
    let last_question = asked.iter().rposition(|url| url.contains("jeuInfos")).unwrap();
    let pictures: Vec<_> = asked.iter().enumerate().filter(|(_, url)| url.contains("box-3D")).collect();
    assert_eq!(pictures.len(), 2, "{asked:?}");
    assert!(pictures.iter().all(|(at, _)| *at > last_question), "{asked:?}");
}
