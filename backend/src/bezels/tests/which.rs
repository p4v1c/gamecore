use platform::{Os, Rect};
use serde_json::{Value, json};

use super::{USUAL, png, write};
use crate::{
    bezels::{
        cascade::{Level, Shelf},
        drawn,
        placed::{Declared, Placed, choice, place},
    },
    foundation::SystemId,
    packs::TileConsole,
    server::testing::TestServer,
};

fn system(id: &str) -> SystemId {
    SystemId::parse(id).unwrap()
}

/// Three consoles, two of them with an extension in common.
fn handhelds() -> Vec<TileConsole> {
    let console = |id: &str, label: &str, extensions: &[&str]| TileConsole {
        id: id.to_owned(),
        label: label.to_owned(),
        ratio: None,
        extensions: extensions.iter().map(|&one| one.to_owned()).collect(),
    };
    vec![
        console("gb", "Game Boy", &["*.gb", "*.zip"]),
        console("gbc", "", &["*.GBC", "*.zip"]),
        console("../gba", "Outside", &["*.gba"]),
    ]
}

struct Trial {
    server: TestServer,
    consoles: Vec<TileConsole>,
}

impl Trial {
    fn new() -> Self {
        Self { server: TestServer::on(Os::Linux), consoles: handhelds() }
    }

    fn bezels(self, names: &[&str]) -> Self {
        for name in names {
            write(&self.server.app.paths.overlays(), name, png(USUAL));
        }
        self
    }

    fn config(self, name: &str, text: &str) -> Self {
        write(&self.server.app.paths.config(), name, text);
        self
    }

    fn shelf(&self) -> Shelf {
        Shelf::new(&self.server.app, &system("mgba"), self.consoles.clone())
    }

    fn found(&self, rom: &str, choice: Option<&str>) -> (Level, String) {
        let (level, png) = self.shelf().find(Some(rom), choice);
        (level, png.map(|png| self.shelf().address(&png)).unwrap_or_default())
    }

    fn placed(&self, rom: &str) -> Placed {
        let (app, system) = (&self.server.app, system("mgba"));
        place(app, &self.shelf(), &system, Some(rom), &Declared::read(app, &system))
    }
}

fn at(level: Level, file: &str) -> (Level, String) {
    (level, if file.is_empty() { String::new() } else { format!("/assets/overlays/{file}") })
}

// spec 05 R67
#[test]
fn the_nearest_bezel_wins() {
    let nothing = Trial::new();
    assert_eq!(nothing.found("Blue Quest (USA).gb", None), at(Level::None, ""));
    let trial = nothing.bezels(&["mgba.png"]);
    assert_eq!(trial.found("Blue Quest (USA).gb", None), at(Level::System, "mgba.png"));
    let trial = trial.bezels(&["mgba.gb.png"]);
    assert_eq!(trial.found("Blue Quest (USA).GB", None), at(Level::Console, "mgba.gb.png"));
    let trial =
        trial.bezels(&["mgba/Blue Quest (Europe) [!].png", "mgba/Another.png", "mgba/Blue Quest.txt"]);
    let own = at(Level::Game, "mgba/Blue%20Quest%20%28Europe%29%20%5B%21%5D.png");
    assert_eq!(trial.found("Blue Quest (USA).gb", None), own);
    // Two for one game: always the same.
    let trial = trial.bezels(&["mgba/Blue Quest (Aa).png"]);
    assert_eq!(trial.found("Blue Quest (USA).gb", None), at(Level::Game, "mgba/Blue%20Quest%20%28Aa%29.png"));
}

// spec 05 R67
#[test]
fn a_choice_beats_the_cascade_and_falls_through_when_its_file_is_gone() {
    let trial = Trial::new().bezels(&["mgba.png", "mgba.gb.png", "mgba/Blue Quest.png"]);
    let found = |choice| trial.found("Blue Quest.gb", Some(choice));
    assert_eq!(found("off"), at(Level::Off, ""));
    assert_eq!(found("mgba.png"), at(Level::Chosen, "mgba.png"));
    assert_eq!(found("mgba.gb.png"), at(Level::Chosen, "mgba.gb.png"));
    assert_eq!(found("mgba.gbc.png"), at(Level::Game, "mgba/Blue%20Quest.png"), "it is not there");
}

