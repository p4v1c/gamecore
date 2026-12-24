use std::{cell::RefCell, fs};

use platform::Os;
use serde_json::json;

use super::{super::testing::*, *};
use crate::{fake::FakeSystem, record::Record, release};

const ON: [Os; 2] = [Os::Linux, Os::Windows];

fn update(system: &FakeSystem, archive: &Path) -> Result<()> {
    apply(system, archive, &QUICK, &|_| {})
}

fn is_guarded(folder: &Path) -> bool {
    folder.join("guard").exists()
}

// spec 11 R81, R95, R28
#[test]
fn an_update_replaces_the_release_and_nothing_else() {
    for (os, layout) in ON.into_iter().flat_map(|os| LAYOUTS.map(|layout| (os, layout))) {
        let folder = tempfile::tempdir().unwrap();
        let system = installed_pc(folder.path(), layout, os);
        system.start_all(&system.root()).unwrap();
        let before = snapshot(&system);
        update(&system, &archive_of(folder.path(), os, "v2.0.0")).unwrap();
        assert_eq!(snapshot(&system), updated(&before, os, "v2.0.0"), "{layout:?}");
        assert_eq!(ending(&system), Some(Ending::Installed));
        assert!(!is_guarded(folder.path()));
        assert!(
            !system.root().join(".update/new").exists() && !system.root().join(".update/failed").exists()
        );
    }
}

// spec 11 R70, R84
#[test]
fn it_guards_then_stops_then_refreshes_then_starts() {
    let folder = tempfile::tempdir().unwrap();
    let system = installed_pc(folder.path(), Layout::Apart, Os::Linux);
    system.start_all(&system.root()).unwrap();
    system.asked();
    update(&system, &archive_of(folder.path(), Os::Linux, "v2.0.0")).unwrap();
    let asked = system.asked();
    let shown: Vec<&str> = asked.iter().map(|line| line.split(" --root").next().unwrap()).collect();
    let tail = &shown[shown.len() - 7..];
    assert_eq!(tail[..3], ["guard on", "notice on", "stop v1.0.0"]);
    assert!(tail[3].replace('\\', "/").ends_with("state/update/next/gamecore-setup refresh"), "{asked:?}");
    assert_eq!(tail[4..], ["start v2.0.0", "notice off", "guard off"]);
}

// The first half reads this word: it took the end of an older update for the end of this one, and deleted the
// archive under it.
#[test]
fn an_update_says_nothing_of_the_one_before_it() {
    use super::super::plan::Phase;
    for phase in [Phase::Done, Phase::Preparing, Phase::Swapping] {
        let folder = tempfile::tempdir().unwrap();
        let system = installed_pc(folder.path(), Layout::Apart, Os::Linux);
        system.start_all(&system.root()).unwrap();
        let state = system.state_dir();
        fs::create_dir_all(super::super::folder(&state)).unwrap();
        let mut plan = Plan::new(&system.root(), 1, "v2.0.0", ["bin".to_owned()].into(), true).unwrap();
        plan.phase = phase;
        plan.write(&state).unwrap();
        let archive = archive_of(folder.path(), Os::Linux, "v2.0.0");
        let words = RefCell::new(vec![]);
        apply(&system, &archive, &QUICK, &|_| words.borrow_mut().push(Last::read(&state).is_some())).unwrap();
        assert_eq!(
            words.borrow().iter().position(|is_said| *is_said),
            Some(words.borrow().len() - 1),
            "{phase:?}"
        );
        assert_eq!(ending(&system), Some(Ending::Installed));
    }
}

// spec 11 R82, R83
#[test]
fn a_version_that_does_not_work_is_taken_back() {
    type Break = fn(&mut crate::fake::Behaviour);
    let faults: [(&str, Break); 4] = [
        ("does not answer", |pc| pc.sick.push("v2.0.0".into())),
        ("shows nothing", |pc| pc.blind.push("v2.0.0".into())),
        ("does not start", |pc| pc.failing.push("start v2.0.0".into())),
        ("could not be brought", |pc| pc.failing.push(" refresh --root".into())),
    ];
    for (layout, (says, fault)) in LAYOUTS.into_iter().flat_map(|layout| faults.map(|fault| (layout, fault)))
    {
        let folder = tempfile::tempdir().unwrap();
        let system = installed_pc(folder.path(), layout, Os::Linux);
        system.start_all(&system.root()).unwrap();
        let before = snapshot(&system);
        system.behave(fault);
        assert!(update(&system, &archive_of(folder.path(), Os::Linux, "v2.0.0")).is_err());
        let last = Last::read(&system.state_dir()).unwrap();
        assert_eq!(
            (last.result, last.from.as_str(), last.to.as_str()),
            (Ending::RolledBack, "v1.0.0", "v2.0.0")
        );
        assert!(last.detail.contains(says), "{}", last.detail);
        assert_eq!(snapshot(&system), before, "{layout:?} {says}");
        // What lives outside the folder went back too, and GameCore runs.
        let asked = system.asked();
        assert_eq!(
            asked[asked.len() - 4..],
            ["refresh v1.0.0", "start v1.0.0", "notice off", "guard off"],
            "{says}"
        );
        assert_eq!(Server::new(system.port()).health(), Health::Ready);
        assert!(!is_guarded(folder.path()));
    }
}

