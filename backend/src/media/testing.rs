//! A console with a pretended internet, for the tests of this feature.

use std::{fs, io::Write, path::PathBuf, sync::Arc, sync::atomic::Ordering};

use platform::{Os, files::write_atomically, roots::Roots};
use serde_json::{Value, json};
use tempfile::TempDir;
use zip::write::SimpleFileOptions;

use super::{game::Game, manifest::Manifest, sources::launchbox};
use crate::{
    App,
    foundation::config::Config,
    packs::{Pack, Tile},
};

/// Every source that takes a key has one.
pub const KEYS: [(&str, &str); 5] = [
    ("SCREENSCRAPER_DEV_ID", "devname"),
    ("SCREENSCRAPER_DEV_PASSWORD", "dev secret"),
    ("SCREENSCRAPER_USER", "member"),
    ("SCREENSCRAPER_PASSWORD", "member&secret"),
    ("THEGAMESDB_API_KEY", "tgdbkey"),
];

pub struct Bench {
    pub app: App,
    pub folder: TempDir,
}

impl Bench {
    /// `#` and `%` cut an address, and a folder may have them.
    pub fn new(variables: &[(&str, &str)]) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let place = |name: &str| folder.path().join(name);
        let roots = Roots {
            root: place("program"),
            data: place("da#ta%20"),
            state: place("state"),
            home: place("home"),
        };
        for path in [&roots.root, &roots.data, &roots.state, &roots.home] {
            fs::create_dir(path).unwrap();
        }
        let machine = platform::fake(&roots.data, Os::Linux);
        let value =
            |name: &str| variables.iter().find(|(known, _)| *known == name).map(|(_, v)| v.to_string());
        let app = App::new(roots, Config::from(value, "v1.2.3"), machine);
        app.paths.create_folders().unwrap();
        app.media.screenscraper.is_hurried.store(true, Ordering::Relaxed);
        Self { app, folder }
    }

    pub fn tell(&self, pages: impl Fn(&str) -> (u16, Vec<u8>) + Send + Sync + 'static) {
        self.app.media.web.tell(pages);
    }

    pub fn asked(&self) -> Vec<String> {
        self.app.media.web.asked()
    }

    /// A game whose pack has this `scraper` block. Its file is written when `rom` has content.
    pub fn game(&self, system: &str, name: &str, scraper: Value, rom: Option<&[u8]>) -> Game {
        let roms = self.app.paths.roots().data.join("emu/roms").join(system);
        fs::create_dir_all(&roms).unwrap();
        if let Some(content) = rom {
            write_atomically(&roms.join(name), content).unwrap();
        }
        let pack = json!({"id": system, "kind": "emulator", "label": system, "platform": "p",
            "color": "#000000", "scraper": scraper});
        let mut game = Game::of(&self.app, &tile(system), name);
        game.pack = Some(Arc::new(Pack::read(pack, Os::Linux).unwrap().unwrap()));
        game
    }

    /// The grid as an install writes it: no row says `kind`.
    pub fn grid(&self, systems: &[&str]) {
        let row = |id: &&str| {
            json!({"id": id, "type": "emulator", "label": id, "platform": "X", "color": "#000000",
                "iconPath": "", "path": "/bin/x", "args": "", "romsPath": format!("emu/roms/{id}/"),
                "extensions": ["*.nes"], "libretroSystems": []})
        };
        let rows: Vec<Value> = systems.iter().map(row).collect();
        write_atomically(&self.app.paths.config_file("systems.json"), json!(rows).to_string().as_bytes())
            .unwrap();
    }

    pub fn manifest(&self, game: &Game, content: Value) -> PathBuf {
        let folder = game.folder(&self.app.paths);
        fs::create_dir_all(&folder).unwrap();
        write_atomically(&folder.join("game.json"), content.to_string().as_bytes()).unwrap();
        folder
    }

    pub fn read_manifest(&self, game: &Game) -> Manifest {
        Manifest::read(&game.folder(&self.app.paths)).unwrap()
    }

    /// Builds the index of LaunchBox from these records.
    pub fn index(&self, metadata: &str, mame: Option<&str>) {
        let dump = dump(metadata, mame);
        self.tell(
            move |url| if url.ends_with("/Metadata.zip") { (200, dump.clone()) } else { (404, vec![]) },
        );
        launchbox::build(&self.app, || true).unwrap();
        self.asked();
    }
}

