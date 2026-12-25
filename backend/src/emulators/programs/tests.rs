//! Without the internet: `Pretended` is upstream, a zip per address.

use platform::Os;
use serde_json::{Value, json};

use super::*;
use crate::{
    emulators::archive::tests::{programs_zip, zip_of},
    server::testing::TestServer,
};

const API: &str = "https://api.github.com/repos/org/emu/releases/latest";
const CORES: &str = "https://buildbot.libretro.com/nightly/windows/x86_64/latest/";

struct Pc {
    server: TestServer,
    said: Vec<String>,
}

type Files<'a> = &'a [(&'a str, &'a str)];

impl Pc {
    fn on(system: Os) -> Self {
        Self { server: TestServer::on(system), said: Vec::new() }
    }

    fn app(&self) -> &App {
        &self.server.app
    }

    fn folder(&self, name: &str) -> PathBuf {
        self.app().paths.emulators().join(name)
    }

    fn text(&self, name: &str) -> String {
        fs::read_to_string(self.folder(name)).unwrap()
    }

    /// The newest release of `org/emu`.
    fn publish(&self, version: &str, files: Files) {
        self.publish_as(version, zip_of(files), "zip");
    }

    fn publish_as(&self, version: &str, body: Vec<u8>, suffix: &str) {
        let url =
            format!("https://github.com/org/emu/releases/download/{version}/emu-{version}-win.{suffix}");
        let release = json!({"tag_name": version, "assets": [{"name": format!("emu-{version}-win.{suffix}"),
            "size": body.len(), "digest": null, "created_at": version, "browser_download_url": url}]});
        self.app().emulators.web.tell(API, vec![Ok(release.to_string().into())]);
        self.app().emulators.web.tell(&url, vec![Ok(body)]);
    }

    fn publish_core(&self, core: &str, date: &str, text: &str) {
        let index = format!("{date} {:08x} {core}_libretro.dll.zip\n", crc32fast::hash(text.as_bytes()));
        self.app().emulators.web.tell(&format!("{CORES}.index-extended"), vec![Ok(index.into())]);
        let body = zip_of(&[(&format!("{core}_libretro.dll"), text)]);
        self.app().emulators.web.tell(&format!("{CORES}{core}_libretro.dll.zip"), vec![Ok(body)]);
    }

    /// RetroArch as an install would leave it: its own archive is 200 MB and its hash is in the code.
    fn with_retroarch(&self) {
        let store = self.store();
        let staged = store.staging("retroarch");
        fs::create_dir_all(&staged).unwrap();
        fs::write(staged.join("retroarch.exe"), "ra").unwrap();
        let build = builds_retroarch(self.app());
        let origin = store::Origin { version: build.version, source_id: build.source_id, url: build.url };
        store.commit("retroarch", &staged, "retroarch", origin, &[]).unwrap();
    }

    fn store(&self) -> Store {
        Store::open(&self.app().paths.emulators()).unwrap()
    }

    fn install(&mut self, pack: &Pack) -> Result<Done> {
        let store = self.store();
        install(&self.server.app, &store, pack, &mut |line| self.said.push(line.to_owned()))
    }

    fn update(&mut self, pack: &Pack) -> Result<Done> {
        let store = self.store();
        update(&self.server.app, Some(&store), pack, &mut |line| self.said.push(line.to_owned()))
    }

    fn remove(&mut self, pack: &Pack, others: &[&Pack]) -> Result<Done> {
        remove(&self.server.app, &self.store(), pack, others, &mut |_| {})
    }

    /// The names of the files asked for since the last call.
    fn downloads(&self) -> Vec<String> {
        let asked = self.app().emulators.web.asked();
        let names = asked.iter().map(|url| url.rsplit('/').next().unwrap().to_owned());
        names.filter(|name| name.ends_with(".zip")).collect()
    }
}

