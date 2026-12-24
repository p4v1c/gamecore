use serde_json::{Value, json};

use super::*;
use crate::media::{
    prefetch,
    testing::{Bench, KEYS, image, picture, plate, record},
};

const NES: &str = "Nintendo Entertainment System";
const BACK: &str = "https://neoclone.screenscraper.fr/api2/mediaJeu.php?media=back";

fn found(media: Value) -> Value {
    json!({"system": "nes", "found": true, "source": "screenscraper", "lang": "en", "media": media})
}

fn known(bench: &Bench, media: Value) -> (Game, PathBuf) {
    let game = bench.game("nes", "Some Game.nes", json!({"launchbox": [NES]}), None);
    let folder = bench.manifest(&game, found(media));
    (game, folder)
}

fn names(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

// spec 03 R16
#[test]
fn a_file_comes_when_it_is_asked_and_its_address_keeps_no_key() {
    let bench = Bench::new(&KEYS);
    let (game, folder) = known(
        &bench,
        json!({"box-back": {"deferred": true, "url": BACK, "region": "eu",
        "category": "box", "kind": "image", "ss_type": "box-2D-back"}}),
    );
    fs::write(folder.join("box-back.jpg"), "a former one").unwrap();
    bench.tell(|_| (200, picture(1)));
    let path = fetch(&bench.app, &game, "box-back").unwrap();
    assert_eq!(names(&folder), ["box-back.png", "game.json"]);
    assert_eq!(path, folder.join("box-back.png"));
    assert!(bench.asked()[0].contains("sspassword="));
    let written: Value = serde_json::from_slice(&fs::read(folder.join("game.json")).unwrap()).unwrap();
    assert_eq!(
        written["media"]["box-back"],
        json!({"file": "box-back.png", "bytes": picture(1).len(), "url": BACK, "region": "eu",
            "category": "box", "kind": "image", "ss_type": "box-2D-back"})
    );
    fetch(&bench.app, &game, "box-back").unwrap();
    assert!(bench.asked().is_empty());
}

// spec 03 R18
#[test]
fn a_failure_keeps_the_address_for_the_next_time() {
    let bench = Bench::new(&KEYS);
    let (game, folder) = known(&bench, json!({"box-back": {"deferred": true, "url": BACK}}));
    for page in [(500, vec![]), (0, vec![]), (200, b"Erreur : dev secret, quelque chose".to_vec())] {
        bench.tell(move |_| page.clone());
        assert_eq!(fetch(&bench.app, &game, "box-back"), None);
        let medium = bench.read_manifest(&game).media["box-back"].clone();
        assert_eq!((medium.url.as_deref(), medium.deferred), (Some(BACK), true));
        assert!(medium.last_error.is_some_and(|why| !why.contains("secret")));
        assert_eq!(names(&folder), ["game.json"]);
    }
    bench.tell(|_| (200, picture(1)));
    assert!(fetch(&bench.app, &game, "box-back").is_some());
    assert_eq!(bench.read_manifest(&game).media["box-back"].last_error, None);
}

// spec 03 R7
#[test]
fn a_disk_that_refuses_a_file_keeps_no_half_of_it() {
    let bench = Bench::new(&[]);
    let (game, folder) = known(&bench, json!({"box-back": {"deferred": true, "url": "https://x/a"}}));
    fs::create_dir_all(folder.join("box-back.png/x")).unwrap();
    bench.tell(|_| (200, picture(1)));
    assert_eq!(fetch(&bench.app, &game, "box-back"), None);
    assert_eq!(names(&folder), ["box-back.png", "game.json"]);
}

// spec 03 R28
#[test]
fn a_flat_plate_is_replaced_from_the_other_source_or_settled() {
    let bench = Bench::new(&KEYS);
    bench.index(&(record(1, "Some Game", NES) + &image(1, "Box - Back", "", "real.png")), None);
    bench.tell(|url| if url.contains("launchbox") { (200, picture(2)) } else { (200, plate()) });
    // A new one, and one kept before plates were known.
    for medium in
        [json!({"deferred": true, "url": BACK}), json!({"file": "box-back.png", "bytes": 2000, "url": BACK})]
    {
        let (game, folder) =
            known(&bench, json!({"box-back": medium, "box-spine": {"deferred": true, "url": BACK}}));
        fs::write(folder.join("box-back.png"), plate()).unwrap();
        let path = fetch(&bench.app, &game, "box-back").unwrap();
        assert_eq!(fs::read(path).unwrap(), picture(2));
        assert_eq!(fetch(&bench.app, &game, "box-spine"), None);
        let manifest = bench.read_manifest(&game);
        assert!(manifest.media["box-spine"].blank);
        assert_eq!(names(&folder), ["box-back.png", "game.json"]);
        bench.asked();
        fetch(&bench.app, &game, "box-spine");
        assert!(bench.asked().is_empty(), "settled");
        fs::remove_dir_all(folder).unwrap();
    }
}

#[test]
fn a_file_dropped_to_make_room_can_come_back() {
    let bench = Bench::new(&[]);
    let (game, folder) = known(
        &bench,
        json!({"video": {"file": "video.mp4", "bytes": 1, "url": "https://x/v"}, "map": {"file": "map.png"}}),
    );
    fs::write(folder.join("video.mp4"), "12345").unwrap();
    fs::write(folder.join("map.png"), "1").unwrap();
    assert_eq!(drop_file(&bench.app, &folder, "video").unwrap(), 5);
    assert_eq!(drop_file(&bench.app, &folder, "map").unwrap(), 1);
    let manifest = bench.read_manifest(&game);
    let video = &manifest.media["video"];
    assert_eq!((video.deferred, video.bytes, video.file.as_deref()), (true, Some(5), None));
    assert!(!manifest.media.contains_key("map"));
    assert_eq!(names(&folder), ["game.json"]);
    // spec 03 R19
    assert_eq!(drop_file(&bench.app, &folder, "../../x").unwrap(), 0);
}

#[tokio::test]
async fn a_file_asked_twice_is_downloaded_once() {
    let bench = Bench::new(&[]);
    let (game, _) = known(&bench, json!({"box-back": {"deferred": true, "url": "https://x/a"}}));
    bench.tell(|_| (200, picture(1)));
    let ask = || prefetch::fetch(&bench.app, &game, "box-back");
    let (a, b) = tokio::join!(ask(), ask());
    assert!(a.unwrap().is_some() && b.unwrap().is_some());
    assert_eq!(bench.asked().len(), 1);
}
