use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use serde_json::json;

use super::*;
use crate::bios::testing::{Console, pieces, prod_keys, zipped};

const PUP: (&str, &[u8]) = ("PS3UPDAT.PUP", b"SCEUF.........");

impl Console {
    fn poll_at(&mut self, now: Instant) {
        self.watcher.poll(&self.server.app, &self.grid, now).unwrap();
    }

    fn poll(&mut self) {
        self.poll_at(Instant::now());
    }

    /// A restart of the server: only the file remembers.
    fn restart(&mut self) {
        self.watcher.previous = None;
        self.watcher.looked_at = None;
        self.watcher.retries = 0;
        self.watcher.is_first = true;
        self.watcher.news.clear();
    }
}

// spec 07 R67
#[test]
fn a_copy_still_going_on_is_waited_for_and_nothing_new_is_not_looked_at() {
    let mut pc = Console::new();
    prepare_folder(pc.app()).unwrap();
    pc.poll();
    pc.poll();
    pc.watcher.news.clear();
    let keys = prod_keys("a");
    pc.put(&[("k", &keys[..80])]);
    pc.poll();
    pc.put(&[("k", &keys)]);
    pc.poll();
    assert!(pc.watcher.news.is_empty());
    pc.poll();
    let filed = vec![("Switch console keys".to_owned(), "The switch".to_owned())];
    assert_eq!(pc.watcher.news, [News { filed, attention: 0 }]);
    pc.poll();
    assert_eq!(pc.watcher.news.len(), 1);

    pc.restart();
    pc.poll();
    pc.poll();
    assert!(pc.watcher.news.is_empty(), "nothing changed meanwhile");
}

// spec 07 R67
#[test]
fn a_file_another_program_still_writes_is_waited_for() {
    // Explorer gives a copy its full size at once: size and time look settled.
    static IS_HELD: AtomicBool = AtomicBool::new(true);
    let mut pc = Console::new();
    pc.watcher.is_held = |_, file| file.ends_with("k") && IS_HELD.load(Ordering::SeqCst);
    pc.put(&[("k", &prod_keys("a"))]);
    for _ in 0..3 {
        pc.poll();
    }
    assert!(pc.watcher.news.is_empty());
    IS_HELD.store(false, Ordering::SeqCst);
    pc.poll();
    assert_eq!(pc.watcher.news[0].filed.len(), 1);
}

// spec 07 R70
#[test]
fn nothing_happens_while_a_game_is_on_and_one_that_starts_puts_the_install_off() {
    let mut pc = Console::new();
    pc.put(&[("fw.zip", &zipped(&pieces(40, "a")))]);
    pc.watcher.is_game_on = Box::new(|_| true);
    pc.poll();
    pc.poll();
    assert!(!memory_file(pc.app()).exists() && pc.watcher.news.is_empty());

    // Two answers of "no game" per poll that looks; the third is asked just before the firmware goes in.
    let asked = Arc::new(AtomicUsize::new(0));
    let counter = asked.clone();
    pc.watcher.is_game_on = Box::new(move |_| counter.fetch_add(1, Ordering::SeqCst) == 2);
    pc.poll();
    pc.poll();
    assert_eq!(asked.load(Ordering::SeqCst), 3);
    assert!(pc.installs.lock().unwrap().is_empty() && pc.watcher.news.is_empty());
    assert_eq!(pc.app().bios.folder.installing(), "");
    assert!(!pc.dropped(".work").exists());
    pc.poll();
    assert_eq!(pc.installs.lock().unwrap().len(), 1);
    assert_eq!(pc.watcher.news[0].filed.len(), 1);
}

// spec 07 R69
#[test]
fn an_install_cut_short_is_done_again_once() {
    let mut pc = Console::new();
    fs::write(memory_file(pc.app()), json!({"installing": "rpcs3"}).to_string()).unwrap();
    pc.put(&[PUP]);
    pc.look();
    pc.look();
    let replaces: Vec<bool> = pc.installs.lock().unwrap().iter().map(|(.., replaces)| *replaces).collect();
    assert_eq!(replaces, [true, false]);
}

// spec 07 R69
#[test]
fn a_firmware_that_goes_in_is_written_down_and_its_games_wait() {
    let mut pc = Console::new();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let of_install = seen.clone();
    pc.watcher.install = Box::new(move |app, _, _, _| {
        let memory = Memory::read(&memory_file(app));
        of_install.lock().unwrap().push((memory.installing.clone(), app.bios.folder.installing()));
        // The same server is not a cut install, another one is.
        assert_eq!(memory.interrupted(&app.bios.folder.run), "");
        assert_eq!(memory.interrupted("another run"), "rpcs3");
        Ok((Outcome::Kept, String::new()))
    });
    pc.drop(&[PUP]);
    assert_eq!(*seen.lock().unwrap(), [("rpcs3".to_owned(), "rpcs3".to_owned())]);
    // Kept, then a power cut: the player's firmware is not replaced at the next start.
    assert_eq!(pc.memory().interrupted("another run"), "");
}

