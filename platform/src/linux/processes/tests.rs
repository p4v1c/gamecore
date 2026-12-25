//! On real processes: small shells, never on the screen.

use std::{
    fs,
    path::Path,
    time::{Duration, Instant},
};

use tempfile::TempDir;

use super::*;

fn shell(script: &str, name: &str) -> Launch {
    Launch {
        program: "/bin/sh".into(),
        args: vec!["-c".into(), script.into()],
        env: EnvChange { set: vec![(SESSION_VARIABLE.into(), name.into())], remove: Vec::new() },
        folder: None,
        log: None,
        as_user: false,
        held_script: None,
        sound_id: None,
        is_call: false,
    }
}

/// A game, ended when the test does, whatever happened.
struct Game(Box<dyn Tree>);

impl Drop for Game {
    fn drop(&mut self) {
        let _ = self.0.terminate();
    }
}

fn start(script: &str, name: &str) -> Game {
    Game(LinuxProcesses.spawn(shell(script, name)).unwrap())
}

fn wait_until(what: &str, mut is_true: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(10);
    while !is_true() {
        assert!(Instant::now() < end, "{what}");
        thread::sleep(Duration::from_millis(5));
    }
}

fn states(tree: &dyn Tree) -> Vec<char> {
    let state = |pid: &u32| {
        let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        stat.rsplit_once(')')?.1.trim().chars().next()
    };
    tree.process_ids().iter().filter_map(state).collect()
}

fn is_frozen(tree: &dyn Tree) -> bool {
    let states = states(tree);
    !states.is_empty() && states.iter().all(|state| *state == 'T')
}

/// One that is not yet `sleep` is still on its way: `setsid`, or a copy of the shell.
fn sleepers(tree: &dyn Tree) -> usize {
    let is_sleep =
        |pid: &&u32| fs::read_to_string(format!("/proc/{pid}/comm")).is_ok_and(|name| name == "sleep\n");
    tree.process_ids().iter().filter(is_sleep).count()
}

/// A shell whose sandbox lives in a session, so a group, of its own.
const WITH_A_SANDBOX: &str = "setsid sleep 60 & sleep 60";

// spec 05 R23
#[test]
fn freezing_reaches_what_left_the_group() {
    let game = start(WITH_A_SANDBOX, "freeze");
    wait_until("the sandbox starts", || sleepers(&*game.0) == 2);
    game.0.suspend().unwrap();
    wait_until("all is frozen", || is_frozen(&*game.0));
    game.0.resume().unwrap();
    wait_until("nothing is frozen", || !states(&*game.0).contains(&'T'));
    assert!(game.0.is_alive().unwrap());
}

// spec 05 R27
#[test]
fn a_frozen_game_ends_with_all_it_started() {
    let game = start(WITH_A_SANDBOX, "end");
    wait_until("the sandbox starts", || sleepers(&*game.0) == 2);
    let pids = game.0.process_ids();
    game.0.suspend().unwrap();
    game.0.terminate().unwrap();
    wait_until("all have ended", || {
        pids.iter().all(|pid| row(i32::try_from(*pid).unwrap()).is_none_or(|row| row.is_zombie))
    });
    assert!(!game.0.is_alive().unwrap());
}

#[test]
fn a_game_that_was_started_and_left_behind_is_still_the_game() {
    let game = start("sleep 60 & exit 0", "left");
    wait_until("the first process leaves", || game.0.process_ids().len() == 1);
    assert!(game.0.is_alive().unwrap());
    // And a restarted server finds it.
    let again = LinuxProcesses.reopen(&game.0.saved(), &[]).unwrap();
    assert_eq!(again.process_ids(), game.0.process_ids());
}

#[test]
fn a_game_that_ends_is_seen_to_have_ended() {
    let game = start("exit 0", "ends");
    wait_until("it ends", || !game.0.is_alive().unwrap());
    assert_eq!(game.0.ask_to_close(CloseHint::EndSignal), Ok(false));
    assert!(LinuxProcesses.reopen(&game.0.saved(), &[]).is_none());
}

// spec 05 R28
#[test]
fn a_game_asked_to_leave_may_write_its_save() {
    let folder = TempDir::new().unwrap();
    let save = folder.path().join("save");
    let script = format!(
        "trap 'echo saved > {}; exit 0' TERM; echo > {0}.ready; while :; do sleep 0.01; done",
        save.display()
    );
    let game = start(&script, "asked");
    wait_until("it is ready", || folder.path().join("save.ready").exists());
    assert_eq!(game.0.ask_to_close(CloseHint::EndSignal), Ok(true));
    wait_until("it leaves", || !game.0.is_alive().unwrap());
    assert_eq!(fs::read_to_string(save).unwrap(), "saved\n");
}

// spec 05 R35 R36
#[test]
fn only_the_same_processes_are_found_again() {
    let game = start("sleep 60", "same");
    let saved = game.0.saved();
    assert!(LinuxProcesses.reopen(&saved, &[]).is_some());
    let not = |change: &dyn Fn(&mut SavedTree)| {
        let mut other = saved.clone();
        change(&mut other);
        LinuxProcesses.reopen(&other, &[]).is_none()
    };
    assert!(not(&|tree| tree.boot_id = "another boot".into()));
    assert!(not(&|tree| tree.boot_id.clear()));
    assert!(not(&|tree| tree.leader_start = "1".into()));
    // A row of an edition that did not write who it was.
    assert!(not(&|tree| tree.leader_start.clear()));
    assert!(not(&|tree| tree.pgid = Some(1)));
}