fn builds_retroarch(app: &App) -> Build {
    crate::emulators::builds::retroarch().resolve(app).unwrap()
}

fn pack(system: Os, id: &str, install: Value) -> Pack {
    let json = json!({"id": id, "kind": "emulator", "label": id, "platform": "X", "color": "#00439c",
        "windows": true, "install": install});
    Pack::read(json, system).unwrap().unwrap()
}

fn emu(more: Value) -> Pack {
    let mut install = json!({"provider": "github", "repo": "org/emu", "asset": "emu-*-win.zip",
        "version": "latest", "dir": "emu", "entry": "emu.exe", "portable": "portable.txt"});
    install.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    pack(Os::Windows, "emu", install)
}

fn core_pack(id: &str, core: &str) -> Pack {
    pack(Os::Windows, id, json!({"provider": "retroarch", "core": core}))
}

fn done(answer: Result<Done>) -> (String, bool) {
    let done = answer.unwrap();
    (done.message, done.is_new)
}

fn state(pc: &Pc, pack: &Pack) -> ProgramState {
    Program::of(pc.app(), pack).unwrap().state(pc.app())
}

// ── one emulator ──

#[test]
fn an_install_puts_the_program_its_marker_and_its_receipt() {
    let mut pc = Pc::on(Os::Windows);
    pc.publish("1.0", &[("top/emu.exe", "1")]);
    let emu = emu(json!({}));
    assert_eq!(state(&pc, &emu), ProgramState::Missing);
    assert_eq!(done(pc.install(&emu)), ("emu 1.0 installed".into(), true));
    assert_eq!((pc.text("emu/emu.exe"), pc.text("emu/portable.txt")), ("1".into(), String::new()));
    assert_eq!(state(&pc, &emu), ProgramState::Installed);
    assert_eq!(Program::of(pc.app(), &emu).unwrap().version(pc.app()), "1.0");
    assert!(pc.said.contains(&"no published checksum for emu-1.0-win.zip".to_owned()));
    assert!(!store::is_unfinished(&pc.app().paths.emulators()));
}

#[test]
fn a_second_install_downloads_nothing_and_repairs_the_marker() {
    let mut pc = Pc::on(Os::Windows);
    let emu = emu(json!({"portable": "user/"}));
    pc.publish("1.0", &[("emu.exe", "1")]);
    pc.install(&emu).unwrap();
    fs::remove_dir(pc.folder("emu/user")).unwrap();
    pc.publish("2.0", &[("emu.exe", "2")]);
    assert_eq!(done(pc.install(&emu)), ("emu is already there".into(), false));
    assert!(pc.folder("emu/user").is_dir());
    assert_eq!(pc.downloads(), ["emu-1.0-win.zip"]);
}

// spec 07 R38
#[test]
fn an_install_puts_back_what_an_antivirus_took() {
    let mut pc = Pc::on(Os::Windows);
    let emu = emu(json!({}));
    pc.publish("1.0", &[("emu.exe", "1"), ("core.dll", "x")]);
    pc.install(&emu).unwrap();
    fs::remove_file(pc.folder("emu/core.dll")).unwrap();
    fs::write(pc.folder("emu/game.sav"), "mine").unwrap();
    let missing = Program::of(pc.app(), &emu).unwrap().missing_files(pc.app()).unwrap();
    assert_eq!(missing, [pc.folder("emu/core.dll")]);
    assert!(pc.install(&emu).unwrap().is_new);
    assert_eq!((pc.text("emu/core.dll"), pc.text("emu/game.sav")), ("x".into(), "mine".into()));
}

// spec 07 R38
#[test]
fn a_file_retroarch_deletes_by_itself_is_no_loss() {
    let mut pc = Pc::on(Os::Windows);
    let emu = emu(json!({}));
    pc.publish("1.0", &[("emu.exe", "1"), ("info/core_info.refresh", "x"), ("info/core.info", "x")]);
    pc.install(&emu).unwrap();
    fs::remove_file(pc.folder("emu/info/core_info.refresh")).unwrap();
    assert_eq!(done(pc.install(&emu)), ("emu is already there".into(), false));
    fs::remove_file(pc.folder("emu/info/core.info")).unwrap();
    assert!(pc.install(&emu).unwrap().is_new);
}