// spec 07 R71
#[test]
fn a_file_that_keeps_failing_is_tried_less_and_less_often() {
    let mut pc = Console::new();
    pc.answer_installs(Outcome::Failed);
    pc.put(&[PUP]);
    let mut now = Instant::now();
    for _ in 0..1000 {
        pc.poll_at(now);
        now += Duration::from_secs(60);
    }
    let tries = pc.installs.lock().unwrap().len();
    assert!((5..12).contains(&tries), "{tries}");
    let attention: usize = pc.watcher.news.iter().map(|news| news.attention).sum();
    assert_eq!(attention, 1, "said once");
}

#[test]
fn an_emulator_that_came_back_gets_its_files_again_at_the_next_start() {
    let mut pc = Console::new();
    pc.put(&[("k", &prod_keys("a"))]);
    pc.poll();
    pc.poll();
    fs::remove_dir_all(pc.app().paths.emulators()).unwrap();
    pc.poll();
    assert!(!pc.placed("switch/system/prod.keys").exists());
    pc.restart();
    pc.poll();
    pc.poll();
    assert!(pc.placed("switch/system/prod.keys").is_file());
}

#[test]
fn a_broken_memory_costs_one_more_look() {
    let mut pc = Console::new();
    pc.put(&[("k", &prod_keys("a"))]);
    assert_eq!(pc.outcome(), Outcome::Filed);
    fs::write(memory_file(pc.app()), "{").unwrap();
    assert_eq!(pc.outcome(), Outcome::Same);
    // One field that is broken does not lose the others.
    let text = json!({"signature": 3, "rows": [{"outcome": "new"}], "filed": {"/a": "b"}}).to_string();
    fs::write(memory_file(pc.app()), text).unwrap();
    assert_eq!(pc.memory().filed["/a"], "b");
}

/// Written by the code of the present edition for Linux, at a look at two made-up files.
#[test]
fn the_memory_of_the_present_edition_is_read() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("bios-folder.json");
    fs::write(&path, include_str!("present.json")).unwrap();
    let memory = Memory::read(&path);
    let outcomes: Vec<_> = memory.rows.iter().map(|row| (row.file.as_str(), row.outcome)).collect();
    assert_eq!(outcomes, [("keys.txt", Outcome::Filed), ("what.bin", Outcome::Unknown)]);
    assert_eq!(memory.filed.len(), 1);
    let live = ["pcsx2", "switch"].map(str::to_owned).into();
    let dropped = [("keys.txt".to_owned(), 128, 1_700_000_000_123_456_789), ("what.bin".to_owned(), 9, 5)];
    assert_eq!(memory.signature, signature("v1.2.3", &live, &dropped), "no look for nothing");
}

#[test]
fn the_readme_is_put_back_and_never_changed() {
    let pc = Console::on(Os::Linux);
    let readme = pc.dropped(intake::README);
    prepare_folder(pc.app()).unwrap();
    assert_eq!(fs::read_to_string(&readme).unwrap(), README_TEXT);
    fs::write(&readme, "mine").unwrap();
    prepare_folder(pc.app()).unwrap();
    assert_eq!(fs::read_to_string(&readme).unwrap(), "mine");
}

#[tokio::test]
async fn the_page_reads_the_rows_and_makes_a_choice_once() {
    let mut pc = Console::new();
    let target = pc.placed("switch/system/prod.keys");
    fs::create_dir_all(target.parent().unwrap()).unwrap();
    fs::write(&target, "mine").unwrap();
    pc.drop(&[("k", &prod_keys("a"))]);
    let page = pc.server.get("/api/bios/folder").await.json();
    assert_eq!(page["path"], json!(pc.app().paths.bios()));
    assert_eq!((&page["installing"], &page["rows"][0]["outcome"]), (&json!(""), &json!("kept")));

    let answer = pc.server.post("/api/bios/folder/use", json!({"file": "k"})).await;
    assert_eq!(answer.json(), json!({"ok": true}));
    assert_eq!(pc.outcome(), Outcome::Replaced);
    let answer = pc.server.post("/api/bios/folder/use", json!({"file": "k"})).await;
    assert_eq!(answer.status, 404);
}

// spec 07 R71
#[tokio::test]
async fn the_news_waits_for_a_screen() {
    let pc = Console::new();
    let mut watcher = Watcher::default();
    watcher.news.push(News { filed: vec![("A".into(), "B".into())], attention: 1 });
    watcher.tell(pc.app());
    assert_eq!(watcher.news.len(), 1);
    let mut screen = pc.app().events.subscribe();
    watcher.tell(pc.app());
    let frame: Value = serde_json::from_str(&screen.try_recv().unwrap()).unwrap();
    let data = json!({"filed": [{"label": "A", "system": "B"}], "attention": 1});
    assert_eq!(frame, json!({"event": "bios:filed", "data": data}));
    assert!(watcher.news.is_empty());
}