/// Every reason to refuse is found while the present version still runs.
fn refused(change: impl Fn(&FakeSystem, &Path), archive: impl Fn(&Path) -> std::path::PathBuf) -> String {
    let folder = tempfile::tempdir().unwrap();
    let system = installed_pc(folder.path(), Layout::DataInRoot, Os::Linux);
    system.start_all(&system.root()).unwrap();
    let archive = archive(folder.path());
    change(&system, folder.path());
    let before = snapshot(&system);
    system.asked();
    let error = format!("{:#}", update(&system, &archive).unwrap_err());
    assert_eq!(snapshot(&system), before, "{error}");
    let asked = system.asked();
    assert!(!asked.iter().any(|line| line.starts_with("stop")), "{error}: {asked:?}");
    assert_eq!(ending(&system), Some(Ending::Failed), "{error}");
    assert!(!is_guarded(folder.path()) && !system.root().join(".update").join("new").exists(), "{error}");
    assert!(Server::new(system.port()).is_listening(), "{error}");
    error
}

fn good(folder: &Path) -> std::path::PathBuf {
    archive_of(folder, Os::Linux, "v2.0.0")
}

fn nothing(_: &FakeSystem, _: &Path) {}

// spec 11 R85
#[test]
fn a_program_that_cannot_start_is_found_before_anything_stops() {
    for program in ["bin/gamecore help", "bin/gamecore-setup help", "shell/GameCore"] {
        let error = refused(|system, _| system.behave(|pc| pc.failing.push(program.into())), good);
        assert!(error.contains("does not start"), "{error}");
    }
}

// spec 11 R88, R89
#[test]
fn only_a_whole_signed_and_newer_release_is_installed() {
    let error =
        refused(|_, folder| fs::write(folder.join("download/gamecore-ota.tar.gz.sig"), "00").unwrap(), good);
    assert!(error.contains("signature"), "{error}");
    let error =
        refused(|_, folder| fs::remove_file(folder.join("download/gamecore-ota.tar.gz.sig")).unwrap(), good);
    assert!(error.contains("signature"), "{error}");
    // Signed as version 2, replaced by another file afterwards.
    let swapped = |_: &FakeSystem, folder: &Path| {
        let signature = folder.join("download/gamecore-ota.tar.gz.sig");
        let kept = fs::read(&signature).unwrap();
        archive_of(folder, Os::Linux, "v3.0.0");
        fs::write(signature, kept).unwrap();
    };
    assert!(refused(swapped, good).contains("is not GameCore's"));
    assert!(refused(nothing, |folder| archive_of(folder, Os::Linux, "v0.9.0")).contains("older"));
    let without_shell = |folder: &Path| {
        let mut files = release::tests::files(Os::Linux, "v2.0.0");
        files.retain(|(name, _)| !name.starts_with("shell"));
        pack(folder, Os::Linux, &files)
    };
    assert!(refused(nothing, without_shell).contains("incomplete"));
}

// spec 11 R87
#[test]
fn a_game_that_runs_or_stays_stops_the_update_and_not_the_other_way_round() {
    let playing = |system: &FakeSystem, _: &Path| {
        system.behave(|pc| pc.session = json!({"game_key": "zelda.nes", "state": "foreground"}));
        system.start_again();
    };
    assert!(refused(playing, good).contains("zelda.nes"));
    let staying = |system: &FakeSystem, _: &Path| {
        system.behave(|pc| pc.survivors = json!(["dolphin"]));
        system.start_again();
    };
    assert!(refused(staying, good).contains("dolphin did not close"));
}