// spec 07 R33
#[test]
fn an_update_brings_the_newer_build_and_keeps_the_save() {
    let mut pc = Pc::on(Os::Windows);
    let emu = emu(json!({}));
    assert_eq!(done(pc.update(&emu)), ("emu is not installed".into(), false));
    pc.publish("1.0", &[("emu.exe", "1")]);
    pc.install(&emu).unwrap();
    assert_eq!(done(pc.update(&emu)), ("emu is up to date".into(), false));
    fs::write(pc.folder("emu/game.sav"), "mine").unwrap();

    pc.publish("2.0", &[("emu.exe", "2")]);
    let looked = update(pc.app(), None, &emu, &mut |_| {});
    assert_eq!(done(looked), ("emu 1.0 -> 2.0".into(), true));
    assert_eq!(pc.text("emu/emu.exe"), "1");

    assert_eq!(done(pc.update(&emu)), ("emu 1.0 -> 2.0".into(), true));
    assert_eq!((pc.text("emu/emu.exe"), pc.text("emu/game.sav")), ("2".into(), "mine".into()));
}

// spec 07 R37
#[test]
fn an_archive_without_the_program_leaves_the_old_version() {
    let mut pc = Pc::on(Os::Windows);
    let emu = emu(json!({}));
    pc.publish("1.0", &[("emu.exe", "1")]);
    pc.install(&emu).unwrap();
    pc.publish("2.0", &[("renamed.exe", "2")]);
    let refused = pc.update(&emu).unwrap_err().words();
    assert_eq!(refused, "emu.exe is not in emu-2.0-win.zip, or an antivirus removed it");
    assert_eq!(pc.text("emu/emu.exe"), "1");
}

// spec 07 R34
#[test]
fn a_start_after_a_power_cut_gives_the_old_version_back() {
    let mut pc = Pc::on(Os::Windows);
    let root = pc.app().paths.emulators();
    crate::emulators::recover(pc.app()).unwrap();
    assert!(!root.exists(), "nothing to repair, nothing made");
    pc.publish("1.0", &[("emu.exe", "1")]);
    pc.install(&emu(json!({}))).unwrap();
    // As a cut right after the first file was moved away leaves it.
    let kept = root.join(".prev/emu/files");
    fs::create_dir_all(&kept).unwrap();
    fs::rename(root.join("emu/emu.exe"), kept.join("emu.exe")).unwrap();
    let journal = json!({"dir": "emu", "moved": ["emu.exe"], "added": [],
        "receipt": store::read_receipt(&root, "emu").unwrap()});
    fs::write(root.join(".prev/emu/journal.json"), journal.to_string()).unwrap();

    crate::emulators::recover(pc.app()).unwrap();
    assert_eq!(pc.text("emu/emu.exe"), "1");
    assert!(!store::is_unfinished(&root));
}

#[test]
fn an_unplugged_disk_is_not_made_anew() {
    let pc = Pc::on(Os::Windows);
    fs::remove_dir_all(&pc.app().paths.roots().data).unwrap();
    assert!(Store::open(&pc.app().paths.emulators()).is_err());
    assert!(!pc.app().paths.roots().data.exists());
}

