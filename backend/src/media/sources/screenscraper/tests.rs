use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use serde_json::{Value, json};

use super::*;
use crate::media::{
    matching,
    sources::{Hit, Question},
    testing::{Bench, KEYS, consoles, screenscraper_game},
    web::Unreachable,
};

fn ask(
    bench: &Bench,
    question: &Question,
    rom: Option<&std::path::Path>,
) -> Result<Option<Hit>, Unreachable> {
    search(&bench.app, question, rom.and_then(hashes_of).as_ref(), true)
}

fn question(name: &str, consoles: &[u32]) -> Question {
    Question {
        parsed: matching::parse(name),
        name: name.to_owned(),
        consoles: consoles.to_vec(),
        ..Question::default()
    }
}

fn field(url: &str, name: &str) -> Option<String> {
    let pairs = url.split_once('?')?.1.split('&').filter_map(|pair| pair.split_once('='));
    let mut found = pairs.filter(|(known, _)| *known == name);
    found.next().map(|(_, value)| value.to_owned())
}

/// The danger is a ban of every GameCore: the real pace, over questions and files of several threads.
#[test]
fn every_request_is_one_second_and_a_fifth_after_the_one_before() {
    let bench = Bench::new(&KEYS);
    bench.app.media.screenscraper.is_hurried.store(false, Ordering::Relaxed);
    let running = Arc::new(AtomicUsize::new(0));
    let most = Arc::new(AtomicUsize::new(0));
    let (now, seen) = (running, most.clone());
    bench.tell(move |_| {
        seen.fetch_max(now.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
        thread::sleep(Duration::from_millis(50));
        now.fetch_sub(1, Ordering::SeqCst);
        (404, vec![])
    });
    let start = Instant::now();
    thread::scope(|scope| {
        for _ in 0..2 {
            scope.spawn(|| client::call(&bench.app, "jeuInfos.php", &[]).unwrap());
        }
        scope.spawn(|| {
            let target = bench.folder.path().join("x");
            download(&bench.app, "https://neoclone.screenscraper.fr/a?b=c", &target).unwrap_err();
        });
    });
    let times = bench.app.media.web.times();
    assert_eq!((times.len(), most.load(Ordering::SeqCst)), (3, 1));
    assert!(times[0] - start < Duration::from_millis(1195), "the first does not wait");
    for pair in times.windows(2) {
        assert!(pair[1] - pair[0] >= Duration::from_millis(1195), "{:?}", pair[1] - pair[0]);
    }
}

// spec 03 R23
#[test]
fn an_emulator_of_two_consoles_asks_both_and_a_weak_answer_does_not_stop_it() {
    let bench = Bench::new(&KEYS);
    bench.tell(|url| match field(url, "systemeid").as_deref() {
        None if url.contains("systemesListe") => consoles(),
        Some("16") => screenscraper_game("Mario Kart Wii", json!([]), Value::Null),
        _ => screenscraper_game("Mario Kart: Double Dash!!", json!([]), Value::Null),
    });
    let game = bench.game("dolphin", "Mario Kart Wii.rvz", json!({"mediaAlias": ["gamecube", "wii"]}), None);
    let found = consoles_for(&bench.app, &game);
    assert_eq!(
        (found.ids.as_slice(), found.launchbox.as_deref()),
        (&[13, 16][..], Some("Nintendo GameCube"))
    );
    let hit = ask(&bench, &question("Mario Kart Wii.rvz", &found.ids), None).unwrap().unwrap();
    assert_eq!((hit.meta.title.as_str(), hit.matched_by.as_str()), ("Mario Kart Wii", "name"));
}

#[test]
fn the_extension_goes_first_when_it_says_something() {
    let bench = Bench::new(&KEYS);
    bench.tell(|_| consoles());
    let ids = |system: &str, name: &str, alias: Value| {
        consoles_for(&bench.app, &bench.game(system, name, json!({"mediaAlias": alias}), None)).ids
    };
    assert_eq!(ids("dolphin", "a.wbfs", json!(["gamecube", "wii"])), [16, 13]);
    assert_eq!(ids("dolphin", "a.iso", json!(["wii"])), [13, 16]);
    assert_eq!(ids("mesen", "a.zip", json!([])), [3], "a tile whose pack is gone");
    assert_eq!(bench.asked().len(), 1, "the list is asked once");
    assert!(bench.app.paths.media().join("systems.json").is_file());
}

// spec 03 R25
#[test]
fn only_a_digest_the_server_gives_back_is_a_proof() {
    let bench = Bench::new(&KEYS);
    let rom = bench.folder.path().join("Wrong Name.nes");
    std::fs::write(&rom, "abc").unwrap();
    let hashes = hashes_of(&rom).unwrap();
    assert_eq!((hashes.crc.as_str(), hashes.size.as_str()), ("352441c2", "3"));
    assert_eq!(hashes.md5, "900150983cd24fb0d6963f7d28e17f72");
    assert_eq!(hashes.sha1, "a9993e364706816aba3e25717850c26c9cd0d89d");
    for (echo, wanted, requests) in [
        (json!({"romcrc": "352441C2"}), "hash", 1),
        (json!({"romcrc": "00000000"}), "name (hash sent, not confirmed) (weak, 33%)", 3),
        (json!({}), "hash (unverifiable)", 3),
    ] {
        bench.tell(move |_| screenscraper_game("Real Title", json!([]), echo.clone()));
        let hit = ask(&bench, &question("Wrong Name.nes", &[3]), Some(&rom)).unwrap().unwrap();
        assert_eq!(hit.matched_by, wanted);
        let asked = bench.asked();
        assert_eq!(asked.len(), requests, "{wanted}");
        assert_eq!(field(&asked[0], "systemeid"), None);
        if requests == 3 {
            assert_eq!(field(&asked[2], "crc"), None);
            assert_eq!(field(&asked[2], "romtaille").unwrap(), "3");
        }
    }
}

#[test]
fn a_container_or_a_shortcut_has_no_useful_digest() {
    let folder = tempfile::tempdir().unwrap();
    for (name, wanted) in [("a.zip", true), ("a.CHD", false), ("a.url", false), ("a.lutris", false)] {
        let path = folder.path().join(name);
        std::fs::write(&path, "x").unwrap();
        assert_eq!(hashes_of(&path).is_some(), wanted, "{name}");
    }
    assert!(hashes_of(folder.path()).is_none());
}

// spec 03 R26
#[test]
fn a_console_in_the_name_is_dropped_only_when_nothing_was_found() {
    let bench = Bench::new(&KEYS);
    let name = "FIFA 22 Nintendo Switch Legacy Edition [0100216014472000][v0][US].nsp";
    bench.tell(|url| match field(url, "romnom").unwrap() {
        name if name.starts_with("FIFA+22+Legacy") => {
            screenscraper_game("FIFA 22 - Legacy Edition", json!([]), Value::Null)
        }
        name if name.contains("Sports") => {
            screenscraper_game("Nintendo Switch Sports", json!([]), Value::Null)
        }
        _ => (404, vec![]),
    });
    let rom = bench.folder.path().join("dump.nsp");
    std::fs::write(&rom, "x").unwrap();
    let hit = ask(&bench, &question(name, &[225]), Some(&rom)).unwrap().unwrap();
    assert_eq!(hit.matched_by, "name, console name dropped");
    let asked = bench.asked();
    assert_eq!(asked.len(), 4);
    assert_eq!((field(&asked[3], "crc"), field(&asked[3], "systemeid")), (None, Some("225".into())));

    let hit = ask(&bench, &question("Nintendo Switch Sports.nsp", &[225]), None).unwrap().unwrap();
    assert_eq!((hit.matched_by.as_str(), bench.asked().len()), ("name", 1));

    // A worse second answer changes nothing.
    bench.tell(|url| {
        let is_first = field(url, "romnom").unwrap().contains("Switch");
        screenscraper_game(
            if is_first { "Zelda Nintendo Switch Edition" } else { "Other" },
            json!([]),
            json!({}),
        )
    });
    let hit = ask(&bench, &question("Zelda Nintendo Switch Editio.nsp", &[225]), None).unwrap().unwrap();
    assert_eq!(hit.meta.title, "Zelda Nintendo Switch Edition");
}

// spec 03 R29
#[test]
fn a_refusal_closes_for_an_hour_and_too_many_threads_does_not() {
    let sentence = |text: &'static str| move |_: &str| (200, text.as_bytes().to_vec());
    let refused = |bench: &Bench| {
        client::call(&bench.app, "jeuInfos.php", &[]).unwrap_err();
        let first = bench.asked().len();
        client::call(&bench.app, "jeuInfos.php", &[]).unwrap_err();
        (first, bench.asked().len())
    };
    let bench = Bench::new(&KEYS);
    bench.tell(sentence("Votre quota de scrape est dépassé pour aujourd'hui"));
    assert_eq!(refused(&bench), (1, 0));
    let bench = Bench::new(&KEYS);
    bench.tell(|_| (430, vec![]));
    assert_eq!(refused(&bench), (1, 0));
    for page in [(429, "x"), (200, "Le nombre maximum threads est atteint"), (0, ""), (200, "{bad")] {
        let bench = Bench::new(&KEYS);
        bench.tell(move |_| (page.0, page.1.as_bytes().to_vec()));
        assert_eq!(refused(&bench), (3, 3), "{page:?}");
    }
    let bench = Bench::new(&KEYS);
    bench.tell(|_| (401, vec![]));
    assert_eq!(refused(&bench), (1, 1));
}

#[test]
fn the_last_request_of_the_day_is_the_last() {
    let bench = Bench::new(&KEYS);
    let spent =
        json!({"response": {"ssuser": {"maxrequestsperday": "10", "requeststoday": "10"}, "jeu": {}}});
    bench.tell(move |_| (200, spent.to_string().into_bytes()));
    assert!(client::call(&bench.app, "jeuInfos.php", &[]).unwrap().is_some());
    assert!(client::call(&bench.app, "jeuInfos.php", &[]).is_err());
    assert_eq!(bench.asked().len(), 1);
}

// spec 03 R29
#[test]
fn without_the_list_of_consoles_no_game_is_unknown() {
    let bench = Bench::new(&KEYS);
    bench.tell(|url| if url.contains("systemesListe") { (0, vec![]) } else { (404, vec![]) });
    let game = bench.game("nes", "Some Game.nes", json!({}), Some(b"x"));
    let found = consoles_for(&bench.app, &game);
    assert!(found.is_list_empty && found.ids.is_empty());
    bench.asked();
    consoles_for(&bench.app, &game);
    assert!(bench.asked().is_empty(), "not asked again at once");
    let hashes = hashes_of(game.rom.as_ref().unwrap());
    let question = question("Some Game.nes", &[]);
    assert!(search(&bench.app, &question, hashes.as_ref(), false).is_err());
    assert_eq!(search(&bench.app, &question, hashes.as_ref(), true).unwrap().map(|_| ()), None);
    assert!(search(&bench.app, &question, None, true).is_err(), "nothing to ask by");
}

// spec 03 R16
#[test]
fn the_keys_go_to_their_server_only_and_never_into_words() {
    let bench = Bench::new(&KEYS);
    let kept = Arc::new(Mutex::new(Vec::new()));
    let seen = kept.clone();
    bench.tell(move |url| {
        seen.lock().unwrap().push(url.to_owned());
        (200, b"Erreur de login : member&secret / dev+secret / dev secret".to_vec())
    });
    let error = client::call(&bench.app, "jeuInfos.php", &[]).unwrap_err().to_string();
    assert!(error.starts_with("Erreur de login"), "{error}");
    assert!(!error.contains("dev secret") && !error.contains("member&secret"), "{error}");

    let bench = Bench::new(&KEYS);
    let target = bench.folder.path().join("x");
    bench.tell(|_| (200, vec![1]));
    for (address, has_keys) in [
        ("https://neoclone.screenscraper.fr/api2/mediaJeu.php?media=a", true),
        ("https://screenscraper.fr.example.com/a?media=a", false),
        ("https://example.com/screenscraper.fr?media=a", false),
        ("http://www.screenscraper.fr/a?media=a", false),
    ] {
        download(&bench.app, address, &target).unwrap();
        let asked = bench.asked().remove(0);
        assert_eq!(asked.contains("devpassword=dev+secret"), has_keys, "{asked}");
        assert_eq!(client::without_keys(&asked), address);
    }
}

#[test]
fn an_answer_is_read_with_its_holes() {
    let english = ["en".to_owned(), "fr".to_owned()];
    let game = json!({
        "noms": [{"region": "jp", "text": "J"}, {"region": "fr", "text": "F"}],
        "synopsis": [{"langue": "fr", "text": "Bonjour"}, {"langue": "en", "text": "Hello"}],
        "dates": [{"region": "us", "text": "11/1993"}],
        "genres": [{"noms": [{"langue": "de", "text": "Rennen"}]}, {"noms": null}],
        "note": {"text": "17"}, "developpeur": null, "joueurs": {"text": "1-4"},
        "classifications": [{"type": "PEGI", "text": "3"}, {"type": "ESRB", "text": "E"}],
        "medias": [
            {"type": "box-2D", "region": "us", "url": "https://s/1?ssid=me&x=a b"},
            {"type": "box-2D", "region": "eu", "url": "https://s/2"},
            {"type": "box-2D", "region": "eu", "url": "https://s/3"},
            {"type": "ss", "region": "xx", "url": "https://s/4"},
            {"type": "video"},
        ],
    });
    let meta = answer::meta(&game, &english, Some("eu"));
    assert_eq!((meta.title.as_str(), meta.description.as_str(), meta.year.as_str()), ("F", "Hello", "1993"));
    assert_eq!(
        (meta.genres, meta.rating, meta.rating_20.as_str()),
        (vec!["Rennen".into()], Some(0.85), "17")
    );
    assert_eq!((meta.esrb.as_str(), meta.players.as_str()), ("E", "1-4"));
    let media = answer::media(&game, Some("eu"));
    let urls: Vec<_> = media.iter().map(|offer| (offer.slug.as_str(), offer.url.as_str())).collect();
    assert_eq!(urls, [("box-front", "https://s/2"), ("screenshot-gameplay", "https://s/4")]);
    let media = answer::media(&game, Some("us"));
    assert_eq!(media[0].url, "https://s/1?x=a+b");
    let empty = answer::meta(&Value::Null, &english, None);
    assert_eq!((empty.title.as_str(), empty.rating), ("", None));
}

#[test]
fn a_name_in_another_script_is_taken_only_when_it_is_the_same() {
    let bench = Bench::new(&KEYS);
    for (name, is_found) in [("ゼルダの伝説", true), ("ポケットモンスター", false)] {
        bench.tell(move |_| screenscraper_game(name, json!([]), Value::Null));
        let found = ask(&bench, &question("ゼルダの伝説 (Japan).sfc", &[3]), None).unwrap();
        assert_eq!(found.is_some(), is_found, "{name}");
    }
}

#[test]
fn a_closed_server_is_not_waited_for() {
    let bench = Bench::new(&KEYS);
    bench.tell(|_| (430, vec![]));
    client::call(&bench.app, "jeuInfos.php", &[]).unwrap_err();
    bench.app.media.screenscraper.is_hurried.store(false, Ordering::Relaxed);
    let start = Instant::now();
    client::call(&bench.app, "jeuInfos.php", &[]).unwrap_err();
    download(&bench.app, "https://neoclone.screenscraper.fr/a?b=c", &bench.folder.path().join("x"))
        .unwrap_err();
    assert_eq!(bench.asked().len(), 1);
    assert!(start.elapsed() < Duration::from_millis(1195), "it waited its turn");
}

/// 403 is about that file alone; the others say that the program or the account is refused.
#[test]
fn a_refused_file_closes_the_questions_only_when_the_quota_is_used_up() {
    for (code, wanted) in [(403, 1), (423, 0), (426, 0), (430, 0), (431, 0)] {
        let bench = Bench::new(&KEYS);
        bench.tell(move |url| (if url.contains("/a?") { code } else { 404 }, vec![]));
        let target = bench.folder.path().join("x");
        download(&bench.app, "https://neoclone.screenscraper.fr/a?b=c", &target).unwrap_err();
        bench.asked();
        let _ = client::call(&bench.app, "jeuInfos.php", &[]);
        assert_eq!(bench.asked().len(), wanted, "{code}");
    }
}
