use std::{fs, io::Read};

use flate2::read::GzDecoder;
use serde_json::json;

use super::*;
use crate::media::{
    matching,
    sources::{Hit, Question},
    testing::{Bench, dump, image, record},
};

fn find(bench: &Bench, name: &str, platforms: &[&str]) -> Option<Hit> {
    find_from(bench, name, platforms, 0.72)
}

fn find_from(bench: &Bench, name: &str, platforms: &[&str], cutoff: f64) -> Option<Hit> {
    let question = Question {
        parsed: matching::parse(name),
        name: name.to_owned(),
        platforms: platforms.iter().map(|name| (*name).to_owned()).collect(),
        cutoff,
        ..Question::default()
    };
    search(&bench.app, &question).unwrap()
}

fn title(hit: Option<Hit>) -> String {
    hit.map(|hit| hit.meta.title).unwrap_or_default()
}

const PS3: &str = "Sony Playstation 3";

// spec 03 R32
#[test]
fn a_game_is_found_with_all_the_dump_says() {
    let bench = Bench::new(&[]);
    assert!(!is_ready(&bench.app));
    let game = "<Game><Name>Tom &amp; Jerry &#233;</Name><DatabaseID>7</DatabaseID>
        <ReleaseDate>1997-09-30T00:00:00-07:00</ReleaseDate><Overview>Line one\r
Line &lt;two&gt;</Overview><Platform>Sony Playstation</Platform><MaxPlayers>2</MaxPlayers>
        <Genres>Racing;  Action </Genres><CommunityRating>4.1</CommunityRating><Unknown><Deep>x</Deep></Unknown>
        <CommunityRatingCount>12</CommunityRatingCount><Cooperative>true</Cooperative><ESRB>E - Everyone</ESRB>
        <WikipediaURL>https://w/x</WikipediaURL></Game>
        <Game><Name>No number</Name></Game><Game><DatabaseID>7</DatabaseID><Name>Twice</Name></Game>";
    let pictures = [
        image(7, "Box - Front", "Japan", "j.jpg"),
        image(7, "Box - Front", "Europe", "folder/e é.jpg"),
        image(7, "Screenshot - Gameplay", "", "1.jpg"),
        image(7, "Screenshot - Gameplay", "", "2.jpg"),
        image(7, "Screenshot - Gameplay", "", "3.jpg"),
        image(7, "Screenshot - Gameplay", "", "4.jpg"),
    ];
    bench.index(&format!("{game}{}", pictures.concat()), None);
    assert!(is_ready(&bench.app));
    let hit = find(&bench, "Tom & Jerry e (Europe).cue", &["psx"]).unwrap();
    assert_eq!((hit.source, hit.matched_by.as_str(), &hit.game_id), ("launchbox", "name (100%)", &json!(7)));
    let meta = &hit.meta;
    assert_eq!((meta.title.as_str(), meta.year.as_str()), ("Tom & Jerry é", "1997"));
    assert_eq!((meta.description.as_str(), meta.released.as_str()), ("Line one\nLine <two>", "1997-09-30"));
    assert_eq!((meta.genres.clone(), meta.players.as_str()), (vec!["Racing".into(), "Action".into()], "2"));
    assert_eq!((meta.rating, meta.rating_count, meta.coop), (Some(0.82), Some(12), Some(true)));
    assert_eq!((meta.esrb.as_str(), meta.platform.as_str()), ("E - Everyone", "Sony Playstation"));
    assert_eq!(meta.others["wiki_url"], "https://w/x");
    let media: Vec<_> = hit.media.iter().map(|offer| (offer.slug.as_str(), offer.url.as_str())).collect();
    let cdn = "https://images.launchbox-app.com";
    assert_eq!(
        media,
        [
            ("box-front", format!("{cdn}/folder/e%20%C3%A9.jpg").as_str()),
            ("screenshot-gameplay", &format!("{cdn}/1.jpg")),
            ("screenshot-gameplay-2", &format!("{cdn}/2.jpg")),
            ("screenshot-gameplay-3", &format!("{cdn}/3.jpg")),
        ]
    );
    let left: Vec<_> = fs::read_dir(bench.app.paths.media_index()).unwrap().collect();
    assert_eq!(left.len(), 1, "the dump is not kept");
}

// spec 03 R27
#[test]
fn a_subtitle_is_the_same_game_when_there_is_one_only() {
    let bench = Bench::new(&[]);
    let games = [
        record(1, "FIFA 19: Legacy Edition", PS3),
        record(2, "FIFA 09", PS3),
        record(3, "Mario Party Superstars", PS3),
        record(4, "Uncharted: Drake's Fortune", PS3),
        record(5, "Uncharted - Among Thieves", PS3),
    ];
    bench.index(&games.concat(), None);
    assert_eq!(title(find(&bench, "FIFA 19", &[PS3])), "FIFA 19: Legacy Edition");
    for name in ["Mario Party", "Uncharted", "FIFA 23"] {
        assert_eq!(title(find(&bench, name, &[PS3])), "", "{name}");
    }
}

