use std::{cell::RefCell, fs, path::Path};

use platform::Os;
use serde_json::json;

use super::*;
use crate::{
    fake::{FakeStep, FakeSystem},
    release,
    update::testing::{LAYOUTS, Layout, installed_pc, snapshot, updated},
};

struct Pc {
    folder: tempfile::TempDir,
    fake: Arc<FakeSystem>,
    system: Arc<dyn SystemSetup>,
}

/// Nothing installed, and three steps of the system: a core one, an extra, the desktop's place.
fn pc(os: Os) -> Pc {
    let folder = tempfile::tempdir().unwrap();
    let fake = FakeSystem::new(folder.path(), os);
    with_steps(folder, fake)
}

fn with_steps(folder: tempfile::TempDir, fake: FakeSystem) -> Pc {
    let step = |name| FakeStep::new(name, folder.path());
    let steps = vec![
        step("services"),
        FakeStep { is_core: false, ..step("extra") },
        FakeStep { is_console_only: true, ..step("sign-in") },
        FakeStep { is_console_only: true, replaces_the_desktop: true, ..step("desktop") },
    ];
    fs::write(folder.path().join("services"), "before").unwrap();
    fake.behave(|pc| pc.steps = steps);
    let fake = Arc::new(fake);
    Pc { folder, system: fake.clone(), fake }
}

/// Without what comes from the internet.
fn request(pc: &Pc) -> Request {
    let release = pc.folder.path().join("release");
    release::tests::write(&release, pc.fake.facts().os, "v2.0.0");
    let given = [
        ("MODE", "minimal"),
        ("ADDONS", "none"),
        ("MEDIA_INDEX", "0"),
        ("WEB_PORT", &pc.fake.port().to_string()),
    ]
    .map(|(key, value)| (key.to_owned(), value.to_owned()));
    Request {
        given: given.into(),
        web_password: Some(Secret::new("typed")),
        release: Some(release),
        ..Request::default()
    }
}

fn with(mut request: Request, key: &str, value: &str) -> Request {
    request.given.insert(key.to_owned(), value.to_owned());
    request
}

fn run(pc: &Pc, request: Request) -> (Result<Outcome>, String) {
    let said = RefCell::new(String::new());
    let outcome = install(&pc.system, request, &|line| *said.borrow_mut() += &format!("{line:?}\n"));
    (outcome, said.into_inner())
}

fn of(pc: &Pc, name: &str) -> Option<String> {
    fs::read_to_string(pc.folder.path().join(name)).ok()
}

fn break_step(pc: &Pc, name: &str, fails: bool) {
    pc.fake
        .behave(|behaviour| behaviour.steps.iter_mut().find(|step| step.name == name).unwrap().fails = fails);
}

// spec 11 R101, R104
#[test]
fn an_uninstall_puts_back_what_the_install_changed_and_leaves_the_games() {
    let pc = pc(Os::Linux);
    assert_eq!(run(&pc, request(&pc)).0.unwrap(), Outcome::Complete);
    assert_eq!(of(&pc, "services").as_deref(), Some("ours"));
    assert_eq!(of(&pc, "program/VERSION").as_deref(), Some("v2.0.0\n"));
    fs::create_dir_all(pc.fake.data().join("emu/nes")).unwrap();
    fs::write(pc.fake.data().join("emu/nes/a.nes"), "a game").unwrap();
    // A second run is no reason to forget what was there first.
    assert_eq!(run(&pc, request(&pc)).0.unwrap(), Outcome::Complete);

    assert_eq!(uninstall(&pc.system, false, &|_| {}).unwrap(), Outcome::Complete);
    assert_eq!(
        (of(&pc, "services").as_deref(), of(&pc, "extra"), of(&pc, "desktop")),
        (Some("before"), None, None)
    );
    assert!(!pc.fake.root().exists());
    assert_eq!(of(&pc, "data/emu/nes/a.nes").as_deref(), Some("a game"));
    assert!(Record::open(&pc.fake.state_dir()).unwrap().is_empty());
}

// spec 11 R4
#[test]
fn a_dry_run_lists_each_change_and_writes_nothing() {
    let pc = pc(Os::Windows);
    let asked = Request { is_dry_run: true, ..request(&pc) };
    let (outcome, said) = run(&pc, asked);
    assert_eq!(outcome.unwrap(), Outcome::Complete);
    for change in
        ["would copy GameCore v2.0.0", "would change services", "would change desktop", "would create"]
    {
        assert!(said.contains(change), "{change}: {said}");
    }
    assert!(!pc.fake.root().exists() && !pc.fake.data().exists() && !pc.fake.state_dir().exists());
    assert_eq!(of(&pc, "services").as_deref(), Some("before"));

    run(&pc, request(&pc)).0.unwrap();
    let before = snapshot(&pc.fake);
    let said = RefCell::new(String::new());
    uninstall(&pc.system, true, &|line| *said.borrow_mut() += &format!("{line:?}\n")).unwrap();
    assert!(said.borrow().contains("would undo: services"));
    assert_eq!((snapshot(&pc.fake), of(&pc, "services").as_deref()), (before, Some("ours")));
}

