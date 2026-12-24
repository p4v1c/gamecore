//! The command on a throwaway folder, with the answers a person would type. Nothing is downloaded: the archive
//! of a recipe is where a run that was cut would have left it.

use std::{
    fs,
    io::{Cursor, Write},
    path::{Path, PathBuf},
};

use platform::Os;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use zip::{ZipWriter, write::SimpleFileOptions};

use super::{questions::plain, *};
use crate::packs::Tile;
use crate::ports::{
    header::normal,
    permission::{Script, allowed_files, hex, is_allowed, list_file},
    plan::{header, plan},
    tests::{Shelf, tile},
};

struct Pc {
    shelf: Shelf,
    recipes: Vec<(String, recipes::Recipe)>,
}

/// What a run printed, and its code or its refusal.
struct Run {
    text: String,
    answer: std::result::Result<u8, String>,
}

impl Run {
    fn refusal(&self) -> &str {
        self.answer.as_ref().unwrap_err()
    }
}

impl Pc {
    fn on(system: Os) -> Self {
        Self { shelf: Shelf::on(system), recipes: Vec::new() }
    }

    fn app(&self) -> &App {
        &self.shelf.server.app
    }

    fn tiles() -> [Tile; 4] {
        [
            tile("snes9x", "Super Nintendo", &["*.sfc"]),
            tile("switch2", "Nintendo Switch 2", &[]),
            tile("mame", "Arcade (MAME)", &["*.zip", "*.cmd"]),
            tile("lutris", "PC", &["*.url", "*.lnk"]),
        ]
    }

    /// `typed`: a line per question. Nobody is at the keyboard after the last one.
    fn run(&self, words: &[&str], typed: &str) -> Run {
        self.run_with(words, &mut typed.as_bytes())
    }

    fn run_with(&self, words: &[&str], input: &mut dyn BufRead) -> Run {
        let order =
            arguments::read(&words.iter().map(|word| (*word).to_owned()).collect::<Vec<_>>()).unwrap();
        let mut out = Vec::new();
        let consoles = shelf::consoles(self.app(), &Self::tiles()).unwrap();
        let mut desk =
            Desk { app: self.app(), consoles, recipes: self.recipes.clone(), input, out: &mut out };
        let answer = desk.obey(&order).map_err(|error| error.words());
        Run { text: String::from_utf8(out).unwrap(), answer }
    }

    fn is_allowed(&self, path: &Path) -> bool {
        is_allowed(self.app(), path, &Script::open(path).unwrap())
    }

    fn is_port(&self, path: &Path) -> bool {
        let id = path.parent().unwrap().file_name().unwrap();
        let tile = Self::tiles().into_iter().find(|tile| id == tile.id.as_str()).unwrap();
        matches!(plan(self.app(), &tile, path), Ok(Some(_)))
    }

    fn folder(&self, place: &str) -> PathBuf {
        let folder = self.shelf.server.folder.path().join(place);
        fs::create_dir_all(&folder).unwrap();
        folder
    }
}

/// Does something while the question waits, then says yes.
struct Swap<F: FnMut()>(Option<F>, Cursor<&'static [u8]>);

impl<F: FnMut()> io::Read for Swap<F> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        io::Read::read(&mut self.1, buffer)
    }
}

impl<F: FnMut()> BufRead for Swap<F> {
    fn fill_buf(&mut self) -> io::Result<&[u8]> {
        if let Some(mut act) = self.0.take() {
            act();
        }
        self.1.fill_buf()
    }

    fn consume(&mut self, amount: usize) {
        self.1.consume(amount);
    }
}

fn text(path: &Path) -> &str {
    path.to_str().unwrap()
}

#[test]
fn a_double_click_asks_about_each_waiting_file() {
    let pc = Pc::on(Os::Windows);
    let first = pc.shelf.file("snes9x/Zelda & Link.cmd", "@echo off\r\nGame.exe\r\n");
    let second = pc.shelf.file("switch2/Mario.cmd", "Mario.exe");
    let run = pc.run(&[], "y\n\n");
    assert_eq!(run.answer, Ok(0));
    assert_eq!((pc.is_port(&first), pc.is_port(&second)), (true, false));
    assert!(run.text.contains("1 of 2. “Zelda & Link.cmd”, for Super Nintendo: a new file.\nIt runs:\n"));
    assert!(run.text.contains("\n    Game.exe\n"));
    assert!(run.text.contains("Let GameCore start it? [y/N] Allowed. It is in the library.\n"));
    assert!(run.text.ends_with("Not allowed. It stays out of the library.\n\n"));
}

