use std::{fs, time::SystemTime};

use serde_json::{Value, json};

use super::*;
use crate::media::testing::{Bench, KEYS, dots, image, picture, record, screenscraper_game, tile};

const LIBRETRO: [&str; 1] = ["Nintendo - Nintendo Entertainment System"];
const NES: &str = "Nintendo Entertainment System";

fn name_of(path: &Path) -> String {
    path.file_name().unwrap().to_string_lossy().into_owned()
}

/// The names in the folder of its covers.
fn kept(bench: &Bench) -> Vec<String> {
    let folder = bench.app.paths.covers().join("nes");
    let mut names: Vec<String> =
        fs::read_dir(folder).into_iter().flatten().map(|entry| name_of(&entry.unwrap().path())).collect();
    names.sort();
    names
}

fn put(bench: &Bench, name: &str, content: &[u8]) -> PathBuf {
    let folder = bench.app.paths.covers().join("nes");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join(name), content).unwrap();
    folder.join(name)
}

fn age(path: &Path, days: u64) {
    let file = fs::File::options().write(true).open(path).unwrap();
    file.set_modified(SystemTime::now() - Duration::from_secs(days * 24 * 3600)).unwrap();
}

async fn get(bench: &Bench, name: &str, scraper: Value) -> Option<PathBuf> {
    cover(&bench.app, bench.game("nes", name, scraper, None), false).await.unwrap()
}

// spec 03 R1
#[tokio::test]
async fn a_network_that_is_down_or_busy_is_no_miss() {
    for status in [0, 403, 429, 503] {
        let bench = Bench::new(&KEYS);
        bench.tell(move |_| (status, vec![]));
        assert_eq!(get(&bench, "Some Game.nes", json!({"libretro": LIBRETRO})).await, None);
        assert!(kept(&bench).is_empty(), "{status}");
    }
}

