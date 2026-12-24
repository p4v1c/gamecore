use serde_json::{Value, json};

use super::*;

fn recorded(system: &str) -> Value {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../contract/name-rules");
    serde_json::from_slice(&std::fs::read(format!("{folder}/{system}.json")).unwrap()).unwrap()
}

/// Every name `python-baseline` asked Python about.
#[test]
fn names_give_python_s_answers() {
    for (system, slashes) in [("linux", &['/'][..]), ("windows", &['/', '\\'][..])] {
        for row in recorded(system)["names"].as_array().unwrap() {
            let whole = row["name"].as_str().unwrap();
            assert_eq!(normalize(whole), row["normalize"].as_str().unwrap(), "{system}: {whole:?}");
            let reduced = without_platform(whole).unwrap_or_default();
            assert_eq!(reduced, row["without_platform"].as_str().unwrap(), "{system}: {whole:?}");
            let numbers = json!(numbers_in(whole));
            assert_eq!(numbers, row["numbers"], "{system}: {whole:?}");

            // Only the name of a file reaches these two, never a path.
            let name = whole.rsplit(slashes).next().unwrap();
            let is_place = [".", "..", ""].contains(&name);
            // The Linux edition did not know the stores.
            let is_store_url = system == "linux" && name.ends_with(".url") && name.contains(" - ");
            if is_place || is_store_url || name.contains('\\') {
                continue;
            }
            let refused = refusal(name).unwrap_or_default();
            assert_eq!(refused, row["refused_as_a_game"].as_str().unwrap(), "{system}: {whole:?}");
            let mut parsed = json!(parse(name));
            parsed["source"] = row["parse"]["source"].clone();
            assert_eq!(parsed, row["parse"], "{system}: {whole:?}");
        }
    }
}

#[test]
fn ratios_are_python_s() {
    for system in ["linux", "windows"] {
        for row in recorded(system)["ratios"].as_array().unwrap() {
            let (a, b) = (row["a"].as_str().unwrap(), row["b"].as_str().unwrap());
            // The JSON reader may be one unit off in the last place.
            assert!((ratio(a, b) - row["ratio"].as_f64().unwrap()).abs() < 1e-12, "{a} {b}");
        }
    }
}

// spec 03 R24
#[test]
fn an_article_behind_or_in_front_is_the_same_title() {
    assert_eq!(score("Legend of Zelda, The - Skyward Sword", "The Legend of Zelda - Skyward Sword"), 1.0);
    assert_eq!(normalize("Animal Crossing"), "nimalcrossing");
}

#[test]
fn the_measured_scores_are_the_ones_of_the_thresholds() {
    let near = |a, b, wanted: f64| assert!((score(a, b) - wanted).abs() < 0.005, "{a} {b} {}", score(a, b));
    near("Mario Party 4", "Mario Party 7", 0.909);
    near("Grand Theft Auto V", "Grand Theft Auto IV", 0.97);
    near("FIFA 19", "FIFA 19: Legacy Edition", 0.48);
    assert!(score("Mario Kart Wii", "Mario Kart: Double Dash!!") < 0.7);
}

#[test]
fn a_length_that_cannot_win_is_known_beforehand() {
    for (a, b) in [("fifa19", "fifa19legacyedition"), ("ab", "ab"), ("", "x"), ("abcd", "bcde")] {
        let found = ratio(a, b);
        assert!(can_exceed(a, b, found - 0.001), "{a} {b}");
    }
    assert!(!can_exceed("ab", "abcdefgh", 0.5));
}

#[test]
fn a_shop_s_entry_is_the_same_game_with_the_same_numbers() {
    assert!(is_same_game("FIFA 22", "EA SPORTS™ FIFA 22".trim_start_matches("EA SPORTS™ ")));
    assert!(is_same_game("Halo", "Halo®"));
    for (asked, other) in [("FIFA 22", "FIFA 23"), ("Grand Theft Auto V", "Grand Theft Auto IV")] {
        assert!(!is_same_game(asked, other), "{asked}");
    }
}

// spec 03 R31
#[test]
fn a_note_is_no_game_and_a_mega_drive_cartridge_is_one() {
    assert_eq!(refusal("README.md").unwrap(), "service file");
    assert_eq!(refusal("Some Game.md"), None);
    assert_eq!(refusal("Zelda.srm").unwrap(), "unplayable extension (.srm)");
    assert_eq!(refusal("covers").unwrap(), "service file");
}

#[test]
fn a_name_without_latin_letters_is_a_game() {
    assert_eq!(refusal("ゼルダの伝説.sfc"), None);
    assert_eq!(refusal("三国.sfc"), None);
    assert_eq!(refusal("An.nes").unwrap(), "name too short");
}

// spec 03 R33
#[test]
fn a_launcher_s_extension_is_not_part_of_the_title() {
    assert_eq!(parse("Celeste.lutris").title, "Celeste");
}