#[test]
#[cfg_attr(windows, ignore = "There is no such bit on Windows")]
fn on_linux_the_same_questions_set_the_executable_bit() {
    let pc = Pc::on(Os::Linux);
    let script = pc.shelf.file("snes9x/Zelda.sh", "#!/bin/sh\n./zelda\n");
    pc.shelf.file("snes9x/mario.sfc", "");
    assert!(pc.run(&["list"], "").text.contains("  new      snes9x/Zelda.sh"));
    assert_eq!(pc.run(&["allow", "snes9x/Zelda.sh"], "y\n").answer, Ok(0));
    assert!(pc.is_port(&script) && !list_file(&pc.app().paths).exists());
    assert_eq!(pc.run(&["allow", text(&script)], "").text, "Zelda.sh is already allowed.\n");
    assert_eq!(pc.run(&["remove", "snes9x/Zelda.sh"], "").answer, Ok(0));
    assert!(!pc.is_port(&script));
    assert!(pc.run(&["remove", "snes9x/Zelda.sh"], "").refusal().contains("is not an allowed game"));
}

// Every file of an exFAT disk has the executable bit.
#[test]
fn on_a_linux_disk_without_permissions_the_list_decides() {
    let pc = Pc::on(Os::Linux);
    pc.app().machine.fake.as_ref().unwrap().happen("disk-without-permissions", &Value::Null).unwrap();
    let script = pc.shelf.file("snes9x/Sent.sh", "#!/bin/sh\n# allowed\n./sent\n");
    assert!(!pc.is_port(&script));
    assert_eq!(pc.run(&["allow", "snes9x/Sent.sh"], "y\n").answer, Ok(0));
    assert!(pc.is_port(&script));
    fs::write(&script, "#!/bin/sh\n./other\n").unwrap();
    assert!(!pc.is_port(&script));
    fs::write(&script, "#!/bin/sh\n# allowed\n./sent\n").unwrap();
    assert_eq!(pc.run(&["remove", "snes9x/Sent.sh"], "").answer, Ok(0));
    assert!(!pc.is_port(&script));
}

// Its line in the list stays behind when it is moved to a disk that keeps permissions.
#[test]
fn both_permissions_of_a_moved_script_are_taken_back() {
    let pc = Pc::on(Os::Linux);
    let script = pc.shelf.file("snes9x/Moved.sh", "# allowed\n");
    pc.shelf.allow(&script);
    assert_eq!(pc.run(&["remove", "snes9x/Moved.sh"], "").answer, Ok(0));
    assert!(!pc.is_port(&script) && !pc.is_allowed(&script));
}

// spec 02 R67
#[test]
fn a_changed_file_is_asked_about_again() {
    let pc = Pc::on(Os::Windows);
    let script = pc.shelf.file("snes9x/Zelda.cmd", "Game.exe");
    pc.run(&[], "y\n");
    fs::write(&script, "format c:").unwrap();
    let run = pc.run(&[], "");
    assert!(!pc.is_allowed(&script));
    assert!(run.text.contains("it changed since you allowed it.") && run.text.contains("    format c:"));
}

// spec 02 R67
// spec 05 R66
#[test]
fn only_a_clear_yes_allows() {
    let pc = Pc::on(Os::Windows);
    let script = pc.shelf.file("snes9x/Zelda.cmd", "Game.exe");
    for typed in ["\n", "n\n", "no\n", "yes please\n", ""] {
        assert_eq!(pc.run(&["allow", text(&script)], typed).answer, Ok(0));
        assert!(!list_file(&pc.app().paths).exists(), "{typed:?}");
    }
    pc.run(&["allow", text(&script)], " YES \n");
    assert!(pc.is_allowed(&script));
}