// spec 05 R67
#[test]
fn off_draws_not_even_the_declared_bars() {
    let hole = r#"{"mgba": {"hole": {"x": 240, "y": 0, "w": 1440, "h": 1080}}}"#;
    let trial = Trial::new().config("overlays.json", hole);
    let bars = serde_json::to_value(trial.placed("a.gb")).unwrap();
    let rect = json!({"x": 240, "y": 0, "w": 1440, "h": 1080});
    let expected = json!({"system_id": "mgba", "source": "declared", "asset": null, "console": "gb", "hole": rect,
        "frame": {"w": 1920, "h": 1080}, "announced": rect, "measure": true});
    assert_eq!(bars, expected);

    let trial = trial.config("bezel-choices.json", r#"{"mgba": {"blue": "off"}}"#);
    let off = trial.placed("Blue.gb");
    assert_eq!((off.source, off.hole, off.measure), (Level::Off, None, false));
}

#[test]
fn a_console_is_told_by_an_extension_of_its_own() {
    let trial = Trial::new();
    let shelf = trial.shelf();
    let console = |rom| shelf.console_of(rom).map(|console| console.id.as_str());
    assert_eq!(console(Some("a.gb")), Some("gb"));
    assert_eq!(console(Some("a.gbc")), Some("gbc"));
    assert_eq!(console(Some("a.zip")), None, "two consoles claim it");
    assert_eq!(console(Some("a.gba")), None, "its id is no file name");
    assert_eq!([console(Some("a")), console(None)], [None, None]);
    assert!(shelf.console_png("../gba").is_err() && shelf.console_png("other").is_err());
}

#[test]
fn a_game_is_offered_what_fits_it_and_exists() {
    let trial = Trial::new().bezels(&["mgba.png", "mgba.gb.png", "mgba.gbc.png", "mgba/Blue Quest.png"]);
    let offered = serde_json::to_value(trial.shelf().offered(Some("Blue Quest.gbc"))).unwrap();
    let expected = json!([
        {"id": "Blue Quest.png", "label": "Blue Quest", "level": "game",
         "asset": "/assets/overlays/mgba/Blue%20Quest.png"},
        {"id": "mgba.gbc.png", "label": "gbc", "level": "console", "asset": "/assets/overlays/mgba.gbc.png",
         "console": "gbc"},
        {"id": "mgba.png", "label": "mgba", "level": "system", "asset": "/assets/overlays/mgba.png"},
    ]);
    assert_eq!(offered, expected);
    assert_eq!(Trial::new().shelf().offered(Some("Blue Quest.gbc")), []);
}

// spec 05 R68
#[test]
fn a_picture_whose_hole_cannot_be_read_is_drawn_with_the_declared_one() {
    let hole = r#"{"mgba": {"hole": {"x": 240, "y": 0, "w": 1440, "h": 1080}, "window_rect": "x"}}"#;
    let trial = Trial::new().config("overlays.json", hole);
    write(&trial.server.app.paths.overlays(), "mgba.png", "not a picture");
    let placed = trial.placed("a.gb");
    assert_eq!((placed.source, placed.hole), (Level::System, Some(Rect { x: 240, y: 0, w: 1440, h: 1080 })));
    assert!(!placed.measure);
    let trial = trial.config("overlays.json", "{}");
    let placed = trial.placed("a.gb");
    assert_eq!((placed.source, placed.hole), (Level::System, None));
}

// spec 05 R70
#[test]
fn with_artwork_on_screen_nothing_is_measured() {
    let trial = Trial::new().bezels(&["mgba.png"]);
    let placed = trial.placed("a.gb");
    assert!(placed.hole.is_some() && !placed.measure);
}

// spec 05 R69
#[test]
fn a_correction_stays_with_its_console_and_its_shape() {
    let trial = Trial::new();
    let (app, shelf) = (&trial.server.app, trial.shelf());
    let announced = Rect { x: 240, y: 0, w: 1440, h: 1080 };
    let seen = Rect { x: 280, y: 0, w: 1360, h: 1080 };
    let learn = |seen| drawn::learn(app, &shelf, "mgba", Some("gb"), &announced, seen).unwrap();
    assert!(!learn(Rect { x: 245, ..announced }), "rounded, not wrong");
    assert!(learn(seen));
    let known = |shelf, console, announced: Rect| drawn::correction(app, shelf, "mgba", console, &announced);
    assert_eq!(known(&shelf, Some("gb"), announced), Some(seen));
    assert_eq!(known(&shelf, Some("gb"), Rect { x: 0, y: 0, w: 4, h: 3 }), Some(seen));
    assert_eq!(known(&shelf, Some("gbc"), announced), None);
    assert_eq!(known(&shelf, None, announced), None);
    assert_eq!(known(&shelf, Some("gb"), Rect { w: 1080, ..announced }), None);
    let alone = Shelf::new(app, &system("mgba"), Vec::new());
    assert_eq!(known(&alone, None, announced), None);
}

/// Written by the Python edition itself.
const CHOICES: &str = r#"{
  "mgba": {
    "pokemonlete2": "mgba.gb.png"
  },
  "nes": {
    "lanternisle": "off",
    "meadowquest": "Meadow Quest (USA).png"
  }
}"#;
const CORRECTIONS: &str = r#"{
  "mgba/-@3:2": {
    "h": 1080,
    "w": 1600,
    "x": 160,
    "y": 0
  },
  "mgba/gb@10:9": {
    "h": 1080,
    "w": 1080,
    "x": 420,
    "y": 0
  },
  "nes@4:3": {
    "h": 1080,
    "w": 1360,
    "x": 280,
    "y": 0
  }
}"#;

