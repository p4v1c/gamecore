//! With stand-ins for the tools: shell scripts that write down how they were called.

use std::{fs, os::unix::fs::PermissionsExt, path::PathBuf};

use tempfile::TempDir;

use super::*;

// The folder of the stand-ins, for this test's thread: `command` is a plain function.
thread_local! { static TOOLS: std::cell::RefCell<PathBuf> = const { std::cell::RefCell::new(PathBuf::new()) } }

fn stand_in(program: &str) -> Command {
    TOOLS.with_borrow(|tools| Command::new(tools.join(program)))
}

struct Pc {
    folder: TempDir,
    packages: LinuxPackages,
}

impl Pc {
    /// `script` is the body of the tool `name`; `$*` is what it was asked.
    fn with(tools: &[(&str, &str)]) -> Self {
        let folder = tempfile::tempdir().unwrap();
        for (name, script) in tools {
            let path = folder.path().join(name);
            let log = folder.path().join("log");
            let text = format!("#!/bin/sh\necho \"{name} $*\" >> '{}'\n{script}\n", log.display());
            // Never open for writing in this process while another test starts a program: Linux would refuse
            // to run it.
            let made = Command::new("/bin/sh")
                .args(["-c", "printf %s \"$0\" > \"$1\"", &text])
                .arg(&path)
                .status()
                .unwrap();
            assert!(made.success());
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        }
        TOOLS.set(folder.path().to_owned());
        let packages = LinuxPackages {
            command: stand_in,
            silence_limit: Duration::from_secs(20),
            apps: Mutex::default(),
        };
        Self { folder, packages }
    }

    fn asked(&self) -> Vec<String> {
        let log = fs::read_to_string(self.folder.path().join("log")).unwrap_or_default();
        log.lines().map(str::to_owned).collect()
    }
}

fn flatpak(ids: &[&str], overrides: &[&str]) -> PackageSource {
    let own = |words: &[&str]| words.iter().map(|word| (*word).to_owned()).collect();
    PackageSource::Flatpak { app_ids: own(ids), overrides: own(overrides) }
}

const NOTHING_INSTALLED: &str = "exit 0";

// spec 07 R26
#[test]
fn a_dead_first_choice_falls_back_to_the_second() {
    let pc = Pc::with(&[(
        "flatpak",
        "case \"$*\" in *remote-info*org.dead) echo 'error: Nothing matches org.dead in remote flathub' >&2; exit 1;; esac",
    )]);
    let mut lines = Vec::new();
    let source = flatpak(&["org.dead", "org.alive"], &["--device=all"]);
    pc.packages.install(&source, &mut |line| lines.push(line.to_owned())).unwrap();
    let asked = pc.asked();
    assert!(
        asked.contains(&"flatpak install --user -y --noninteractive flathub org.alive".to_owned()),
        "{asked:?}"
    );
    assert_eq!(asked.last().unwrap(), "flatpak override --user --device=all org.alive");
}

// spec 07 R26
#[test]
fn a_lost_network_does_not_install_the_second_choice() {
    let pc = Pc::with(&[(
        "flatpak",
        "case \"$*\" in *remote-info*) echo 'error: Could not resolve host dl.flathub.org' >&2; exit 1;; esac",
    )]);
    let refused = pc.packages.install(&flatpak(&["org.a", "org.b"], &[]), &mut |_| {}).unwrap_err();
    assert!(refused.to_string().contains("resolve host"), "{refused}");
    assert!(!pc.asked().iter().any(|call| call.contains(" install ")));
}

// spec 07 R26
#[test]
fn the_choice_that_is_there_stays_and_the_only_one_is_not_asked_about() {
    let pc = Pc::with(&[("flatpak", "[ \"$1\" != list ] || printf 'org.b\\t2.1\\n'")]);
    let source = flatpak(&["org.a", "org.b"], &["--socket=x11"]);
    pc.packages.install(&source, &mut |_| {}).unwrap();
    assert_eq!(pc.asked().last().unwrap(), "flatpak override --user --socket=x11 org.b");
    assert_eq!(pc.asked().len(), 2);
    assert_eq!(pc.packages.version(&source).as_deref(), Some("2.1"));

    let pc = Pc::with(&[("flatpak", NOTHING_INSTALLED)]);
    pc.packages.install(&flatpak(&["org.a"], &[]), &mut |_| {}).unwrap();
    assert!(!pc.asked().iter().any(|call| call.contains("remote-info")));
}

