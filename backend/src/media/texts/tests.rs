use std::fs;

use super::*;
use crate::media::testing::{Bench, KEYS, record, screenscraper_game};

const NES: &str = "Nintendo Entertainment System";

fn put(bench: &Bench, game: &Game, content: &Value) {
    let path = game.text_file(&bench.app.paths);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content.to_string()).unwrap();
}

async fn ask(bench: &Bench, game: &Game) -> (Option<Value>, usize) {
    bench.asked();
    let found = text(&bench.app, game.clone()).await.unwrap();
    (found, bench.asked().len())
}

// spec 03 R20
#[test]
fn the_first_seven_keys_keep_their_type_and_rating_is_the_age() {
    let manifest: Manifest = serde_json::from_value(json!({"found": true, "source": "screenscraper",
        "lang": "en", "meta": {"title": "T", "year": "1997", "genres": ["Racing"], "players": "1-4",
        "rating": 0.85, "classifications": {"PEGI": "3"}, "rating_count": 12}}))
    .unwrap();
    assert_eq!(
        from_manifest(&manifest),
        json!({"found": true, "title": "T", "description": "", "year": "1997", "genres": ["Racing"],
            "players": 4, "rating": "3", "source": "screenscraper", "lang": "en", "developer": "",
            "publisher": "", "released": "", "players_label": "1-4", "score": 0.85, "score_count": 12,
            "classifications": {"PEGI": "3"}, "platform": "", "requirements": {}})
    );
    for (label, wanted) in [("4+", 4), ("", 0), ("2", 2), ("1 - 16", 16)] {
        assert_eq!(players(label), wanted, "{label}");
    }
}

// spec 03 R21
#[tokio::test]
async fn a_text_in_another_language_is_asked_again_and_an_old_one_once() {
    let bench = Bench::new(&KEYS);
    bench.tell(|url| {
        if url.contains("jeuInfos") {
            screenscraper_game("Some Game", json!([]), Value::Null)
        } else {
            (404, vec![])
        }
    });
    for (kept, is_kept) in [
        (json!({"found": true, "source": "screenscraper", "lang": "en"}), true),
        (json!({"found": true, "source": "screenscraper", "lang": "fr"}), false),
        (json!({"found": true, "source": "thegamesdb"}), true),
        (json!({"found": true, "title": "Older than the sources"}), false),
    ] {
        let game = bench.game("nes", "Some Game.nes", json!({}), Some(b"x"));
        let _ = fs::remove_dir_all(bench.app.paths.media());
        put(&bench, &game, &kept);
        let (found, asked) = ask(&bench, &game).await;
        assert_eq!((found == Some(kept.clone()), asked == 0), (is_kept, is_kept), "{kept}");
        assert_eq!(ask(&bench, &game).await.1, 0, "{kept}: once");
    }
}

#[tokio::test]
async fn a_refusal_names_who_gave_it_and_silence_is_none() {
    let bench = Bench::new(&[("THEGAMESDB_API_KEY", "key")]);
    bench.index(&record(1, "Tetris", NES), None);
    let game = bench.game("nes", "Unknown.nes", json!({"tgdbId": 7, "launchbox": [NES]}), None);
    let path = game.text_file(&bench.app.paths);
    bench.tell(|_| (429, vec![]));
    assert_eq!(ask(&bench, &game).await.0, None);
    assert!(!path.exists());
    bench.tell(|_| (200, br#"{"data": {"games": []}}"#.to_vec()));
    assert_eq!(ask(&bench, &game).await.0, None);
    let kept: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(kept, json!({"found": false, "tiers_tried": ["launchbox", "thegamesdb"]}));
    assert_eq!(ask(&bench, &game).await.1, 0);
    // One of the present edition: both sources of manifests, not TheGamesDB.
    put(&bench, &game, &json!({"found": false, "tiers_tried": ["gamemedia"]}));
    assert_eq!(ask(&bench, &game).await.1, 1);
}

#[tokio::test]
async fn thegamesdb_answers_when_nobody_else_knows() {
    let bench = Bench::new(&[("THEGAMESDB_API_KEY", "key")]);
    bench.tell(|url| {
        let answer = if url.contains("/Genres") {
            json!({"data": {"genres": {"8": {"id": 8, "name": "Platform"}}}})
        } else {
            json!({"data": {"games": [{"id": 1, "game_title": "Some Game", "release_date": "1985-09-13",
                "overview": "Words", "players": 2, "rating": null, "genres": [8, 99]}]}})
        };
        (200, answer.to_string().into_bytes())
    });
    let game = bench.game("nes", "Some Game (USA).nes", json!({"tgdbId": 7}), None);
    let wanted = json!({"found": true, "title": "Some Game", "description": "Words", "year": "1985",
        "genres": ["Platform"], "players": 2, "rating": "", "source": "thegamesdb"});
    assert_eq!(ask(&bench, &game).await, (Some(wanted.clone()), 2));
    assert_eq!(ask(&bench, &game).await, (Some(wanted), 0));
}

// spec 03 R40
#[tokio::test]
async fn a_broken_file_is_looked_for_again_and_a_text_outlives_the_network() {
    let bench = Bench::new(&KEYS);
    let game = bench.game("nes", "Some Game.nes", json!({}), None);
    let kept = json!({"found": true, "source": "launchbox", "lang": "fr", "title": "Ancien"});
    put(&bench, &game, &kept);
    assert_eq!(ask(&bench, &game).await.0, Some(kept));
    fs::write(game.text_file(&bench.app.paths), "{\"found\": tr").unwrap();
    assert_eq!(ask(&bench, &game).await.0, None);
}