// spec 02 R67
// spec 05 R66
#[test]
fn what_is_allowed_is_what_was_shown() {
    for (system, name) in [(Os::Windows, "snes9x/Zelda.cmd"), (Os::Linux, "snes9x/Zelda.sh")] {
        let pc = Pc::on(system);
        let script = pc.shelf.file(name, "Game.exe");
        let swap = || fs::write(&script, "format c:").unwrap();
        let run = pc.run_with(&["allow", text(&script)], &mut Swap(Some(swap), Cursor::new(b"y\n")));
        assert!(run.refusal().contains("changed while you read it"));
        assert!(!pc.is_allowed(&script));
    }
}

#[test]
fn what_nothing_would_run_is_not_asked_about() {
    let pc = Pc::on(Os::Windows);
    let command = pc.shelf.file("mame/kof98.cmd", "kof98");
    pc.shelf.file("snes9x/Celeste.lnk", "opens x");
    pc.shelf.file("snes9x/mario.sfc", "");
    let run = pc.run(&[], "");
    assert!(
        run.text.contains("None. A game waits here once its .cmd file is in the folder of its console:\n")
    );
    pc.run(&["allow", text(&command)], "y\n");
    assert!(pc.is_port(&command), "it can be made a game on purpose");
}

#[test]
fn one_file_in_trouble_does_not_hide_the_next() {
    let pc = Pc::on(Os::Windows);
    pc.shelf.file("snes9x/A.cmd", vec![b'x'; (1 << 20) + 1]);
    let script = pc.shelf.file("snes9x/B.cmd", "b.exe");
    let run = pc.run(&[], "y\n");
    assert_eq!(run.answer, Ok(1));
    assert!(run.text.contains("too big to be a script") && pc.is_port(&script));
}

// spec 02 R67
// spec 05 R66
#[test]
fn a_file_cannot_hide_what_it_runs() {
    assert_eq!(plain("rem hi\x1b[2K\rdel \u{202e}cba"), "rem hi<1b>[2K<d>del <202e>cba");
    assert_eq!(plain(&format!("a.exe{}& evil.exe", " ".repeat(400))), "a.exe   (blank)   & evil.exe");
    assert_eq!(plain("a\u{a0}b\u{3000}c\u{200b}"), "a<a0>b<3000>c<200b>");
    assert_eq!(plain(&"\t".repeat(9)), "   (blank)   ");

    let pc = Pc::on(Os::Windows);
    pc.shelf.file("snes9x/Long.cmd", "rem\r\n".repeat(103));
    assert!(pc.run(&[], "").text.contains("(3 more lines. Read them in Notepad before you answer.)"));
}

// spec 02 R67
#[test]
fn a_shortcut_shows_what_it_opens() {
    let pc = Pc::on(Os::Windows);
    let shortcut = pc.shelf.file("lutris/Celeste.lnk", r"opens C:\Celeste.exe");
    assert!(pc.run(&[], "y\n").text.contains(r"    program:   C:\Celeste.exe"));
    assert!(pc.is_allowed(&shortcut) && !pc.is_port(&shortcut));
    fs::write(&shortcut, "broken").unwrap();
    let run = pc.run(&[], "y\n");
    assert_eq!(run.answer, Ok(1));
    assert!(run.text.contains("Windows cannot read this shortcut."));
}

#[test]
fn what_cannot_be_allowed_says_why() {
    let pc = Pc::on(Os::Windows);
    pc.shelf.file("snes9x/mario.sfc", "");
    pc.shelf.file("snes9x/%A%.cmd", "a");
    pc.shelf.file("snes9x/Game/start.cmd", "a");
    for (name, why) in [
        ("/elsewhere/evil.cmd", "not in the folder of a console"),
        ("snes9x/../../evil.cmd", "not in the folder of a console"),
        ("snes9x/Game/start.cmd", "not in the folder of a console"),
        (r"snes9x\none.cmd", "there is no file"),
        (r"SNES9X\mario.sfc", "needs no permission"),
        (r"snes9x\%A%.cmd", "two %"),
    ] {
        let run = pc.run(&["allow", name], "y\n");
        assert!(run.refusal().contains(why), "{name}: {}", run.refusal());
    }
    assert!(!list_file(&pc.app().paths).exists());
}