// spec 03 R30
#[test]
fn a_game_is_searched_on_its_own_consoles() {
    let bench = Bench::new(&[]);
    let games = [
        record(1, "Burnout", "Sony Playstation 2"),
        record(2, "Metal Slug: Super Vehicle-001", "Arcade"),
        record(3, "Ikaruga", "Arcade"),
        record(4, "Sonic & Knuckles", "Sega Genesis").replace('&', "&amp;"),
        record(5, "Halo: Combat Evolved", "Microsoft Xbox"),
        "<GameAlternateName><DatabaseID>5</DatabaseID><AlternateName>Halo 1</AlternateName></GameAlternateName>"
            .to_owned(),
    ];
    let mame = "<MameFile><FileName>mslug</FileName><Name>Metal Slug - Super Vehicle-001</Name></MameFile>";
    bench.index(&games.concat(), Some(mame));
    assert_eq!(title(find(&bench, "Burnout.iso", &["Microsoft Xbox 360"])), "");
    assert_eq!(title(find(&bench, "Burnout.iso", &["x360", "ps2"])), "Burnout");
    assert_eq!(title(find(&bench, "mslug.zip", &["Arcade"])), "Metal Slug: Super Vehicle-001");
    assert_eq!(title(find(&bench, "ikarugb.zip", &["Arcade"])), "");
    assert_eq!(title(find(&bench, "Halo 1.iso", &["xbox"])), "Halo: Combat Evolved");
    assert_eq!(title(find(&bench, "Sonic & Knuckles (Virtual Console).wad", &["wii"])), "Sonic & Knuckles");
}

#[test]
fn another_episode_is_never_taken_and_a_pc_game_needs_its_title() {
    let bench = Bench::new(&[]);
    let games = [record(1, "Choplifter III", "Nintendo Game Boy"), record(2, "Space Ace", "Windows")];
    bench.index(&games.concat(), None);
    assert_eq!(title(find(&bench, "Choplifter II.gb", &["gb"])), "");
    let hit = find(&bench, "Choplifters III.gb", &["gb"]).unwrap();
    assert_eq!(hit.matched_by, "name (96%)");
    // spec 03 R35
    assert_eq!(title(find_from(&bench, "Space Ape.url", &["Windows"], 1.0)), "");
}

/// Made by the Python edition of the same day from three games: its `build_index`, run on a small dump.
#[test]
fn an_index_made_by_the_present_edition_is_read() {
    let bench = Bench::new(&[]);
    let folder = bench.app.paths.media_index();
    fs::create_dir_all(&folder).unwrap();
    // As text: the contract test reads every file of the sources.
    let hex: String = include_str!("python-index.gz.hex").split_whitespace().collect();
    let packed: Vec<u8> =
        (0..hex.len()).step_by(2).map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap()).collect();
    let mut index = Vec::new();
    GzDecoder::new(packed.as_slice()).read_to_end(&mut index).unwrap();
    fs::write(folder.join(FILE), index).unwrap();
    assert!(is_ready(&bench.app));
    let hit = find(&bench, "Legend of Zelda, The - Skyward Sword (Europe).wbfs", &["wii"]).unwrap();
    assert_eq!(hit.meta.title, "The Legend of Zelda: Skyward Sword");
    assert_eq!(hit.meta.description, "An invented synopsis, with é.");
    assert_eq!(hit.media.len(), 1);
    assert_eq!(title(find(&bench, "mslug.zip", &["Arcade"])), "Metal Slug: Super Vehicle-001");
    assert_eq!(title(find(&bench, "Animal Crossing.gcm", &["gamecube"])), "Animal Crossing");
}

#[test]
fn a_dump_that_is_cut_leaves_the_former_index() {
    let bench = Bench::new(&[]);
    bench.index(&record(1, "Tetris", "Nintendo Game Boy"), None);
    let whole = dump(&record(2, "Other", "Nintendo Game Boy"), None);
    for bad in
        [whole[..whole.len() / 2].to_vec(), b"no zip".to_vec(), dump("", None), dump("<Game><Name>", None)]
    {
        bench.tell(move |_| (200, bad.clone()));
        build(&bench.app, || true).unwrap_err();
        assert_eq!(title(find(&bench, "Tetris.gb", &["gb"])), "Tetris");
        assert_eq!(fs::read_dir(bench.app.paths.media_index()).unwrap().count(), 1);
    }
}

#[test]
fn an_index_of_another_version_is_not_used() {
    let bench = Bench::new(&[]);
    bench.index(&record(1, "Tetris", "Nintendo Game Boy"), None);
    let index = rusqlite::Connection::open(bench.app.paths.media_index().join(FILE)).unwrap();
    index.execute("UPDATE meta SET value = '1' WHERE key = 'schema'", []).unwrap();
    assert!(!is_ready(&bench.app));
}