// spec 07 R27
#[test]
fn a_list_that_failed_is_not_an_empty_one() {
    let pc =
        Pc::with(&[("flatpak", "exit 1"), ("pacman", "echo 'error: could not open database' >&2; exit 1")]);
    let source = flatpak(&["org.a"], &[]);
    assert_eq!(pc.packages.is_installed(&source), None);
    assert!(pc.packages.install(&source, &mut |_| {}).is_err());
    assert!(!pc.asked().iter().any(|call| call.contains(" install ")));
    let system = PackageSource::Pacman { pack: "nes".into(), packages: vec!["retroarch".into()] };
    assert_eq!(pc.packages.is_installed(&system), None);
}

// spec 07 R29
#[test]
fn a_sandbox_that_stays_closed_is_a_failure() {
    let pc = Pc::with(&[("flatpak", "[ \"$1\" != override ] || { echo 'error: bad option' >&2; exit 1; }")]);
    let refused = pc.packages.install(&flatpak(&["org.a"], &["--x"]), &mut |_| {}).unwrap_err();
    assert_eq!(refused.to_string(), "org.a: its sandbox could not be opened: error: bad option");
}

#[test]
fn packages_of_the_system_go_through_the_helper_by_the_name_of_the_pack() {
    let pc = Pc::with(&[
        ("sudo", "echo working; echo 'the end' >&2"),
        (
            "pacman",
            "echo 'retroarch 1.22.2-1'; echo \"error: package 'libretro-mesen' was not found\" >&2; exit 1",
        ),
    ]);
    let source = PackageSource::Pacman {
        pack: "nes".into(),
        packages: vec!["retroarch".into(), "libretro-mesen".into()],
    };
    assert_eq!(pc.packages.is_installed(&source), Some(false));
    assert_eq!(pc.packages.version(&source).as_deref(), Some("1.22.2-1"));
    let mut lines = Vec::new();
    pc.packages.install(&source, &mut |line| lines.push(line.to_owned())).unwrap();
    pc.packages.remove(&source, &mut |_| {}).unwrap();
    for (right, is_given) in
        [(PackRight::Usb, true), (PackRight::Usb, false), (PackRight::Host, true), (PackRight::Host, false)]
    {
        pc.packages.set_right("nes", right, is_given, &mut |_| {}).unwrap();
    }
    lines.sort();
    assert_eq!(lines, ["the end", "working"]);
    let asked: Vec<_> = pc.asked().into_iter().filter(|call| call.starts_with("sudo")).collect();
    let helper = "sudo -n /usr/lib/gamecore/gamecore-helper";
    assert_eq!(
        asked,
        [
            format!("{helper} install-packages nes"),
            format!("{helper} remove-packages nes"),
            format!("{helper} udev nes"),
            format!("{helper} remove-udev nes"),
            format!("{helper} host-access nes"),
            format!("{helper} remove-host-access nes"),
        ]
    );
}

// spec 07 R41
#[test]
fn a_tool_that_hangs_is_ended_with_its_children() {
    let folder = tempfile::tempdir().unwrap();
    let alive = folder.path().join("alive");
    let script = format!("echo start; (sleep 3; echo late > '{}') & sleep 30", alive.display());
    let start = Instant::now();
    let mut lines = Vec::new();
    let answer =
        stream(Command::new("/bin/sh").args(["-c", &script]), Duration::from_millis(100), &mut |line| {
            lines.push(line.to_owned())
        });
    assert_eq!((answer, lines), (Err(Error::TimedOut), vec!["start".to_owned()]));
    assert!(start.elapsed() < Duration::from_secs(3));
    thread::sleep(Duration::from_secs(4).saturating_sub(start.elapsed()));
    assert!(!alive.exists());
}

#[test]
fn a_progress_bar_gives_lines_and_a_failure_its_last_words() {
    let mut lines = Vec::new();
    let answer = stream(
        Command::new("/bin/sh").args(["-c", "printf '10 %%\\r20 %%\\n\\nno room'; exit 1"]),
        Duration::from_secs(20),
        &mut |line| lines.push(line.to_owned()),
    );
    assert_eq!(lines, ["10 %", "20 %", "no room"]);
    assert_eq!(answer, Err(Error::other("no room")));
}
