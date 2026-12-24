use std::fs;

use serde_json::{Value, json};

use super::*;
use crate::media::testing::Bench;

fn paths(names: &[&str]) -> Vec<PathBuf> {
    names.iter().map(PathBuf::from).collect()
}

fn pick(bench: &Bench, name: &str, value: f64) -> Pick {
    let game = bench.game("nes", name, json!({}), None);
    Pick {
        folder: game.folder(&bench.app.paths),
        display_name: name.to_owned(),
        last_played: None,
        value,
        game,
    }
}

fn hours(hours: u64, last: Option<&str>) -> Played {
    Played { seconds: hours * 3600, last: last.map(str::to_owned) }
}

// spec 03 R37
#[test]
fn a_game_is_worth_its_hours_and_how_lately_it_was_played() {
    let now: Timestamp = "2026-12-24T12:00:00Z".parse().unwrap();
    let near = |played: Played, wanted: f64| {
        assert!((played.value(now) - wanted).abs() < 0.6, "{played:?}: {}", played.value(now));
    };
    near(hours(0, None), 0.0);
    near(hours(25, None), 5.0);
    near(hours(500, Some("2026-12-24T12:00:00+00:00")), 20.0);
    near(hours(0, Some("2026-12-09T12:00:00")), 5.0);
    near(hours(0, Some("2026-01-01T12:00:00.123456")), 0.0);
    near(hours(0, Some("2027-01-01T12:00:00+00:00")), 10.0);
    near(hours(0, Some("nonsense")), 0.0);
    let mut both = hours(1, Some("2026-01-02"));
    both.add(3600, Some("2026-01-01".into()));
    both.add(3600, None);
    assert_eq!((both.seconds, both.last.as_deref()), (3 * 3600, Some("2026-01-02")));
}

// spec 03 R37
#[test]
fn the_games_nobody_played_follow_in_the_order_of_the_present_edition() {
    let bench = Bench::new(&[]);
    let mut picks: Vec<Pick> = [("a.nes", 0.0), ("b.nes", 0.0), ("c.nes", 3.0), ("d.nes", 0.0)]
        .map(|(name, value)| pick(&bench, name, value))
        .into();
    picks::rank(&mut picks);
    let names: Vec<_> = picks.iter().map(|pick| pick.game.name.as_str()).collect();
    // sha1("nes/<name>") as Python sorts them.
    assert_eq!(names, ["c.nes", "d.nes", "a.nes", "b.nes"]);
}

// spec 03 R37
#[test]
fn what_does_not_fit_goes_by_value_and_a_deleted_game_first() {
    let clips: Sizes =
        [("m/a/video.mp4", 40), ("m/b/video.mp4", 40), ("m/gone/video.mp4", 10), ("m/c/video.mp4", 30)]
            .map(|(path, length)| (PathBuf::from(path), length))
            .into();
    let ranks: HashMap<PathBuf, usize> =
        [("m/b", 0), ("m/a", 1), ("m/c", 2)].map(|(path, rank)| (PathBuf::from(path), rank)).into();
    assert!(to_evict(&clips, &ranks, 120).is_empty());
    assert_eq!(to_evict(&clips, &ranks, 110), paths(&["m/gone/video.mp4"]));
    assert_eq!(to_evict(&clips, &ranks, 75), paths(&["m/a/video.mp4", "m/gone/video.mp4"]));
    assert_eq!(to_evict(&clips, &ranks, 0).len(), 4);
}

fn film(length: usize) -> Vec<u8> {
    let mut film = b"\0\0\0\x18ftypmp42--------".to_vec();
    film.resize(length, 7);
    film
}

fn offered(bench: &Bench, pick: &Pick, medium: Value) {
    bench.manifest(&pick.game, json!({"found": true, "source": "launchbox", "media": {"video": medium}}));
}

// spec 03 R37
#[tokio::test]
async fn a_sweep_fills_the_room_with_the_best_and_never_fetches_twice_what_does_not_fit() {
    // 1000 bytes.
    let bench = Bench::new(&[
        ("GAMECORE_STANDBY_VIDEO_CAP_GB", "0.00000093133"),
        ("SCREENSCRAPER_DEV_ID", "a"),
        ("SCREENSCRAPER_DEV_PASSWORD", "b"),
    ]);
    assert_eq!(cap(&bench.app), 1000);
    bench.tell(|url| (200, film(url.rsplit('/').next().unwrap().parse().unwrap())));
    let of = |length: u32| json!({"deferred": true, "url": format!("https://x/{length}")});
    let picks =
        [pick(&bench, "best.nes", 9.0), pick(&bench, "large.nes", 5.0), pick(&bench, "small.nes", 1.0)];
    for (pick, medium) in picks.iter().zip([of(600), of(700), of(300)]) {
        offered(&bench, pick, medium);
    }
    fill(&bench.app, picks.to_vec()).await.unwrap();
    let on_disk = |bench: &Bench| {
        let mut lengths: Vec<u64> = clips_on_disk(&bench.app.paths.media()).into_values().collect();
        lengths.sort_unstable();
        lengths
    };
    assert_eq!(on_disk(&bench), [600]);
    assert_eq!(bench.asked(), ["https://x/600", "https://x/700"]);
    let large = &bench.read_manifest(&picks[1].game).media["video"];
    assert_eq!((large.deferred, large.bytes), (true, Some(700)));
    // Now its size is known, and the small one gets its turn.
    fill(&bench.app, picks.to_vec()).await.unwrap();
    assert_eq!(on_disk(&bench), [300, 600]);
    assert_eq!(bench.asked(), ["https://x/300"]);
}