// spec 11 R87
#[test]
fn a_server_that_does_not_stop_is_left_alone_with_its_files() {
    let folder = tempfile::tempdir().unwrap();
    let system = installed_pc(folder.path(), Layout::Apart, Os::Windows);
    system.start_all(&system.root()).unwrap();
    system.behave(|pc| pc.stops = false);
    let before = snapshot(&system);
    let error = update(&system, &archive_of(folder.path(), Os::Windows, "v2.0.0")).unwrap_err();
    assert!(format!("{error:#}").contains("still answers"), "{error:#}");
    assert_eq!((snapshot(&system), ending(&system)), (before, Some(Ending::Failed)));
    assert!(!is_guarded(folder.path()));
}

// spec 11 R92
#[test]
fn a_source_checkout_is_never_replaced() {
    let error = refused(|system, _| fs::create_dir(system.root().join(".git")).unwrap(), good);
    assert!(error.contains("source checkout"));
}

// spec 11 R76
#[test]
fn a_closed_application_is_updated_and_stays_closed() {
    let folder = tempfile::tempdir().unwrap();
    let system = installed_pc(folder.path(), Layout::Apart, Os::Windows);
    let mut record = Record::open(&system.state_dir()).unwrap();
    let mut settings = record.step("settings").unwrap().clone();
    settings.insert("ConsoleMode".into(), "0".into());
    record.set_settings(settings).unwrap();
    system.behave(|pc| pc.is_open = false);
    update(&system, &archive_of(folder.path(), Os::Windows, "v2.0.0")).unwrap();
    assert!(!system.asked().iter().any(|line| line.starts_with("start")));
}

// spec 11 R5
#[test]
fn a_second_update_neither_starts_nor_speaks_for_the_first() {
    let folder = tempfile::tempdir().unwrap();
    let system = installed_pc(folder.path(), Layout::Apart, Os::Linux);
    let archive = good(folder.path());
    let held = Lock::take(&system.state_dir()).unwrap();
    assert!(update(&system, &archive).is_err());
    assert_eq!(ending(&system), None);
    drop(held);
    update(&system, &archive).unwrap();
}