// spec 05 R35
#[test]
fn a_game_is_found_by_its_name_when_nothing_else_was_written() {
    let name = r"Local\GameCore-0123456789abcdef0123456789abcdef";
    let game = start("sleep 60 & exit 0", name);
    let intent = SavedTree { job: Some(name.into()), ..SavedTree::default() };
    wait_until("it is found", || LinuxProcesses.reopen(&intent, &[]).is_some());
    let found = LinuxProcesses.reopen(&intent, &[]).unwrap();
    assert_eq!(found.saved().pgid, game.0.saved().pgid);
    let other = SavedTree { job: Some("another".into()), ..SavedTree::default() };
    assert!(LinuxProcesses.reopen(&other, &[]).is_none());
}

#[test]
fn a_program_that_cannot_start_says_why() {
    let folder = TempDir::new().unwrap();
    let plain = folder.path().join("not-a-program");
    fs::write(&plain, "text").unwrap();
    let why = |program: &Path| {
        LinuxProcesses.spawn(Launch { program: program.into(), ..shell("", "no") }).err().unwrap()
    };
    assert_eq!(why(&folder.path().join("missing")), SpawnError::NotFound);
    assert_eq!(why(&plain), SpawnError::NotExecutable);
}

#[test]
fn the_words_of_a_game_go_to_its_log() {
    let folder = TempDir::new().unwrap();
    let path = folder.path().join("game.log");
    let log = fs::File::options().create(true).append(true).open(&path).unwrap();
    let launch = Launch { log: Some(log), ..shell("echo out; echo err >&2", "log") };
    let game = Game(LinuxProcesses.spawn(launch).unwrap());
    wait_until("it ends", || !game.0.is_alive().unwrap());
    assert_eq!(fs::read_to_string(path).unwrap(), "out\nerr\n");
}

// spec 05 R31
#[test]
fn the_flatpak_app_is_read_in_three_shapes_of_command() {
    let id = |program: &str, args: &[&str]| {
        let args: Vec<OsString> = args.iter().map(Into::into).collect();
        flatpak_app(Path::new(program), &args).unwrap_or_default()
    };
    assert_eq!(id("flatpak", &["run", "--nosocket=wayland", "org.game.Emu", "x.iso"]), "org.game.Emu");
    assert_eq!(id("/usr/bin/flatpak", &["run", "org.game.Emu"]), "org.game.Emu");
    assert_eq!(id("python3", &["session.py", "--app-id", "net.shop.App"]), "net.shop.App");
    assert_eq!(id("python3", &["players.py", "--", "flatpak", "run", "-u", "net.ds.Emu"]), "net.ds.Emu");
    assert_eq!(id("retroarch", &["-L", "core.so", "run.zip"]), "");
}

#[test]
fn the_memory_of_this_pc_is_read() {
    assert!(LinuxProcesses.installed_memory().unwrap() > 1 << 28);
}

#[test]
fn a_helper_that_refuses_does_not_keep_the_game_from_ending() {
    let (inner, mut done, mut asked) = (BTreeSet::from([20, 30, 40]), BTreeSet::new(), Vec::new());
    let answer = |group| match group {
        20 => Err(Errno::PERM),
        30 => Err(Errno::SRCH),
        _ => Ok(()),
    };
    let ended = signal_groups(&inner, 10, &mut done, |group| {
        asked.push(group);
        answer(group)
    });
    assert_eq!((ended, asked), (Ok(()), vec![20, 30, 40, 10]));
    assert_eq!(done, BTreeSet::from([10, 40]));
    assert_eq!(signal_groups(&inner, 10, &mut BTreeSet::new(), |_| Err(Errno::PERM)), Err(Errno::PERM));
}

/// The soft and the hard limit of a program for real time.
fn real_time(tree: &dyn Tree) -> Vec<String> {
    let pid = tree.process_ids()[0];
    let limits = fs::read_to_string(format!("/proc/{pid}/limits")).unwrap();
    let line = limits.lines().find_map(|line| line.strip_prefix("Max realtime priority")).unwrap();
    line.split_whitespace().take(2).map(str::to_owned).collect()
}

// The voices of a call broke up behind a game busy on every core.
#[test]
fn a_call_may_ask_for_real_time_and_a_game_may_not() {
    assert_eq!(real_time(&*start("sleep 60", "game").0), ["0", "0"]);
    let call = Game(LinuxProcesses.spawn(Launch { is_call: true, ..shell("sleep 60", "call") }).unwrap());
    // Nothing on most PCs, where the unit of the server gives it.
    let most = getrlimit(Resource::Rtprio).maximum.map_or("unlimited".to_owned(), |most| most.to_string());
    assert_eq!(real_time(&*call.0), [most.clone(), most]);
}

#[test]
fn a_program_is_named_to_the_sound_system() {
    let folder = tempfile::tempdir().unwrap();
    let said = folder.path().join("said");
    let script = format!("echo \"$PULSE_PROP\" > {0}.new; mv {0}.new {0}", said.display());
    let _game =
        Game(LinuxProcesses.spawn(Launch { sound_id: Some("nes".into()), ..shell(&script, "s") }).unwrap());
    wait_until("it says its name", || said.exists());
    assert_eq!(fs::read_to_string(said).unwrap(), "application.id=gamecore.nes\n");
}
