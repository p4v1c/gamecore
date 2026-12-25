use std::{cell::RefCell, fs, path::Path};

use platform::Os;
use serde_json::json;

use super::*;
use crate::{
    fake::{FakeStep, FakeSystem},
    release,
    update::{
        last::Last,
        plan::{Phase, Plan},
        testing::{LAYOUTS, Layout, installed_pc, snapshot, updated},
    },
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
    let of_the_wizard = pc.fake.state_dir().join("wizard");
    fs::create_dir_all(of_the_wizard.join("addons")).unwrap();
    fs::write(of_the_wizard.join("setup.lock"), "").unwrap();

    pc.fake.asked();
    assert_eq!(uninstall(&pc.system, Also::default(), false, &|_| {}).unwrap(), Outcome::Complete);
    // Windows deletes no program that runs: this one may be in that folder.
    assert!(pc.fake.asked().contains(&format!("leave {} (whole)", pc.fake.root().display())));
    assert_eq!(
        (of(&pc, "services").as_deref(), of(&pc, "extra"), of(&pc, "desktop")),
        (Some("before"), None, None)
    );
    assert!(!pc.fake.root().exists() && !of_the_wizard.exists());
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
    uninstall(&pc.system, Also::default(), true, &|line| *said.borrow_mut() += &format!("{line:?}\n"))
        .unwrap();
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
    assert_eq!(uninstall(&linux.system, Also::default(), false, &|_| {}).unwrap(), Outcome::Complete);
    let windows = pc(Os::Windows);
    assert!(
        uninstall(&windows.system, Also::default(), false, &|_| {})
            .unwrap_err()
            .to_string()
            .contains("no install record")
    );
}

// spec 11 R104
#[test]
fn an_uninstall_that_fails_keeps_what_a_second_one_needs() {
    let pc = pc(Os::Linux);
    run(&pc, request(&pc)).0.unwrap();
    break_step(&pc, "services", true);
    assert_eq!(uninstall(&pc.system, Also::default(), false, &|_| {}).unwrap(), Outcome::Failed);
    assert!(pc.fake.root().join("bin/gamecore-setup").exists() && of(&pc, "desktop").is_none());
    break_step(&pc, "services", false);
    assert_eq!(uninstall(&pc.system, Also::default(), false, &|_| {}).unwrap(), Outcome::Complete);
    assert_eq!(of(&pc, "services").as_deref(), Some("before"));
    assert!(!pc.fake.root().exists());
}

#[test]
fn a_game_that_does_not_close_stops_the_uninstall() {
    let pc = pc(Os::Linux);
    run(&pc, request(&pc)).0.unwrap();
    pc.fake.behave(|behaviour| behaviour.survivors = json!(["pcsx2"]));
    pc.fake.start_again();
    assert!(
        uninstall(&pc.system, Also::default(), false, &|_| {})
            .unwrap_err()
            .to_string()
            .contains("pcsx2 did not close")
    );
    assert_eq!(of(&pc, "services").as_deref(), Some("ours"));
}

