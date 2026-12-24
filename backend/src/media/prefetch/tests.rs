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
use crate::media::testing::{Bench, picture, plate};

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