#[test]
fn a_failure_is_a_sentence() {
    let mut pc = Pc::on(Os::Windows);
    assert!(pc.install(&emu(json!({}))).unwrap_err().words().starts_with("could not reach github.com."));
    pc.publish("1.0", &[("emu.exe", "1")]);
    let refused = pc.install(&emu(json!({"runtimes": ["dotnet"]}))).unwrap_err().words();
    assert_eq!(refused, "unknown runtime dotnet");
    assert!(pc.downloads().is_empty(), "nothing is downloaded before what it needs is there");
    let stremio = pack(Os::Windows, "stremio", json!({"provider": "stremio"}));
    assert_eq!(pc.install(&stremio).unwrap_err().words(), "this version of GameCore cannot install it");
    let bare = pack(Os::Windows, "steam", Value::Null);
    assert!(!pc.install(&bare).unwrap().is_new && !pc.remove(&bare, &[]).unwrap().is_new);
    assert_eq!(state(&pc, &bare), ProgramState::NothingToInstall);
}

// ── RetroArch and its cores ──

// spec 07 R39
#[test]
fn the_second_console_of_retroarch_downloads_only_its_core() {
    let mut pc = Pc::on(Os::Windows);
    let (nes, dreamcast) = (core_pack("nes", "mesen"), core_pack("dreamcast", "flycast"));
    // Alone, RetroArch is asked for first, and nothing else when it fails.
    assert!(pc.install(&nes).is_err());
    let asked = pc.app().emulators.web.asked();
    assert!(asked.iter().all(|url| url.ends_with("/RetroArch.7z")), "{asked:?}");

    pc.with_retroarch();
    assert_eq!(state(&pc, &nes), ProgramState::Missing, "RetroArch without its core starts nothing");
    pc.publish_core("mesen", "2026-12-22", "dll");
    pc.install(&nes).unwrap();
    pc.publish_core("flycast", "2026-12-22", "dll");
    pc.install(&dreamcast).unwrap();
    assert_eq!(pc.downloads(), ["mesen_libretro.dll.zip", "flycast_libretro.dll.zip"]);
    assert_eq!(state(&pc, &nes), ProgramState::Installed);
}

#[test]
fn a_core_is_updated_when_its_crc_moved() {
    let mut pc = Pc::on(Os::Windows);
    let nes = core_pack("nes", "mesen");
    pc.with_retroarch();
    pc.publish_core("mesen", "2026-12-21", "dll");
    pc.install(&nes).unwrap();
    pc.publish_core("mesen", "2026-12-22", "dll"); // the same, built again
    assert!(!pc.update(&nes).unwrap().is_new);
    pc.publish_core("mesen", "2026-12-23", "newer");
    assert_eq!(done(pc.update(&nes)), ("mesen 2026-12-21 -> 2026-12-23".into(), true));
}

// spec 07 R30
#[test]
fn an_index_older_than_the_core_is_read_again() {
    let mut pc = Pc::on(Os::Windows);
    let nes = core_pack("nes", "mesen");
    pc.with_retroarch();
    pc.publish_core("mesen", "2026-12-22", "dll");
    let index = format!("{CORES}.index-extended");
    let old = "2026-12-21 00000000 mesen_libretro.dll.zip";
    let fresh = format!("2026-12-22 {:08x} mesen_libretro.dll.zip", crc32fast::hash(b"dll"));
    pc.app().emulators.web.tell(&index, vec![Ok(old.into()), Ok(fresh.into())]);
    assert_eq!(done(pc.install(&nes)), ("nes 2026-12-22 installed".into(), true));

    fs::remove_file(pc.folder("retroarch/cores/mesen_libretro.dll")).unwrap();
    pc.app().emulators.web.tell(&index, vec![Ok(old.into())]);
    assert_eq!(
        pc.install(&nes).unwrap_err().words(),
        "its publisher is renewing it: try again in a few hours"
    );
}

