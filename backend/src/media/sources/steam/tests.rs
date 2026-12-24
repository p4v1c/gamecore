use std::fs;

use super::*;
use crate::media::testing::{Bench, picture};

/// What the store says of a real game.
const FIFA: &str = "<strong>Minimum:</strong><br><ul class=\"bb_ul\"><li>Requires a 64-bit processor and \
    operating system<br></li><li><strong>OS:</strong> Windows 10 - 64-Bit (Latest Update)<br></li><li>\
    <strong>Processor:</strong> Intel Core i3-6100 @ 3.7GHz or AMD Athlon X4 880K @4GHz<br></li><li><strong>\
    Memory:</strong> 8 GB RAM<br></li><li><strong>Graphics:</strong> NVIDIA GTX 660 2GB or AMD Radeon HD 7850 \
    2GB<br></li><li><strong>Storage:</strong> 50 GB available space</li></ul>";

fn read(html: &str) -> String {
    serde_json::to_string(&read_requirements(html)).unwrap()
}

#[test]
fn the_least_pc_is_short_enough_for_one_line() {
    assert_eq!(
        read(FIFA),
        r#"{"cpu":"Intel Core i3-6100","disk":"50 GB","gpu":"NVIDIA GTX 660 2GB","os":"Windows 10 - 64-Bit","ram":"8 GB"}"#
    );
    let other = "<ul><li>Operating System *: Windows&reg; 7 SP1, Windows 10</li><li>Video Card: GeForce 8800 / \
        Radeon HD 2900</li><LI>Hard Drive: 1.5 GB HD space</li><li>DirectX: Version 9.0c</li></ul>";
    assert_eq!(read(other), r#"{"disk":"1.5 GB","gpu":"GeForce 8800","os":"Windows 7 SP1"}"#);
    assert_eq!(read("Minimum: a computer"), "{}");
    let long = read(&format!("<li>CPU: {}", "word ".repeat(20)));
    assert!(long.contains('…') && long.chars().count() < 60, "{long}");
}

/// The store, with these games.
fn store(url: &str) -> (u16, Vec<u8>) {
    let answer = if url.starts_with(SEARCH) {
        json!({"items": [{"id": 1, "name": "FIFA 23"}, {"id": 2, "name": "Portal™ 2"}, {"id": 3, "name": "Space Ace"}]})
    } else if url.starts_with(ITEMS) {
        let is_known = url.contains("%22appid%22%3A620") || url.contains("%22appid%22%3A2%7D");
        let assets = json!({"library_capsule": "box.jpg", "asset_url_format": "steam/apps/${FILENAME}?t=1"});
        json!({"response": {"store_items": if is_known { json!([{"assets": assets}]) } else { json!([]) }}})
    } else if url.starts_with(DETAILS) {
        json!({"2": {"success": true, "data": {"type": "game", "pc_requirements": {"minimum": FIFA}}},
            "9": {"success": true, "data": {"type": "music", "pc_requirements": []}}})
    } else if url == "https://shared.steamstatic.com/store_item_assets/steam/apps/box.jpg?t=1" {
        return (200, picture(1));
    } else {
        return (404, vec![]);
    };
    (200, answer.to_string().into_bytes())
}

// spec 03 R34
#[test]
fn another_episode_is_not_the_game() {
    let bench = Bench::new(&[]);
    bench.tell(store);
    assert_eq!(find(&bench.app, "FIFA 22"), Ok(None));
    assert_eq!(find(&bench.app, "Portal 2"), Ok(Some(2)));
    assert_eq!(requirements(&bench.app, 2).unwrap().len(), 5);
    assert!(requirements(&bench.app, 9).unwrap().is_empty());
    bench.tell(|_| (0, vec![]));
    assert!(find(&bench.app, "Portal 2").is_err());
}

// spec 03 R35
#[test]
fn a_shortcut_names_its_game_unless_it_was_added_by_hand() {
    let bench = Bench::new(&[]);
    bench.tell(store);
    let shortcut = |name: &str, id: &str| {
        let path = bench.folder.path().join(name);
        fs::write(&path, format!("[InternetShortcut]\r\nURL=steam://rungameid/{id}\r\n")).unwrap();
        path
    };
    let renamed = shortcut("The Witcher Remastered.url", "620");
    assert!(cover(&bench.app, &renamed).unwrap().is_some());
    assert!(!bench.asked().iter().any(|url| url.starts_with(SEARCH)));
    let by_hand = shortcut("Space Ape.url", "13245678901234567890");
    assert_eq!(cover(&bench.app, &by_hand), Ok(None));
    assert!(cover(&bench.app, &bench.folder.path().join("Portal 2.lnk")).unwrap().is_some());
}