// spec 03 R2
#[tokio::test]
async fn a_game_nobody_has_is_not_looked_for_again_for_a_week() {
    let bench = Bench::new(&[]);
    bench.tell(|_| (404, vec![]));
    let scraper = || json!({"libretro": LIBRETRO});
    assert_eq!(get(&bench, "Some Game.nes", scraper()).await, None);
    let miss = bench.app.paths.covers().join("nes/Some Game.miss");
    assert_eq!(fs::read_to_string(&miss).unwrap(), r#"{"tiers_tried":["names"]}"#);
    bench.asked();
    get(&bench, "Some Game.nes", scraper()).await;
    assert!(bench.asked().is_empty());
    age(&miss, 8);
    get(&bench, "Some Game.nes", scraper()).await;
    assert!(!bench.asked().is_empty());
}

// spec 03 R3
#[tokio::test]
async fn a_miss_is_looked_at_again_when_a_source_comes() {
    let bench = Bench::new(&[]);
    bench.index(&(record(1, "Some Game", NES) + &image(1, "Box - Front", "", "a.png")), None);
    bench.tell(|_| (200, picture(1)));
    let scraper = || json!({"launchbox": [NES]});
    for told in [r#"{"tiers_tried":["gamemedia","names"]}"#, r#"{"tiers_tried":["launchbox"]}"#] {
        put(&bench, "Some Game.miss", told.as_bytes());
        assert_eq!(get(&bench, "Some Game.nes", scraper()).await, None, "{told}");
    }
    put(&bench, "Some Game.miss", b"");
    let cover = get(&bench, "Some Game.nes", scraper()).await.unwrap();
    assert_eq!(dots(&fs::read(cover).unwrap()), dots(&picture(1)));
    assert_eq!(kept(&bench).len(), 1, "the marker goes: {:?}", kept(&bench));
}

// spec 03 R4
#[tokio::test]
async fn two_games_of_a_series_have_each_their_cover() {
    let bench = Bench::new(&[]);
    bench.tell(|url| match url {
        url if url.contains("Bros.%202.png") => (200, picture(2)),
        url if url.contains("Bros.%203.png") => (200, picture(3)),
        _ => (404, vec![]),
    });
    // The third under the name both were cut to, and one a player put there.
    let mut wrong = put(&bench, "Super Mario Bros.png", &picture(3));
    wrong = encode::to_webp(&wrong);
    let theirs = put(&bench, "Dr.png", b"mine");
    for number in [2, 3] {
        let name = format!("Super Mario Bros. {number}.nes");
        let found = get(&bench, &name, json!({"libretro": LIBRETRO})).await.unwrap();
        assert!(name_of(&found).starts_with(&format!("Super Mario Bros. {number}.")), "{found:?}");
        assert_eq!(dots(&fs::read(found).unwrap()), dots(&picture(number)));
    }
    assert!(!wrong.exists());
    assert!(theirs.exists());
}

// spec 03 R5
#[test]
fn a_name_that_leaves_the_folder_names_no_file() {
    let bench = Bench::new(&[]);
    let data = bench.app.paths.roots().data.clone();
    fs::create_dir_all(data.join("emu/roms/nes/folder")).unwrap();
    fs::write(data.join("secret.nes"), "x").unwrap();
    fs::write(data.join("emu/roms/nes/folder/in.nes"), "x").unwrap();
    let game = |name: &str| Game::of(&bench.app, &tile("nes"), name);
    for name in ["../../../secret.nes", data.join("secret.nes").to_str().unwrap()] {
        let game = game(name);
        assert_eq!((game.rom.as_deref(), game.target().as_str()), (None, "secret.nes"));
        assert_eq!(game.cover(&bench.app.paths, ".png"), bench.app.paths.covers().join("nes/secret.png"));
    }
    fs::create_dir(data.join("out")).unwrap();
    fs::write(data.join("out/far.nes"), "x").unwrap();
    disk::link_dir(&data.join("emu/roms/nes/link"), &data.join("out")).unwrap();
    assert_eq!(game("link/far.nes").rom, None);
    assert!(game("folder/in.nes").rom.is_some());
}

// spec 03 R6
#[tokio::test(flavor = "multi_thread")]
async fn a_cover_asked_three_times_at_once_is_downloaded_once() {
    let bench = Bench::new(&[]);
    bench.tell(|_| {
        std::thread::sleep(Duration::from_millis(50));
        (200, picture(1))
    });
    let ask = || get(&bench, "Some Game.nes", json!({"libretro": LIBRETRO}));
    let (a, b, c) = tokio::join!(ask(), ask(), ask());
    assert!(a.is_some() && a == b && b == c);
    assert_eq!(bench.asked().len(), 1);
}

// spec 03 R7
#[tokio::test]
async fn a_disk_that_refuses_the_picture_keeps_no_half_and_no_miss() {
    let bench = Bench::new(&[]);
    bench.tell(|_| (200, picture(1)));
    // A folder has the name of the file: the last step fails, as on a full disk.
    fs::create_dir_all(bench.app.paths.covers().join("nes/Some Game.png/x")).unwrap();
    assert_eq!(get(&bench, "Some Game.nes", json!({"libretro": LIBRETRO})).await, None);
    assert_eq!(kept(&bench), ["Some Game.png"]);
}

#[tokio::test]
async fn a_picture_the_player_dropped_wins() {
    let bench = Bench::new(&KEYS);
    let mine = put(&bench, "Some Game.jpg", b"\xff\xd8\xff mine");
    assert_eq!(get(&bench, "Some Game.nes", json!({})).await.unwrap(), mine);
    assert!(bench.asked().is_empty());
}

#[tokio::test]
async fn a_picture_of_the_first_folder_is_moved() {
    let bench = Bench::new(&[]);
    fs::write(bench.app.paths.covers().join("Some Game.png"), picture(4)).unwrap();
    let cover = get(&bench, "Some Game.nes", json!({})).await.unwrap();
    assert!(cover.starts_with(bench.app.paths.covers().join("nes")));
    assert!(!bench.app.paths.covers().join("Some Game.png").exists());
}

/// It deleted the picture first: without a network the game had none any more.
#[tokio::test]
async fn a_refresh_keeps_the_picture_until_there_is_another() {
    let bench = Bench::new(&[]);
    let mine = put(&bench, "Some Game.jpg", b"\xff\xd8\xff mine");
    let game = || bench.game("nes", "Some Game.nes", json!({"libretro": LIBRETRO}), None);
    for status in [0, 404] {
        bench.tell(move |_| (status, vec![]));
        assert_eq!(cover(&bench.app, game(), true).await.unwrap().unwrap(), mine);
        assert_eq!(kept(&bench), ["Some Game.jpg"], "{status}");
    }
    bench.tell(|_| (200, picture(5)));
    let new = cover(&bench.app, game(), true).await.unwrap().unwrap();
    assert_eq!(kept(&bench), [name_of(&new)]);
    assert_eq!(dots(&fs::read(new).unwrap()), dots(&picture(5)));
}

// spec 03 R11
#[tokio::test]
async fn thegamesdb_is_asked_without_tags_and_another_episode_is_refused() {
    let bench = Bench::new(&[("THEGAMESDB_API_KEY", "tgdbkey")]);
    bench.tell(|url| {
        let answer = match url {
            url if url.contains("ByGameName") => {
                json!({"data": {"games": [{"id": 1, "game_title": "FIFA 23"}, {"id": 2, "game_title": "FIFA 22"}]}})
            }
            url if url.contains("Games/Images") => {
                let of = |file: &str| json!([{"side": "back", "filename": "b.jpg"}, {"side": "front", "filename": file}]);
                json!({"data": {"images": {"1": of("wrong.jpg"), "2": of("boxart/front/2.jpg")}}})
            }
            url if url.ends_with("/medium/boxart/front/2.jpg") => return (200, picture(2)),
            _ => return (404, vec![]),
        };
        (200, answer.to_string().into_bytes())
    });
    // A pack without a repository of libretro asks it too.
    let cover = get(&bench, "FIFA 22 (Europe) (En,Fr).nes", json!({"tgdbId": 7})).await.unwrap();
    assert_eq!(dots(&fs::read(cover).unwrap()), dots(&picture(2)));
    let asked = bench.asked();
    assert!(asked[0].contains("name=FIFA+22&filter%5Bplatform%5D=7"), "{asked:?}");
    assert_eq!(get(&bench, "FIFA 21.nes", json!({"tgdbId": 7})).await, None);
}

#[tokio::test]
async fn the_box_of_a_manifest_becomes_the_cover() {
    let bench = Bench::new(&KEYS);
    bench.tell(|url| match url {
        url if url.contains("jeuInfos") => {
            let url = "https://neoclone.screenscraper.fr/api2/mediaJeu.php?devid=x&media=box&id=";
            let medias = json!([
                {"type": "box-2D", "region": "eu", "url": format!("{url}1")},
                {"type": "box-3D", "region": "eu", "url": format!("{url}2")},
            ]);
            screenscraper_game("Some Game", medias, Value::Null)
        }
        url if url.contains("media=box&id=1") => (200, b"NOMEDIA, and more words".to_vec()),
        url if url.contains("media=box&id=2") => (200, picture(6)),
        _ => (404, vec![]),
    });
    let game = bench.game("nes", "Some Game.nes", json!({}), Some(b"rom"));
    let found = cover(&bench.app, game.clone(), false).await.unwrap().unwrap();
    assert_eq!(dots(&fs::read(found).unwrap()), dots(&picture(6)));
    let manifest = bench.read_manifest(&game);
    assert!(manifest.media["box-front"].last_error.is_some());
    assert_eq!(manifest.media["box-3d"].file.as_deref(), Some("box-3d.png"));
}

// spec 03 R35
#[tokio::test]
async fn a_pc_game_asks_the_store_first_and_its_silence_is_no_miss() {
    let bench = Bench::new(&KEYS);
    let game =
        bench.game("pc", "Portal 2.url", json!({"steamStore": true}), Some(b"URL=steam://rungameid/620"));
    bench.tell(|url| if url.contains("steam") { (0, vec![]) } else { (404, vec![]) });
    assert_eq!(cover(&bench.app, game.clone(), false).await.unwrap(), None);
    assert!(bench.asked()[0].starts_with("https://api.steampowered.com/"));
    assert!(!game.cover(&bench.app.paths, ".miss").exists());
}

#[tokio::test]
async fn the_longest_name_a_disk_takes_is_a_name() {
    // spec 03 R40
    let bench = Bench::new(&[]);
    bench.tell(|_| (200, picture(1)));
    let name = format!("{}.nes", "a".repeat(250));
    assert!(get(&bench, &name, json!({"libretro": LIBRETRO})).await.is_some());
}