#[tokio::test]
async fn a_budget_of_zero_removes_every_clip() {
    let bench = Bench::new(&[("GAMECORE_STANDBY_VIDEO_CAP_GB", "0")]);
    let known = pick(&bench, "a.nes", 1.0);
    offered(&bench, &known, json!({"file": "video.mp4", "url": "https://x/9"}));
    let orphan = bench.app.paths.media().join("old/gone");
    fs::create_dir_all(&orphan).unwrap();
    for folder in [&known.folder, &orphan] {
        fs::write(folder.join("video.mp4"), film(50)).unwrap();
    }
    fs::write(orphan.join("video-normalized.part"), film(50)).unwrap();
    fill(&bench.app, vec![known.clone()]).await.unwrap();
    assert!(clips_on_disk(&bench.app.paths.media()).is_empty());
    assert!(bench.read_manifest(&known.game).media["video"].deferred);
    assert!(!orphan.join("video.mp4").exists());
    for (variable, wanted) in [("", 5), ("many", 5), ("nan", 5), ("inf", 5), ("-3", 0), ("1", 1)] {
        let bench = Bench::new(&[("GAMECORE_STANDBY_VIDEO_CAP_GB", variable)]);
        assert_eq!(cap(&bench.app), wanted << 30, "{variable:?}");
    }
}

#[tokio::test]
async fn the_list_has_the_clips_on_the_disk_and_scenes_for_the_others() {
    let bench = Bench::new(&[]);
    let with = |name: &str, media: Value, file: &str| {
        let pick = pick(&bench, name, 0.0);
        bench.manifest(&pick.game, json!({"found": true, "media": media}));
        if !file.is_empty() {
            fs::write(pick.folder.join(file), "x").unwrap();
        }
        pick
    };
    let picks = vec![
        with(
            "A & B.nes",
            json!({"video-normalized": {"file": "video-normalized.mp4"}, "video": {"deferred": true}}),
            "video-normalized.mp4",
        ),
        with(
            "scene.nes",
            json!({"screenshot-gameplay": {"file": "s.png"}, "video": {"deferred": true, "url": "x"}}),
            "s.png",
        ),
        with("lost.nes", json!({"video": {"file": "video.mp4"}}), ""),
    ];
    let list = json!(playable(&bench.app, picks, HashSet::new()).await.unwrap());
    assert_eq!(
        list,
        json!({
            "videos": [{"system_id": "nes", "filename": "A & B.nes", "display_name": "A & B.nes", "system_name": "NES",
                "last_played": null, "media_type": "video-normalized",
                "url": "/api/media/nes/A%20%26%20B.nes/media/video-normalized"}],
            "stills": [{"system_id": "nes", "filename": "scene.nes", "display_name": "scene.nes",
                "system_name": "NES", "last_played": null, "media_type": "screenshot-gameplay",
                "url": "/api/media/nes/scene.nes/media/screenshot-gameplay"}],
        })
    );
    assert!(bench.asked().is_empty());
}

#[test]
fn a_favourite_and_a_valuable_game_tend_to_come_first() {
    let bench = Bench::new(&[]);
    let items = || vec![(pick(&bench, "a.nes", 0.0), ()), (pick(&bench, "b.nes", 0.5), ())];
    let first = |favourites: &[&str]| {
        let favourites = favourites.iter().map(|name| ("nes".to_owned(), (*name).to_owned())).collect();
        picks::shuffle(items(), &favourites, || 0.5).remove(0).0.game.name
    };
    assert_eq!(first(&[]), "b.nes");
    assert_eq!(first(&["a.nes"]), "a.nes");
    let chances: Vec<f64> = (0..100).map(|_| picks::chance()).collect();
    assert!(chances.iter().all(|chance| (0.0..=1.0).contains(chance)));
    assert!(chances.iter().any(|chance| *chance < 0.3) && chances.iter().any(|chance| *chance > 0.7));
}

/// Its clip was in no list and the first to be removed, until a theme asked for the game.
#[tokio::test]
async fn a_clip_in_a_folder_of_the_present_edition_is_played() {
    let bench = Bench::new(&[]);
    bench.grid(&["nes"]);
    bench.game("nes", "Dr. Mario.nes", json!({}), Some(b"x"));
    let former = bench.app.paths.media().join("nes/dr");
    fs::create_dir_all(&former).unwrap();
    let content = json!({"found": true, "filename": "/roms/nes/Dr. Mario.nes",
        "media": {"video": {"file": "video.mp4"}}});
    fs::write(former.join("game.json"), content.to_string()).unwrap();
    fs::write(former.join("video.mp4"), "x").unwrap();
    let list = json!(playlist(&bench.app, HashSet::new()).await.unwrap());
    assert_eq!(list["videos"][0]["filename"], "Dr. Mario.nes");
}