pub fn tile(system: &str) -> Tile {
    serde_json::from_value(json!({"id": system, "kind": "emulator", "label": system.to_uppercase(),
        "romsPath": format!("emu/roms/{system}")}))
    .unwrap()
}

pub fn dump(metadata: &str, mame: Option<&str>) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, content) in [("Metadata.xml", Some(metadata)), ("Mame.xml", mame)] {
        if let Some(content) = content {
            zip.start_file(name, SimpleFileOptions::default()).unwrap();
            write!(zip, "<?xml version=\"1.0\"?>\n<LaunchBox>{content}</LaunchBox>").unwrap();
        }
    }
    zip.finish().unwrap().into_inner()
}

/// One game of the dump.
pub fn record(id: u32, name: &str, platform: &str) -> String {
    format!(
        "<Game><DatabaseID>{id}</DatabaseID><Name>{name}</Name><Platform>{platform}</Platform>\
         <Overview>About {name}</Overview></Game>\n"
    )
}

pub fn image(id: u32, type_: &str, region: &str, file: &str) -> String {
    format!(
        "<GameImage><DatabaseID>{id}</DatabaseID><Type>{type_}</Type><Region>{region}</Region>\
         <FileName>{file}</FileName></GameImage>\n"
    )
}

/// A picture with something on it.
pub fn picture(seed: u32) -> Vec<u8> {
    let dots = image::RgbImage::from_fn(64, 64, |x, y| {
        let noise = (x * 7919 + y * 104_729 + seed * 31).wrapping_mul(2_654_435_761);
        image::Rgb([(noise >> 8) as u8, (noise >> 16) as u8, (noise >> 24) as u8])
    });
    encoded(dots)
}

/// What ScreenScraper sends for "none": flat green.
pub fn plate() -> Vec<u8> {
    encoded(image::RgbImage::from_pixel(600, 600, image::Rgb([0, 255, 0])))
}

fn encoded(dots: image::RgbImage) -> Vec<u8> {
    let mut png = std::io::Cursor::new(Vec::new());
    dots.write_to(&mut png, image::ImageFormat::Png).unwrap();
    png.into_inner()
}

/// The dots of a file, whatever it is in.
pub fn dots(bytes: &[u8]) -> image::RgbImage {
    image::load_from_memory(bytes).unwrap().to_rgb8()
}

/// An answer of ScreenScraper about one game.
pub fn screenscraper_game(name: &str, medias: Value, rom: Value) -> (u16, Vec<u8>) {
    let answer = json!({"response": {
        "ssuser": {"maxrequestsperday": "20000", "requeststoday": 5},
        "jeu": {"id": "77", "noms": [{"region": "wor", "text": name}], "medias": medias, "rom": rom},
    }});
    (200, answer.to_string().into_bytes())
}

/// The list of consoles, short.
pub fn consoles() -> (u16, Vec<u8>) {
    let answer = json!({"response": {"systemes": [
        {"id": 13, "noms": {"nom_eu": "GameCube", "nom_launchbox": "Nintendo GameCube"}, "extensions": "gcm,iso"},
        {"id": 16, "noms": {"nom_eu": "Wii", "nom_launchbox": "Nintendo Wii"}, "extensions": "wbfs,iso"},
        {"id": 225, "noms": {"nom_eu": "Switch", "nom_launchbox": "Nintendo Switch"}, "extensions": "nsp,xci"},
        {"id": "3", "noms": {"nom_eu": "NES", "noms_commun": "Famicom"}, "extensions": "nes"},
        {"id": null, "noms": null},
    ]}});
    (200, answer.to_string().into_bytes())
}