// spec 11 R6, R7
#[test]
fn a_failing_extra_is_told_and_the_console_is_there() {
    let pc = pc(Os::Windows);
    break_step(&pc, "extra", true);
    let (outcome, said) = run(&pc, request(&pc));
    assert_eq!(outcome.unwrap(), Outcome::WithoutAnExtra);
    assert_eq!(Outcome::WithoutAnExtra as u8, 4);
    assert!(said.contains(r#"Warning("extra: no luck")"#), "{said}");
    assert_eq!(of(&pc, "desktop").as_deref(), Some("ours"));
}

// spec 11 R8, R7
#[test]
fn the_desktop_stays_when_the_console_would_not_start() {
    let pc = pc(Os::Windows);
    break_step(&pc, "services", true);
    let (outcome, said) = run(&pc, request(&pc));
    assert_eq!(outcome.unwrap(), Outcome::Failed);
    assert_eq!((of(&pc, "desktop"), of(&pc, "sign-in").as_deref()), (None, Some("ours")));
    assert!(said.contains("desktop: left out"));
    // Repaired: the same command again.
    break_step(&pc, "services", false);
    assert_eq!(run(&pc, request(&pc)).0.unwrap(), Outcome::Complete);
    assert_eq!(of(&pc, "desktop").as_deref(), Some("ours"));
}

// spec 11 R67
#[test]
fn an_application_has_nothing_of_the_console_and_can_become_one() {
    let pc = pc(Os::Linux);
    run(&pc, with(request(&pc), "CONSOLE_MODE", "0")).0.unwrap();
    assert_eq!(
        (of(&pc, "services").as_deref(), of(&pc, "sign-in"), of(&pc, "desktop")),
        (Some("ours"), None, None)
    );
    for (mode, there) in [("1", Some("ours")), ("0", None)] {
        let given = Values::from([("CONSOLE_MODE".to_owned(), mode.to_owned())]);
        run(&pc, Request { given, ..Request::default() }).0.unwrap();
        assert_eq!((of(&pc, "sign-in").as_deref(), of(&pc, "desktop").as_deref()), (there, there), "{mode}");
        assert_eq!(of(&pc, "services").as_deref(), Some("ours"));
    }
}

// spec 11 R68
#[test]
fn a_change_of_mode_cut_short_is_finished_by_the_next_one() {
    let pc = pc(Os::Linux);
    run(&pc, request(&pc)).0.unwrap();
    let to_application =
        || Request { given: [("CONSOLE_MODE".to_owned(), "0".to_owned())].into(), ..Request::default() };
    break_step(&pc, "sign-in", true);
    assert_eq!(run(&pc, to_application()).0.unwrap(), Outcome::Failed);
    // The mode is written, and one part of the console is still there.
    assert_eq!((of(&pc, "sign-in").as_deref(), of(&pc, "desktop")), (Some("ours"), None));
    break_step(&pc, "sign-in", false);
    assert_eq!(run(&pc, to_application()).0.unwrap(), Outcome::Complete);
    assert_eq!(of(&pc, "sign-in"), None);
}

// spec 11 R103
#[test]
fn an_uninstall_without_a_record() {
    let linux = pc(Os::Linux);
    assert_eq!(uninstall(&linux.system, false, &|_| {}).unwrap(), Outcome::Complete);
    let windows = pc(Os::Windows);
    assert!(
        uninstall(&windows.system, false, &|_| {}).unwrap_err().to_string().contains("no install record")
    );
}

// spec 11 R104
#[test]
fn an_uninstall_that_fails_keeps_what_a_second_one_needs() {
    let pc = pc(Os::Linux);
    run(&pc, request(&pc)).0.unwrap();
    break_step(&pc, "services", true);
    assert_eq!(uninstall(&pc.system, false, &|_| {}).unwrap(), Outcome::Failed);
    assert!(pc.fake.root().join("bin/gamecore-setup").exists() && of(&pc, "desktop").is_none());
    break_step(&pc, "services", false);
    assert_eq!(uninstall(&pc.system, false, &|_| {}).unwrap(), Outcome::Complete);
    assert_eq!(of(&pc, "services").as_deref(), Some("before"));
    assert!(!pc.fake.root().exists());
}

#[test]
fn a_game_that_does_not_close_stops_the_uninstall() {
    let pc = pc(Os::Linux);
    run(&pc, request(&pc)).0.unwrap();
    pc.fake.behave(|behaviour| behaviour.survivors = json!(["pcsx2"]));
    pc.fake.start_again();
    assert!(uninstall(&pc.system, false, &|_| {}).unwrap_err().to_string().contains("pcsx2 did not close"));
    assert_eq!(of(&pc, "services").as_deref(), Some("ours"));
}

// spec 11 R5
#[test]
fn an_install_and_an_uninstall_never_run_together() {
    let pc = pc(Os::Linux);
    run(&pc, request(&pc)).0.unwrap();
    let _held = Lock::take(&pc.fake.state_dir()).unwrap();
    assert!(run(&pc, request(&pc)).0.is_err());
    assert!(uninstall(&pc.system, false, &|_| {}).is_err());
    // Looking is always possible.
    uninstall(&pc.system, true, &|_| {}).unwrap();
}

// spec 11 R20
#[test]
fn a_system_too_old_is_refused_at_once_but_what_is_there_can_be_repaired() {
    let pc = pc(Os::Windows);
    pc.fake.behave(|behaviour| behaviour.failing.push("check the system".into()));
    assert!(run(&pc, request(&pc)).0.is_err());
    assert_eq!(of(&pc, "services").as_deref(), Some("before"));
    pc.fake.behave(|behaviour| behaviour.failing.clear());
    run(&pc, request(&pc)).0.unwrap();
    pc.fake.behave(|behaviour| behaviour.failing.push("check the system".into()));
    run(&pc, request(&pc)).0.unwrap();
}

// spec 11 R2, R28, R23, R95
#[test]
fn an_install_over_the_python_edition_replaces_its_program_and_keeps_every_file_of_the_player() {
    for layout in LAYOUTS {
        let folder = tempfile::tempdir().unwrap();
        let fake = installed_pc(folder.path(), layout, Os::Linux);
        if layout == Layout::Former {
            let state = fake.state_dir();
            fs::remove_file(state.join("install-manifest.json")).unwrap();
            let root = fake.root();
            let text = format!("USER_CREATED=0\nUSER_NAME=player\nGAMECORE_PATH={}\n", root.display());
            fs::write(state.join("manifest.env"), text).unwrap();
        }
        let before = snapshot(&fake);
        let pc = with_steps(folder, fake);
        pc.fake.start_again();
        let mut asked = request(&pc);
        asked.web_password = None;
        fs::write(pc.fake.root().join("unknown.txt"), "x").unwrap();
        let (outcome, said) = run(&pc, asked);
        assert_eq!(outcome.unwrap(), Outcome::Complete, "{said}");
        fs::remove_file(pc.fake.root().join("unknown.txt")).unwrap();
        assert_eq!(snapshot(&pc.fake), updated(&before, Os::Linux, "v2.0.0"), "{layout:?}");
        // It ran, and runs again.
        assert_eq!(pc.fake.asked().last().map(String::as_str), Some("start v2.0.0"));
    }
}

#[test]
fn a_folder_full_of_somebody_else_s_files_is_refused() {
    let pc = pc(Os::Windows);
    fs::create_dir_all(pc.fake.root().join("docs")).unwrap();
    let (outcome, said) = run(&pc, request(&pc));
    assert_eq!(outcome.unwrap(), Outcome::Failed);
    assert!(said.contains("holds other files (docs)"), "{said}");
    assert!(!pc.fake.root().join("bin").exists());
}

#[test]
fn one_step_can_be_asked_for_alone_and_a_wrong_name_is_refused() {
    let pc = pc(Os::Linux);
    run(&pc, request(&pc)).0.unwrap();
    fs::write(pc.folder.path().join("extra"), "changed").unwrap();
    fs::write(pc.folder.path().join("services"), "changed").unwrap();
    let only =
        |name: &str| Request { only: vec![name.to_owned()], ..with(request(&pc), "CONSOLE_MODE", "0") };
    run(&pc, only("extra")).0.unwrap();
    assert_eq!(
        (of(&pc, "extra").as_deref(), of(&pc, "services").as_deref()),
        (Some("ours"), Some("changed"))
    );
    // One step tried again is not a new choice.
    assert_eq!(Record::open(&pc.fake.state_dir()).unwrap().setting("ConsoleMode"), Some("1"));
    assert!(run(&pc, only("nonsense")).0.unwrap_err().to_string().contains("no step named nonsense"));
}

// spec 11 R27, R19
#[test]
fn no_password_is_written_on_the_disk() {
    let pc = pc(Os::Linux);
    let mut asked = with(request(&pc), "SS_PASSWORD", "hunter2");
    asked.web_password = Some(Secret::new("hunter3"));
    asked.logon_password = Some(Secret::new("hunter4"));
    run(&pc, asked).0.unwrap();
    for folder in [pc.fake.root(), pc.fake.state_dir()] {
        for (path, text) in crate::update::testing::every_file(Path::new(&folder)) {
            // Our own program, which holds this test.
            assert!(path.starts_with("update") || !text.contains("hunter"), "{}", path.display());
        }
    }
    assert!(!pc.fake.asked().iter().any(|line| line.contains("hunter")));
}
