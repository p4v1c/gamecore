use std::fs;

use axum::body::to_bytes;

use super::*;
use crate::media::testing::{Bench, KEYS, picture};

async fn answered(answer: Result<Response>) -> (u16, HeaderMap, Vec<u8>) {
    let answer = answer.into_response();
    let (parts, body) = answer.into_parts();
    (parts.status.as_u16(), parts.headers, to_bytes(body, usize::MAX).await.unwrap().into())
}

fn words(body: &[u8]) -> Value {
    serde_json::from_slice(body).unwrap()
}

fn known(bench: &Bench, media: Value) -> Game {
    let game = bench.game("nes", "Some Game.nes", json!({}), None);
    // In another language: given as it is all the same.
    bench.manifest(
        &game,
        json!({"found": true, "source": "launchbox", "matched_by": "nom", "lang": "fr",
        "meta": {"title": "T"}, "media": media}),
    );
    game
}

#[test]
fn a_refresh_is_asked_in_every_way_a_page_writes_it() {
    let read = |text: Option<&str>| Asked { refresh: text.map(str::to_owned) }.is_refresh();
    for (text, wanted) in [(None, false), (Some("1"), true), (Some("On"), true), (Some("f"), false)] {
        assert_eq!(read(text).unwrap(), wanted, "{text:?}");
    }
    for text in ["", "maybe", "2"] {
        assert!(matches!(read(Some(text)), Err(Error::Refused { status, .. }) if status == 422));
    }
}

// spec 03 R16, R28
#[tokio::test]
async fn the_list_shows_what_there_is_without_its_address() {
    let bench = Bench::new(&KEYS);
    let game = known(
        &bench,
        json!({
            "box-front": {"file": "box-front.png", "url": "https://x/secret", "region": "eu", "category": "box", "kind": "image"},
            "video": {"deferred": true, "url": "https://x/secret"},
            "box-back": {"blank": true, "url": "https://x/secret"},
        }),
    );
    let found = listed(manifest(&bench.app, &game, false).await.unwrap());
    assert!(!found.to_string().contains("https://"));
    assert_eq!(found["matched_by"], "name");
    assert_eq!(
        found["media"],
        json!({"box-front": {"category": "box", "kind": "image", "region": "eu", "cached": true},
            "video": {"category": "video", "kind": "video", "region": "", "cached": false}})
    );
    assert!(bench.asked().is_empty());
}

// spec 03 R22
#[tokio::test]
async fn no_source_is_not_an_unknown_game() {
    let bench = Bench::new(&[]);
    let game = bench.game("nes", "Some Game.nes", json!({}), None);
    let found = listed(manifest(&bench.app, &game, false).await.unwrap());
    assert_eq!(
        found,
        json!({"found": false, "available": false, "media": {}, "meta": {}, "notes": ["no media source configured"]})
    );
    let (status, _, body) = answered(one_media(&bench.app, game, "box-front", &HeaderMap::new()).await).await;
    assert_eq!((status, words(&body)), (404, json!({"detail": "No media source configured"})));

    let bench = Bench::new(&KEYS);
    let game = bench.game("nes", "Some Game.nes", json!({}), None);
    let found = listed(manifest(&bench.app, &game, false).await.unwrap());
    assert_eq!((&found["available"], &found["unreachable"]), (&json!(true), &json!(true)));
}

// spec 03 R19
#[tokio::test]
async fn one_file_is_sent_or_the_page_reads_why() {
    let bench = Bench::new(&[]);
    let page = |status| move |_: &str| (status, if status == 200 { picture(1) } else { vec![] });
    bench.tell(page(200));
    let media = json!({"box-front": {"deferred": true, "url": "https://x/a"}, "gone": {"deferred": true, "url": "https://x/b"},
        "../../x": {"deferred": true, "url": "https://x/c"}, "manual": {"file": "manual.pdf"}, "box-back": {"blank": true}});
    let game = known(&bench, media);
    let ask = |slug: &'static str| {
        let (app, game) = (bench.app.clone(), game.clone());
        async move { answered(one_media(&app, game, slug, &HeaderMap::new()).await).await }
    };
    let (status, headers, body) = ask("box-front").await;
    assert_eq!((status, body), (200, picture(1)));
    assert_eq!(
        (headers["content-type"].as_bytes(), headers["cache-control"].as_bytes()),
        (&b"image/png"[..], &b"no-cache"[..])
    );
    let (status, _, body) = ask("poster").await;
    assert_eq!(status, 404);
    assert_eq!(
        words(&body),
        json!({"detail": {"detail": "No media of type 'poster' for this game",
        "available": ["../../x", "box-back", "box-front", "gone", "manual"]}})
    );
    fs::write(game.folder(&bench.app.paths).join("manual.pdf"), "%PDF").unwrap();
    assert_eq!(ask("manual").await.1["content-type"], "application/pdf");
    bench.tell(page(500));
    bench.asked();
    for slug in ["gone", "box-back", "../../x"] {
        let (status, _, body) = ask(slug).await;
        assert_eq!((status, words(&body)), (502, json!({"detail": format!("Could not fetch '{slug}'")})));
    }
    assert_eq!(bench.asked(), ["https://x/b"]);
}

// spec 03 R15
#[tokio::test]
async fn a_cover_the_page_already_has_is_not_sent_again() {
    let bench = Bench::new(&[]);
    let game = bench.game("nes", "Pokemon - Sapphire.nes", json!({}), None);
    let folder = bench.app.paths.covers().join("nes");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("Pokemon - Sapphire.jpg"), "a picture").unwrap();
    let path = covers::cover(&bench.app, game, false).await.unwrap().unwrap();
    let first = send(path.clone(), Cache::Ask, &HeaderMap::new()).await;
    assert_eq!(
        (first.status().as_u16(), first.headers()["cache-control"].as_bytes()),
        (200, &b"no-cache"[..])
    );
    let known = HeaderMap::from_iter([(header::IF_NONE_MATCH, first.headers()["etag"].clone())]);
    assert_eq!(send(path, Cache::Ask, &known).await.status().as_u16(), 304);
}