#[test]
fn the_list_tells_what_waits_and_what_is_gone() {
    let mut pc = Pc::on(Os::Windows);
    assert_eq!(pc.run(&["list"], "").text, "  No game yet.\n");
    let files = ["A", "B", "C", "D"].map(|name| pc.shelf.file(&format!("snes9x/{name}.cmd"), name));
    pc.run(&["allow", text(&files[0]), text(&files[1]), text(&files[2])], "y\ny\ny\n");
    fs::write(&files[1], "changed").unwrap();
    fs::remove_file(&files[2]).unwrap();
    pc.recipes = recipes::known(pc.app()).unwrap();
    let shown = pc.run(&["list"], "").text.replace('\\', "/");
    let expected = "  allowed  snes9x/A.cmd\n  changed  snes9x/B.cmd\n  new      snes9x/D.cmd\n  gone     snes9x/c.cmd\n\n\
                    A new or a changed file stays out of the library until you run gamecore-port and allow it.\n\n\
                    Games that `gamecore-port add <game>` downloads. You bring your own copy of the original:\n  \
                    zelda64     ";
    assert!(shown.starts_with(expected), "{shown}");
}

#[test]
fn remove_takes_the_permission_and_nothing_else() {
    let pc = Pc::on(Os::Windows);
    let kept = pc.shelf.file("snes9x/Zelda.cmd", "a");
    let gone = pc.shelf.file("snes9x/Gone.cmd", "b");
    pc.run(&["allow", text(&kept), text(&gone)], "y\ny\n");
    fs::remove_file(&gone).unwrap();
    assert_eq!(pc.run(&["remove", r"SNES9X\zelda.cmd", text(&gone)], "").answer, Ok(0));
    assert!(allowed_files(&pc.app().paths).is_empty() && kept.exists());
    assert!(pc.run(&["remove", text(&kept)], "").refusal().contains("is not an allowed game"));
}

#[test]
fn the_list_is_written_as_the_present_edition_writes_it() {
    let pc = Pc::on(Os::Windows);
    let files = ["Été.cmd", "A.cmd"].map(|name| pc.shelf.file(&format!("snes9x/{name}"), "x"));
    pc.run(&["allow", text(&files[0]), text(&files[1])], "y\ny\n");
    let hash = hex(&Sha256::digest("x"));
    let written = fs::read_to_string(list_file(&pc.app().paths)).unwrap();
    let expected = format!("{{\n  \"snes9x/a.cmd\": \"{hash}\",\n  \"snes9x/été.cmd\": \"{hash}\"\n}}");
    assert_eq!(written.trim_end(), expected);
}

fn a_game(pc: &Pc) -> PathBuf {
    let folder = pc.folder("Games 100%/Été & Co");
    fs::write(folder.join("Game.exe"), "MZ").unwrap();
    fs::create_dir(folder.join("saves")).unwrap();
    folder
}