#[test]
fn what_another_console_runs_on_stays() {
    let mut pc = Pc::on(Os::Windows);
    let (nes, fds, dreamcast) =
        (core_pack("nes", "mesen"), core_pack("fds", "mesen"), core_pack("dreamcast", "flycast"));
    pc.with_retroarch();
    pc.publish_core("mesen", "1", "dll");
    pc.install(&nes).unwrap();
    pc.publish_core("flycast", "1", "dll");
    pc.install(&dreamcast).unwrap();

    assert_eq!(
        done(pc.remove(&nes, &[&fds, &dreamcast])),
        ("nes: other systems need its program".into(), false)
    );
    assert!(pc.remove(&fds, &[&dreamcast]).unwrap().is_new);
    assert!(!pc.folder("retroarch/cores/mesen_libretro.dll").exists());
    assert!(pc.folder("retroarch/retroarch.exe").is_file());
    assert!(pc.remove(&dreamcast, &[]).unwrap().is_new);
    assert!(!pc.folder("retroarch").exists());
}

// ── Linux ──

#[test]
fn an_appimage_has_a_receipt_as_an_archive_has() {
    let mut pc = Pc::on(Os::Linux);
    let duck = |dest| {
        pack(
            Os::Linux,
            "duckstation",
            json!({"provider": "github-asset", "repo": "org/emu", "asset": "emu-*-win.AppImage",
            "dest": dest, "magic": "ELF", "mode": "755"}),
        )
    };
    pc.publish_as("1.0", b"<html>".to_vec(), "AppImage");
    let refused = pc.install(&duck("duckstation/Duck.AppImage")).unwrap_err().words();
    assert_eq!(refused, "github.com sent something else than emu-1.0-win.AppImage");
    pc.publish_as("1.0", b"\x7fELF1".to_vec(), "AppImage");
    assert_eq!(done(pc.install(&duck("duckstation/Duck.AppImage"))).0, "duckstation 1.0 installed");
    assert_eq!(pc.text("duckstation/Duck.AppImage"), "\x7fELF1");
    pc.publish_as("2.0", b"\x7fELF2".to_vec(), "AppImage");
    assert_eq!(done(pc.update(&duck("duckstation/Duck.AppImage"))).0, "duckstation 1.0 -> 2.0");
    assert!(pc.install(&duck("Duck.AppImage")).unwrap_err().words().contains("no folder of its own"));
    assert!(pc.install(&duck("../x/Duck.AppImage")).is_err());
}

// spec 07 R30
#[test]
fn a_page_in_the_place_of_an_appimage_is_no_program() {
    let mut pc = Pc::on(Os::Linux);
    let duck = pack(
        Os::Linux,
        "duck",
        json!({"provider": "github-asset", "repo": "org/emu", "asset": "emu-*-win.AppImage",
            "dest": "duck/Duck.AppImage", "magic": "ELF", "mode": "755"}),
    );
    fs::create_dir_all(pc.folder("duck")).unwrap();
    fs::write(pc.folder("duck/Duck.AppImage"), "<html>").unwrap();
    assert_eq!(state(&pc, &duck), ProgramState::Missing);
    pc.publish_as("1.0", b"\x7fELF1".to_vec(), "AppImage");
    assert_eq!(done(pc.install(&duck)).0, "duck 1.0 installed");
    assert_eq!(
        (pc.text("duck/Duck.AppImage").as_str(), state(&pc, &duck)),
        ("\x7fELF1", ProgramState::Installed)
    );
}

/// An emulator starts helpers of its own.
#[test]
#[cfg_attr(windows, ignore = "The mark is a right of Unix, which Windows does not write")]
fn what_an_archive_marks_as_a_program_may_run() {
    let mut pc = Pc::on(Os::Linux);
    let emu = pack(
        Os::Linux,
        "emu",
        json!({"provider": "github-archive", "repo": "org/emu", "asset": "emu-*-win.zip", "dest": "emu",
            "entrypoint": "run.sh", "magic": "PK"}),
    );
    pc.publish_as("1.0", programs_zip(&[("run.sh", 0o644), ("bin/helper", 0o755), ("readme", 0o644)]), "zip");
    pc.install(&emu).unwrap();
    let mut calls = pc.server.pc().calls();
    calls.retain(|call| call.contains("allow running"));
    calls.sort();
    assert_eq!(calls, ["packages: allow running helper", "packages: allow running run.sh"]);
}