// spec 11 R5
#[test]
fn an_install_and_an_uninstall_never_run_together() {
    let pc = pc(Os::Linux);
    run(&pc, request(&pc)).0.unwrap();
    let _held = Lock::take(&pc.fake.state_dir()).unwrap();
    assert!(run(&pc, request(&pc)).0.is_err());
    assert!(uninstall(&pc.system, Also::default(), false, &|_| {}).is_err());
    // Looking is always possible.
    uninstall(&pc.system, Also::default(), true, &|_| {}).unwrap();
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
#[cfg_attr(windows, ignore = "The file of the former edition of Linux: a backslash escapes in it")]
fn an_install_over_the_python_edition_replaces_its_program_and_keeps_every_file_of_the_player() {
    for layout in LAYOUTS {
        let folder = tempfile::tempdir().unwrap();
        let fake = installed_pc(folder.path(), layout, Os::Linux);
        if layout == Layout::Former {
            let state = fake.state_dir();
            fs::remove_file(state.join("install-manifest.json")).unwrap();
            let root = fake.root();
            let text = format!(
                "USER_CREATED=0\nUSER_NAME=player\nGAMECORE_PATH={}\nWEB_PORT={}\n",
                root.display(),
                fake.port()
            );
            fs::write(state.join("manifest.env"), text).unwrap();
        }
        let before = snapshot(&fake);
        let pc = with_steps(folder, fake);
        pc.fake.start_again();
        let mut asked = request(&pc);
        asked.web_password = None;
        fs::write(pc.fake.root().join("unknown.txt"), "x").unwrap();
        if layout == Layout::Former {
            // It stayed, and the install after an uninstall refused the folder for it.
            fs::create_dir(pc.fake.root().join(".claude")).unwrap();
        }
        let (outcome, said) = run(&pc, asked);
        assert_eq!(outcome.unwrap(), Outcome::Complete, "{said}");
        fs::remove_file(pc.fake.root().join("unknown.txt")).unwrap();
        assert!(!pc.fake.root().join(".claude").exists(), "{layout:?}");
        assert_eq!(snapshot(&pc.fake), updated(&before, Os::Linux, "v2.0.0"), "{layout:?}");
        // It ran, and runs again.
        assert_eq!(pc.fake.asked().last().map(String::as_str), Some("start v2.0.0"));
    }
}

#[test]
fn a_folder_full_of_somebody_else_s_files_is_refused() {
    let pc = pc(Os::Windows);
    fs::create_dir_all(pc.fake.root().join("docs")).unwrap();
    fs::write(pc.fake.root().join("docs/a letter"), "theirs").unwrap();
    let error = run(&pc, request(&pc)).0.unwrap_err();
    assert!(error.to_string().contains("holds other files (docs)"), "{error:#}");
    assert!(!pc.fake.root().join("bin").exists());
    // Services without a program were what was left.
    assert_eq!(of(&pc, "services").as_deref(), Some("before"));
    assert!(Record::open(&pc.fake.state_dir()).unwrap().is_empty());
    // What an uninstall left, with a terminal in it.
    fs::remove_dir_all(pc.fake.root()).unwrap();
    fs::create_dir_all(pc.fake.root().join("bin")).unwrap();
    assert_eq!(run(&pc, request(&pc)).0.unwrap(), Outcome::Complete);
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

#[test]
fn a_running_python_edition_for_linux_closes_its_games_by_its_own_route() {
    let folder = tempfile::tempdir().unwrap();
    let pc = with_steps_of_the_folder(folder, |path| installed_pc(path, Layout::Former, Os::Linux));
    pc.fake.behave(|behaviour| (behaviour.is_former, behaviour.survivors) = (true, json!(["a game"])));
    pc.fake.start_again();
    assert!(
        run(&pc, request(&pc)).0.is_err() && uninstall(&pc.system, Also::default(), false, &|_| {}).is_err()
    );
    pc.fake.behave(|behaviour| behaviour.survivors = json!([]));
    pc.fake.start_again();
    assert_eq!(run(&pc, request(&pc)).0.unwrap(), Outcome::Complete);
    assert_eq!(uninstall(&pc.system, Also::default(), false, &|_| {}).unwrap(), Outcome::Complete);
}

fn with_steps_of_the_folder(folder: tempfile::TempDir, make: impl FnOnce(&Path) -> FakeSystem) -> Pc {
    let fake = make(folder.path());
    with_steps(folder, fake)
}

/// An update cut in the middle, on a disk that lost these entries.
fn broken(pc: &Pc, lost: &[&str]) {
    let root = pc.fake.root();
    let entries = ["bin".to_owned(), "VERSION".to_owned()].into();
    let mut plan = Plan::new(&root, 1, "v3.0.0", entries, true).unwrap();
    plan.phase = Phase::Swapping;
    plan.write(&pc.fake.state_dir()).unwrap();
    for name in lost {
        let path = root.join(name);
        if path.is_dir() { fs::remove_dir_all(path).unwrap() } else { fs::remove_file(path).unwrap() }
    }
    assert!(guard::guard(&*pc.system).is_err());
}

// spec 11 R84
#[test]
fn an_installer_with_a_release_repairs_what_the_guard_cannot() {
    for lost in [vec!["bin"], vec!["bin", "VERSION"], vec!["bin", "VERSION", "release.json"]] {
        let pc = pc(Os::Linux);
        run(&pc, request(&pc)).0.unwrap();
        broken(&pc, &lost);
        // Without a release there is nothing to repair it with.
        assert!(run(&pc, Request::default()).0.is_err());
        let (outcome, said) = run(&pc, request(&pc));
        assert_eq!(outcome.unwrap(), Outcome::Complete, "{said}");
        assert!(said.contains("is missing from both versions"), "{said}");
        assert!(pc.fake.root().join("bin/gamecore").is_file());
        // The TV has nothing left to tell, and the next start nothing to repair.
        assert!(!Last::path(&pc.fake.state_dir()).exists());
        guard::guard(&*pc.system).unwrap();
        assert_eq!(run(&pc, request(&pc)).0.unwrap(), Outcome::Complete);
    }
}

// spec 11 R101
#[test]
fn an_uninstall_of_a_broken_version_leaves_nothing_of_it() {
    let pc = pc(Os::Linux);
    run(&pc, request(&pc)).0.unwrap();
    broken(&pc, &["bin", "VERSION", "release.json"]);
    fs::create_dir(pc.fake.root().join("bin")).unwrap();
    assert_eq!(uninstall(&pc.system, Also::default(), false, &|_| {}).unwrap(), Outcome::Complete);
    assert!(!pc.fake.root().join("bin").exists() && !pc.fake.root().join(".update").exists());
    assert!(!crate::update::folder(&pc.fake.state_dir()).exists() && of(&pc, "guard").is_none());
}

// spec 11 R87
#[test]
fn another_port_does_not_hide_the_server_that_runs() {
    let pc = pc(Os::Linux);
    run(&pc, request(&pc)).0.unwrap();
    pc.fake.behave(|behaviour| behaviour.survivors = json!(["pcsx2"]));
    pc.fake.start_again();
    pc.fake.asked();
    let another = || with(request(&pc), "WEB_PORT", "9");
    // Twice: the first refusal must not leave the new port in the record.
    for _ in 0..2 {
        assert!(format!("{:#}", run(&pc, another()).0.unwrap_err()).contains("pcsx2 did not close"));
    }
    assert!(!pc.fake.asked().iter().any(|line| line.starts_with("stop")));
    pc.fake.behave(|behaviour| behaviour.survivors = json!([]));
    pc.fake.start_again();
    assert_eq!(run(&pc, another()).0.unwrap(), Outcome::Complete);
    assert!(pc.fake.asked().iter().any(|line| line.starts_with("stop")));
    assert_eq!(Record::open(&pc.fake.state_dir()).unwrap().setting("Port"), Some("9"));
}

// spec 11 R87
#[test]
fn a_server_that_does_not_stop_is_left_running_as_it_was() {
    let pc = pc(Os::Linux);
    run(&pc, request(&pc)).0.unwrap();
    pc.fake.start_again();
    pc.fake.asked();
    pc.fake.behave(|behaviour| behaviour.failing.push("stop ".into()));
    assert!(run(&pc, with(request(&pc), "CONSOLE_MODE", "0")).0.is_err());
    assert_eq!(pc.fake.asked().last().map(String::as_str), Some("start v2.0.0"));
    assert_eq!(Record::open(&pc.fake.state_dir()).unwrap().setting("ConsoleMode"), Some("1"));
}

// spec 11 R90
#[test]
fn a_copy_that_fails_leaves_no_half_of_a_release() {
    let pc = pc(Os::Linux);
    let asked = request(&pc);
    let inside = pc.folder.path().join("release/frontend/dist/link");
    platform::files::link_dir(&inside, pc.folder.path()).unwrap();
    assert_eq!(run(&pc, asked).0.unwrap(), Outcome::Failed);
    assert!(!pc.fake.root().join(".update/new").exists());
    // Nor services for a program that is not there.
    assert_eq!((of(&pc, "services").as_deref(), of(&pc, "extra")), (Some("before"), None));
}

#[test]
fn the_emulators_go_only_when_somebody_asks() {
    let removed = |line: &String| line.ends_with("gamecore emu remove all --files");
    for (emulators, fails) in [(false, false), (true, false), (true, true)] {
        let pc = pc(Os::Linux);
        run(&pc, request(&pc)).0.unwrap();
        let said = RefCell::new(String::new());
        let failure = "[gamecore-emu] FAILED ps2: it is open".to_owned();
        pc.fake.behave(|behaviour| {
            if fails {
                (behaviour.answers, behaviour.failing) =
                    (vec![("emu remove".into(), failure)], vec!["emu remove".into()]);
            }
        });
        pc.fake.asked();
        let also = Also { emulators, ..Also::default() };
        let outcome =
            uninstall(&pc.system, also, false, &|line| *said.borrow_mut() += &format!("{line:?}\n"));
        // One that stays is told, and is no reason to keep GameCore.
        assert_eq!(outcome.unwrap(), Outcome::Complete);
        assert_eq!(pc.fake.asked().iter().any(removed), emulators);
        assert_eq!(said.borrow().contains("ps2 is still there: it is open"), fails, "{}", said.borrow());
        assert_eq!(said.borrow().contains("Emulators and applications: left as they are"), !emulators);
    }
}