#[test]
fn a_release_the_version_before_cannot_follow_says_so_and_has_no_way_back() {
    let folder = tempfile::tempdir().unwrap();
    let system = installed_pc(folder.path(), Layout::Apart, Os::Linux);
    let mut files = release::tests::files(Os::Linux, "v2.0.0");
    let manifest = files.iter_mut().find(|(name, _)| name == release::MANIFEST).unwrap();
    manifest.1 = manifest.1.replacen('{', r#"{"oldest_reader":"v1.5.0","#, 1);
    let said = RefCell::new(String::new());
    let archive = pack(folder.path(), Os::Linux, &files);
    apply(&system, &archive, &QUICK, &|line| *said.borrow_mut() += &format!("{line:?}")).unwrap();
    assert!(said.borrow().contains("cannot go back"));
    assert!(roll_back(&system, &QUICK, &|_| {}).unwrap_err().to_string().contains("no way back"));
}

#[test]
fn the_version_before_comes_back_when_somebody_asks_and_only_once() {
    for layout in LAYOUTS.into_iter().filter(|layout| *layout != Layout::Former) {
        let folder = tempfile::tempdir().unwrap();
        let system = installed_pc(folder.path(), layout, Os::Linux);
        let before = snapshot(&system);
        assert!(roll_back(&system, &QUICK, &|_| {}).is_err());
        update(&system, &good(folder.path())).unwrap();
        roll_back(&system, &QUICK, &|_| {}).unwrap();
        assert_eq!(snapshot(&system), before, "{layout:?}");
        assert!(roll_back(&system, &QUICK, &|_| {}).is_err());
        assert!(!is_guarded(folder.path()));
        // And forward again.
        update(&system, &good(folder.path())).unwrap();
    }
}

// The first update of a PC that had the Python edition keeps it aside: its services are gone.
#[test]
fn there_is_no_way_back_to_the_python_edition() {
    let folder = tempfile::tempdir().unwrap();
    let system = installed_pc(folder.path(), Layout::Former, Os::Linux);
    update(&system, &good(folder.path())).unwrap();
    let before = snapshot(&system);
    let error = roll_back(&system, &QUICK, &|_| {}).unwrap_err().to_string();
    assert!(error.contains("Python edition"), "{error}");
    assert_eq!(snapshot(&system), before);
}

// spec 11 R87
#[test]
fn a_return_somebody_asks_for_moves_nothing_while_gamecore_runs() {
    type Break = fn(&mut crate::fake::Behaviour);
    let faults: [Break; 2] = [|pc| pc.failing.push("stop ".into()), |pc| pc.stops = false];
    for fault in faults {
        let folder = tempfile::tempdir().unwrap();
        let system = installed_pc(folder.path(), Layout::Apart, Os::Windows);
        update(&system, &archive_of(folder.path(), Os::Windows, "v2.0.0")).unwrap();
        let before = snapshot(&system);
        system.asked();
        system.behave(fault);
        assert!(roll_back(&system, &QUICK, &|_| {}).is_err());
        assert_eq!(snapshot(&system), before);
        let asked = system.asked();
        assert_eq!(asked[asked.len() - 3..], ["start v2.0.0", "notice off", "guard off"], "{asked:?}");
        assert!(!is_guarded(folder.path()));
        // Later, when it does stop.
        system.behave(|pc| (pc.stops, pc.failing) = (true, vec![]));
        roll_back(&system, &QUICK, &|_| {}).unwrap();
    }
}

/// Windows refuses to move what a program holds open; here, something is in the way of one entry.
#[test]
fn one_entry_that_cannot_move_back_does_not_keep_the_others() {
    let folder = tempfile::tempdir().unwrap();
    let system = installed_pc(folder.path(), Layout::Apart, Os::Linux);
    update(&system, &good(folder.path())).unwrap();
    let plan = Plan::read(&system.state_dir()).unwrap().unwrap();
    fs::create_dir_all(plan.failed().join("bin/held")).unwrap();
    assert!(format!("{:#}", swap::undo(&plan).unwrap_err()).contains("bin"));
    let text = |name: &str| fs::read_to_string(system.root().join(name)).unwrap();
    assert_eq!((text("shell/GameCore").as_str(), text("VERSION").as_str()), ("v1.0.0 program", "v1.0.0\n"));
    fs::remove_dir_all(plan.failed()).unwrap();
    swap::undo(&plan).unwrap();
    assert_eq!(text("bin/gamecore"), "v1.0.0 program");
}

#[cfg(target_os = "linux")]
#[test]
fn a_return_refused_half_way_starts_what_there_is_and_is_repaired_later() {
    use std::os::unix::fs::PermissionsExt;
    let folder = tempfile::tempdir().unwrap();
    let system = installed_pc(folder.path(), Layout::Apart, Os::Linux);
    let before = snapshot(&system);
    update(&system, &good(folder.path())).unwrap();
    let previous = system.root().join(".update/previous");
    let allow = |mode| fs::set_permissions(&previous, fs::Permissions::from_mode(mode)).unwrap();
    allow(0o555);
    system.asked();
    let error = format!("{:#}", roll_back(&system, &QUICK, &|_| {}).unwrap_err());
    allow(0o755);
    assert!(error.contains("could not be put back"), "{error}");
    assert_eq!(ending(&system), Some(Ending::Broken));
    assert!(system.asked().iter().any(|line| line.starts_with("start")) && is_guarded(folder.path()));
    guard::guard(&system).unwrap();
    assert_eq!(snapshot(&system), before);
}

#[test]
fn an_update_refused_by_a_game_keeps_the_way_back() {
    let folder = tempfile::tempdir().unwrap();
    let system = installed_pc(folder.path(), Layout::Apart, Os::Linux);
    let before = snapshot(&system);
    update(&system, &good(folder.path())).unwrap();
    system.behave(|pc| pc.survivors = json!(["dolphin"]));
    system.start_again();
    assert!(update(&system, &archive_of(folder.path(), Os::Linux, "v3.0.0")).is_err());
    system.behave(|pc| pc.survivors = json!([]));
    system.start_again();
    roll_back(&system, &QUICK, &|_| {}).unwrap();
    assert_eq!(snapshot(&system), before);
}

/// They are in a folder of the player, and an administrator reads them.
#[cfg(target_os = "linux")]
#[test]
fn a_link_or_a_pipe_is_no_archive() {
    let folder = tempfile::tempdir().unwrap();
    let system = installed_pc(folder.path(), Layout::Apart, Os::Linux);
    let archive = archive_of(folder.path(), Os::Linux, "v2.0.0");
    let real = folder.path().join("real");
    fs::rename(&archive, &real).unwrap();
    std::os::unix::fs::symlink(&real, &archive).unwrap();
    assert!(update(&system, &archive).is_err());
    fs::remove_file(&archive).unwrap();
    assert!(std::process::Command::new("mkfifo").arg(&archive).status().unwrap().success());
    assert!(format!("{:#}", update(&system, &archive).unwrap_err()).contains("this is not a file"));
}