#[test]
fn what_the_python_edition_remembered_is_found_and_kept() {
    let trial = Trial::new()
        .config("bezel-choices.json", CHOICES)
        .config("bezel-corrections.json", CORRECTIONS)
        .bezels(&["mgba.gb.png"]);
    let app = &trial.server.app;
    let chosen = |id: &str, rom| choice(app, &system(id), Some(rom));
    assert_eq!(chosen("nes", "The Lantern Isle (Europe) (Rev 1).nes").as_deref(), Some("off"));
    assert_eq!(chosen("nes", "Meadow Quest (USA).nes").as_deref(), Some("Meadow Quest (USA).png"));
    assert_eq!(chosen("nes", "Another.nes"), None);
    assert_eq!(trial.placed("Pokémon, L'Été 02.gba").source, Level::Chosen);

    let (nes, handhelds) = (Shelf::new(app, &system("nes"), Vec::new()), trial.shelf());
    let old = Rect { x: 240, y: 0, w: 1440, h: 1080 };
    let known = drawn::correction(app, &nes, "nes", None, &old);
    assert_eq!(known, Some(Rect { x: 280, y: 0, w: 1360, h: 1080 }));
    let of = |console, w| drawn::correction(app, &handhelds, "mgba", console, &Rect { w, ..old });
    assert_eq!(of(Some("gb"), 1200).map(|seen| seen.w), Some(1080));
    assert_eq!(of(None, 1620).map(|seen| seen.w), Some(1600));

    drawn::learn(app, &nes, "nes", None, &Rect { w: 1620, ..old }, old).unwrap();
    let file = std::fs::read(app.paths.config_file("bezel-corrections.json")).unwrap();
    let mut expected: Value = serde_json::from_str(CORRECTIONS).unwrap();
    expected["nes@3:2"] = json!(old);
    assert_eq!(serde_json::from_slice::<Value>(&file).unwrap(), expected);
}

#[test]
fn one_odd_value_does_not_hide_what_else_is_remembered() {
    let choices = r#"{"nes": {"bluequest": "off", "x": null}, "gba": 3}"#;
    let corrections = r#"{"nes@4:3": {"x": 280, "y": 0, "w": 1360, "h": 1080}, "gba@3:2": {"x": 1}}"#;
    let trial =
        Trial::new().config("bezel-choices.json", choices).config("bezel-corrections.json", corrections);
    let app = &trial.server.app;
    assert_eq!(choice(app, &system("nes"), Some("Blue Quest.nes")).as_deref(), Some("off"));
    assert_eq!(choice(app, &system("gba"), Some("Blue Quest.gba")), None);
    let shelf = Shelf::new(app, &system("nes"), Vec::new());
    let old = Rect { x: 240, y: 0, w: 1440, h: 1080 };
    let known = |id, w| drawn::correction(app, &shelf, id, None, &Rect { w, ..old });
    assert_eq!(known("nes", 1440), Some(Rect { x: 280, y: 0, w: 1360, h: 1080 }));
    assert_eq!(known("gba", 1620), None);
}

#[test]
fn the_geometry_of_a_player_is_read_as_far_as_it_makes_sense() {
    let text = r#"{
        "mgba": {"wm_class": {"linux": ["mgba", 3, "mGBA*"]}, "window_rect": {"x": 0, "y": 0, "w": 1280, "h": 720},
            "hole": {"x": 0, "y": 0, "w": 4, "h": 3, "frame_w": 8, "frame_h": 0}, "watch_timeout_s": 60},
        "nes": {"wm_class": "x", "window_rect": {"x": 9, "y": 0, "w": 100, "h": 100}, "hole": {"x": -1},
            "watch_timeout_s": -4},
        "zero": {"window_rect": {"x": 0, "y": 0, "w": 0, "h": 0}, "hole": {"x": 1, "y": 1, "w": 0, "h": 1}},
        "odd": 3
    }"#;
    let trial = Trial::new().config("overlays.json", text);
    let app = &trial.server.app;
    let read = |id: &str| Declared::read(app, &system(id));
    let whole = read("mgba");
    assert_eq!(whole.classes, ["mgba", "mGBA*"]);
    assert_eq!((whole.window.w, whole.place(), whole.timeout.as_secs()), (1280, None, 60));
    let elsewhere = read("nes");
    assert_eq!(elsewhere.place(), Some(Rect { x: 9, y: 0, w: 100, h: 100 }));
    assert_eq!((elsewhere.classes.len(), elsewhere.timeout.as_secs()), (0, 30));
    for id in ["zero", "odd", "absent"] {
        let usual = read(id);
        assert_eq!((usual.window.w, usual.window.h, usual.place()), (1920, 1080, None), "{id}");
    }
}