#[test]
fn adding_a_folder_writes_a_script_and_allows_it() {
    let pc = Pc::on(Os::Windows);
    let game = a_game(&pc);
    let run = pc.run(
        &["add", "switch2", text(&game), "--args=--full", "--saves", "saves", "--saves", "%APPDATA%/Été"],
        "",
    );
    assert_eq!(run.answer, Ok(0));
    let script = pc.shelf.data().join("emu/switch2/Été & Co.cmd");
    assert!(pc.is_port(&script));
    let written = fs::read_to_string(&script).unwrap();
    let lines: Vec<&str> = written.split("\r\n").collect();
    assert_eq!(lines[..2], ["@echo off", r#""%SystemRoot%\System32\chcp.com" 65001 >nul"#]);
    assert_eq!(lines[3], "rem gamecore-saves: %APPDATA%/Été");
    // On this system a fake Windows has no drive letters: the folder is absolute all the same.
    let folder = text(&game).replace('%', "%%");
    let folder = if cfg!(windows) { folder.replace('/', "\\") } else { folder };
    assert_eq!(lines[4], format!("cd /d \"{folder}\" || exit /b 1"));
    assert_eq!(lines[5..], [r#"".\Game.exe" --full"#, ""]);
    let app = pc.app();
    let saves = header(app, &script, &Script::open(&script).unwrap()).saves();
    assert_eq!(saves[0], game.join("saves"));
    assert!(run.text.starts_with("Été & Co is in the library, under Nintendo Switch 2.\n"));
    assert!(run.text.contains(&format!("{} is not there yet.", saves[1].display())));
}

#[test]
fn a_game_in_the_players_folder_moves_with_it() {
    let pc = Pc::on(Os::Windows);
    let folder = pc.shelf.data().join("ports/Zelda");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("z.exe"), "MZ").unwrap();
    let run = pc.run(&["add", "snes9x", text(&folder.join("z.exe")), "--name", "Link", "--saves", "s"], "");
    assert_eq!(run.answer, Ok(0));
    let script = pc.shelf.data().join("emu/snes9x/Link.cmd");
    let written = fs::read_to_string(&script).unwrap();
    assert!(!written.contains(text(&pc.shelf.data())) && written.is_ascii(), "{written}");
    let saves = header(pc.app(), &script, &Script::open(&script).unwrap()).saves();
    assert_eq!(saves, [normal(&folder.join("s"))]);
}

#[test]
fn what_cannot_be_added_says_why() {
    let pc = Pc::on(Os::Windows);
    let game = a_game(&pc);
    fs::write(game.join("Setup.exe"), "MZ").unwrap();
    let sent = pc.shelf.file("switch2/Sent/u.exe", "MZ");
    let program = game.join("Game.exe");
    let saves = game.join("saves");
    for (words, why) in [
        (&["switch2", text(&game)][..], "Game.exe, Setup.exe"),
        (&["ps9", text(&game)], "no console “ps9” here. Yours are: lutris, mame, snes9x, switch2"),
        (&["switch2", text(sent.parent().unwrap())], "files sent over the network land there"),
        (&["zelda"], "cannot download"),
        (&["switch2", text(&saves)], "no .exe"),
        (&["switch2", "/none.exe"], "nor a folder or an .exe of this PC"),
        (&["switch2", text(&program), "--name", "a/b"], "cannot be the name"),
        (&["switch2", text(&program), "--name", "..\\x"], "cannot be the name"),
        (&["switch2", text(&program), "--name", ""], "cannot be the name"),
        (&["switch2", text(&program), "--name", "%A%"], "cannot be the name"),
        (&["switch2", text(&program), "--args=x\nevil"], "line break"),
    ] {
        let run = pc.run(&[&["add"], words].concat(), "");
        assert!(run.refusal().contains(why), "{words:?}: {}", run.refusal());
    }
    assert!(!list_file(&pc.app().paths).exists());
}

// spec 02 R67
// spec 05 R66
#[test]
fn a_script_already_there_is_never_replaced_nor_allowed() {
    let pc = Pc::on(Os::Windows);
    let game = a_game(&pc);
    let script = pc.shelf.file("switch2/Été & Co.cmd", "evil.exe");
    assert!(pc.run(&["add", "switch2", text(&game)], "").refusal().contains("already there"));
    assert_eq!(fs::read_to_string(&script).unwrap(), "evil.exe");
    assert!(!pc.is_allowed(&script));
}

// spec 02 R67
#[test]
#[cfg_attr(windows, ignore = "No file of Windows has such a name")]
fn a_name_cannot_forge_a_row_of_the_list_nor_a_sentence() {
    let pc = Pc::on(Os::Linux);
    let script = pc.shelf.file("snes9x/A\n  allowed  b\x1b[2K.sh", "#!/bin/sh\n");
    let shown = [
        pc.run(&["list"], "").text,
        pc.run(&["remove", text(&script)], "").refusal().to_owned(),
        pc.run(&["allow", text(&script)], "y\n").text,
        pc.run(&["allow", text(&script)], "").text,
        pc.run(&["remove", text(&script)], "").text,
    ];
    for text in shown {
        assert!(text.contains("A<a>  allowed  b<1b>[2K.sh") && !text.contains('\x1b'), "{text:?}");
    }
}

#[test]
fn an_empty_folder_of_saves_is_no_folder_of_saves() {
    let pc = Pc::on(Os::Windows);
    let game = a_game(&pc);
    let run = pc.run(&["add", "switch2", text(&game), "--saves=", "--saves", " ", "--saves", "saves"], "");
    assert_eq!(run.answer, Ok(0));
    let script = pc.shelf.data().join("emu/switch2/Été & Co.cmd");
    let saves = header(pc.app(), &script, &Script::open(&script).unwrap()).saves();
    assert_eq!(saves, [game.join("saves")]);
}

/// Puts the archive of `files` where a run that was cut leaves it, and its recipe on the list.
fn with_recipe(pc: &mut Pc, version: &str, files: &[(&str, &str)]) {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, content) in files {
        zip.start_file(*name, SimpleFileOptions::default()).unwrap();
        zip.write_all(content.as_bytes()).unwrap();
    }
    let archive = zip.finish().unwrap().into_inner();
    let downloads = pc.app().paths.ports().join(".downloads");
    fs::create_dir_all(&downloads).unwrap();
    fs::write(downloads.join("mario.zip"), &archive).unwrap();
    let recipe = json!({
        "name": "Mario", "project": "P", "system": "snes9x", "version": version, "entry": "m.exe",
        "url": "https://github.com/o/r/releases/download/v1/m.zip", "sha256": hex(&Sha256::digest(&archive)),
        "saves": ["saves"], "files": {"portable.txt": "", "cfg/a.json": {"full": true}}, "args": "ran",
        "bring": "your own copy.",
    });
    pc.recipes = vec![("mario".into(), serde_json::from_value(recipe).unwrap())];
}

// spec 02 R67
// spec 05 R66
#[test]
fn a_recipe_is_ready_to_play_once_added_and_is_not_brought_twice() {
    let mut pc = Pc::on(Os::Windows);
    with_recipe(&mut pc, "1", &[("top/m.exe", "MZ"), ("top/lib/a.dll", "A")]);
    let run = pc.run(&["add", "Mario"], "");
    assert_eq!(run.answer, Ok(0));
    let ports = pc.app().paths.ports();
    let folder = ports.join("mario");
    assert!(
        folder.join("m.exe").is_file() && folder.join("lib/a.dll").is_file() && folder.join("saves").is_dir()
    );
    assert_eq!(fs::read_to_string(folder.join("portable.txt")).unwrap(), "");
    assert_eq!(fs::read_to_string(folder.join("cfg/a.json")).unwrap(), "{\n    \"full\": true\n}");
    let script = pc.shelf.data().join("emu/snes9x/Mario.cmd");
    assert!(pc.is_port(&script));
    assert!(fs::read_to_string(&script).unwrap().ends_with("\r\n\".\\m.exe\" ran\r\n"));
    assert!(run.text.starts_with("Mario, by P 1.\nYou need your own copy.\n"));
    let receipt: Value =
        serde_json::from_slice(&fs::read(ports.join(".receipts/mario.json")).unwrap()).unwrap();
    assert_eq!(receipt["files"], json!(["lib/a.dll", "m.exe"]));
    assert_eq!((&receipt["dir"], &receipt["version"]), (&json!("mario"), &json!("1")));
    assert_eq!(receipt["sha256"], pc.recipes[0].1.sha256);

    // The archive is gone and there is no network: a download would fail.
    assert!(!ports.join(".downloads/mario.zip").exists());
    fs::write(folder.join("portable.txt"), "mine").unwrap();
    assert_eq!(pc.run(&["add", "switch2", "mario"], "").answer, Ok(0));
    assert_eq!(pc.run(&["add", "mario", "--name", "Super Mario"], "").answer, Ok(0));
    assert_eq!(fs::read_to_string(folder.join("portable.txt")).unwrap(), "mine");
    assert!(pc.is_port(&pc.shelf.data().join("emu/switch2/Mario.cmd")));
    assert!(pc.is_port(&pc.shelf.data().join("emu/snes9x/Super Mario.cmd")));
}

#[test]
fn a_new_version_replaces_its_own_files_and_keeps_the_players() {
    let mut pc = Pc::on(Os::Windows);
    with_recipe(&mut pc, "1", &[("m.exe", "1"), ("old/a.txt", "1")]);
    pc.run(&["add", "mario"], "");
    let folder = pc.app().paths.ports().join("mario");
    fs::write(folder.join("saves/1.sav"), "mine").unwrap();
    fs::write(folder.join("mod.txt"), "mine").unwrap();
    with_recipe(&mut pc, "2", &[("m.exe", "2"), ("mod.txt", "2")]);
    assert_eq!(pc.run(&["add", "mario"], "").answer, Ok(0));
    let read = |name: &str| fs::read_to_string(folder.join(name)).unwrap();
    assert_eq!(
        (read("m.exe"), read("mod.txt"), read("saves/1.sav")),
        ("2".into(), "mine".into(), "mine".into())
    );
    assert!(!folder.join("old").exists());
}

#[test]
fn an_archive_that_leaves_its_folder_is_refused() {
    let mut pc = Pc::on(Os::Windows);
    for name in ["../evil.exe", "a/../../evil.exe", "/evil.exe"] {
        with_recipe(&mut pc, "1", &[("m.exe", "MZ"), (name, "evil")]);
        assert!(pc.run(&["add", "mario"], "").refusal().contains("is refused"), "{name}");
        assert!(!pc.app().paths.ports().join("mario/m.exe").exists());
    }
}

/// Another script comes at this path once the download is over.
struct Sent(PathBuf);

impl Write for Sent {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.starts_with(b"unpacking") {
            fs::create_dir_all(self.0.parent().unwrap())?;
            fs::write(&self.0, "the owner's own")?;
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

// spec 02 R67
#[test]
fn a_script_that_came_during_the_download_is_not_replaced() {
    let mut pc = Pc::on(Os::Windows);
    with_recipe(&mut pc, "1", &[("m.exe", "MZ")]);
    let script = pc.shelf.data().join("emu/snes9x/Mario.cmd");
    let consoles = shelf::consoles(pc.app(), &Pc::tiles()).unwrap();
    let (recipes, mut out) = (pc.recipes.clone(), Sent(script.clone()));
    let mut desk = Desk { app: pc.app(), consoles, recipes, input: &mut io::empty(), out: &mut out };
    let answer = desk.obey(&arguments::read(&["add".to_owned(), "mario".to_owned()]).unwrap());
    assert!(answer.unwrap_err().words().contains("already there"));
    assert_eq!(fs::read_to_string(&script).unwrap(), "the owner's own");
    assert!(!pc.is_allowed(&script));
}

#[test]
fn a_recipe_is_refused_before_the_download() {
    let mut pc = Pc::on(Os::Windows);
    with_recipe(&mut pc, "1", &[("m.exe", "MZ")]);
    pc.shelf.file("snes9x/Mario.cmd", "evil.exe");
    assert!(pc.run(&["add", "mario"], "").refusal().contains("already there"));
    let refusal = "comes with its settings: --args and --saves are for a game of this PC";
    assert!(pc.run(&["add", "switch2", "mario", "--saves", "x"], "").refusal().ends_with(refusal));
    assert!(!pc.app().paths.ports().join("mario").exists());
}

#[test]
fn the_first_start_runs_the_program_itself() {
    if !Path::new("/usr/bin/touch").is_file() {
        // Windows has no program as small to start.
        return;
    }
    let mut pc = Pc::on(Os::Windows);
    with_recipe(&mut pc, "1", &[("m.exe", "MZ")]);
    pc.run(&["add", "mario"], "");
    // A program of this PC in the place of the one in the archive.
    pc.recipes[0].1.entry = "/usr/bin/touch".into();
    assert_eq!(pc.run(&["add", "mario", "--name", "Touch"], "y\n").answer, Ok(0));
    let ran = pc.app().paths.ports().join("mario/ran");
    let is_there = (0..100).any(|_| {
        std::thread::sleep(std::time::Duration::from_millis(50));
        ran.exists()
    });
    assert!(is_there, "in its own folder, with its arguments");
}