fn flatpak() -> Pack {
    pack(Os::Linux, "ppsspp", json!({"provider": "flatpak", "appIds": ["org.a", "org.b"]}))
}

// spec 07 R29, R43
#[test]
#[cfg_attr(windows, ignore = "A sandbox is told paths of Linux only")]
fn a_flatpak_gets_its_sandbox_each_time_and_is_ours_only_when_we_brought_it() {
    let mut pc = Pc::on(Os::Linux);
    assert_eq!(done(pc.install(&flatpak())), ("ppsspp 1.0 installed".into(), true));
    let roots = pc.app().paths.roots().clone();
    let calls = pc.server.pc().calls();
    for folder in [&roots.root, &roots.data] {
        assert!(calls.iter().any(|call| call.contains(&format!("--filesystem={}", folder.display()))));
    }
    let record = pc.folder(".receipts/flatpak.org.a.json");
    let written: Value = serde_json::from_slice(&fs::read(&record).unwrap()).unwrap();
    assert_eq!(written, json!({"schema": 1, "app_ids": ["org.a", "org.b"]}));
    assert_eq!(done(pc.install(&flatpak())), ("ppsspp is already there".into(), false));
    assert!(record.is_file(), "a second install does not make it the player's");
    assert!(pc.remove(&flatpak(), &[]).unwrap().is_new);
    assert!(!record.exists());

    // One the player had before is not on the list.
    let Program::System(source) = Program::of(pc.app(), &flatpak()).unwrap() else { panic!() };
    pc.app().machine.packages.install(&source, &mut |_| {}).unwrap();
    pc.install(&flatpak()).unwrap();
    assert!(!record.exists());
}

// spec 07 R43
#[test]
fn a_flatpak_that_failed_to_come_is_not_ours_later() {
    let mut pc = Pc::on(Os::Linux);
    pc.server.pc().refuse("installs", true);
    assert!(pc.install(&flatpak()).is_err());
    assert!(!pc.folder(".receipts/flatpak.org.a.json").exists());
}

#[test]
fn a_flatpak_is_not_said_to_be_updated_by_the_system() {
    let mut pc = Pc::on(Os::Linux);
    pc.install(&flatpak()).unwrap();
    let looked = update(pc.app(), None, &flatpak(), &mut |_| {});
    assert_eq!(done(looked).0, "ppsspp: Flatpak only tells its newest version when it updates");
    assert_eq!(done(pc.update(&flatpak())).0, "ppsspp is up to date");
}

// spec 07 R27
#[test]
fn a_system_that_cannot_say_is_not_an_empty_one() {
    let mut pc = Pc::on(Os::Linux);
    pc.server.pc().refuse("packages", true);
    assert_eq!(state(&pc, &flatpak()), ProgramState::Unknown);
    assert_eq!(pc.install(&flatpak()).unwrap_err().words(), "the system could not say what is installed");
}

#[test]
fn a_package_that_is_there_asks_nothing_of_root() {
    let mut pc = Pc::on(Os::Linux);
    let nes =
        pack(Os::Linux, "nes", json!({"provider": "pacman", "packages": ["retroarch", "libretro-mesen"]}));
    let fds = pack(Os::Linux, "fds", json!({"provider": "pacman", "packages": ["retroarch", "libretro-x"]}));
    assert!(pc.install(&nes).unwrap().is_new);
    let calls = pc.server.pc().calls().len();
    assert!(!pc.install(&nes).unwrap().is_new);
    assert_eq!(pc.server.pc().calls().len(), calls);
    assert_eq!(done(pc.update(&nes)), ("nes is updated with the system".into(), false));
    assert!(!pc.remove(&nes, &[&fds]).unwrap().is_new, "RetroArch is needed");
}
