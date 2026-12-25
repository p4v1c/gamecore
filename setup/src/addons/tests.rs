use std::cell::RefCell;

use super::*;
use crate::{conf::Values, fake::FakeSystem};

struct Pc {
    folder: tempfile::TempDir,
    fake: FakeSystem,
}

fn pc(os: Os) -> Pc {
    let folder = tempfile::tempdir().unwrap();
    let fake = FakeSystem::new(folder.path(), os);
    fs::create_dir_all(fake.data().join("config")).unwrap();
    fs::create_dir_all(fake.root()).unwrap();
    Pc { folder, fake }
}

impl Pc {
    fn addon(&self, name: &str, manifest: &str) {
        let folder = self.repository().join("addons").join(name);
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("addon.json"), manifest).unwrap();
        let extension = if self.fake.facts().os == Os::Linux { "sh" } else { "ps1" };
        for hook in ["install", "uninstall"] {
            fs::write(folder.join(format!("{hook}.{extension}")), "").unwrap();
        }
    }

    fn repository(&self) -> PathBuf {
        self.fake.data().join("addons/_repo")
    }

    fn registry(&self) -> String {
        fs::read_to_string(self.fake.data().join("config/addons.json")).unwrap_or_default()
    }

    /// With this said to the player.
    fn run<T>(&self, does: impl FnOnce(&Addons) -> T) -> (T, String) {
        let said = RefCell::new(String::new());
        let say = |line: Said| *said.borrow_mut() += &format!("{line:?}\n");
        let (root, data) = (self.fake.root(), self.fake.data());
        let mut addons = Addons::at(&self.fake, &root, &data, "player".into(), "8765".into(), &say);
        addons.repository = repository::Repository::at(self.fake.facts().os, self.repository());
        let record = Record::open(self.folder.path()).unwrap();
        addons.settings = Settings::resolve(&Values::new(), &record, &self.fake.facts()).ok().map(|it| it.0);
        let done = does(&addons);
        drop(addons);
        (done, said.into_inner())
    }
}

const GOOD: &str = r#"{"name": "rom-manager", "label": "ROM Manager", "description": "d", "version": "1.2", "type": "web",
    "port": 8770, "api": 1, "service": "user", "secret": "not kept"}"#;

// spec 11 R106, R108
#[test]
fn an_addon_is_registered_after_its_hook_and_forgotten_after_the_other() {
    // The path of PowerShell is a full one on Windows only.
    for os in if cfg!(windows) { [Os::Windows] } else { [Os::Linux] } {
        let pc = pc(os);
        pc.addon("rom-manager", GOOD);
        pc.run(|addons| addons.install("rom-manager")).0.unwrap();
        let registry: Value = serde_json::from_str(&pc.registry()).unwrap();
        let entry = registry["rom-manager"].as_object().unwrap();
        let keys: Vec<_> = entry.keys().map(String::as_str).collect();
        assert_eq!(keys, ["description", "installed_at", "label", "port", "service", "type", "version"]);
        assert_eq!(entry["installed_at"].as_str().unwrap().len(), "2026-12-24T03:46:00".len());
        assert!(
            pc.registry().ends_with("}\n") && pc.registry().contains("\n  \"rom-manager\": {\n    \"desc")
        );
        assert!(pc.fake.data().join("addons/rom-manager").is_dir());
        let asked = pc.fake.asked();
        assert!(asked[0].contains(if os == Os::Linux { "/bin/bash" } else { "powershell.exe" }), "{asked:?}");

        pc.fake.behave(|behaviour| behaviour.failing.push("uninstall.".into()));
        assert!(pc.run(|addons| addons.remove("rom-manager")).0.is_err());
        assert!(pc.registry().contains("rom-manager"));
        pc.fake.behave(|behaviour| behaviour.failing.clear());
        pc.run(|addons| addons.remove("rom-manager")).0.unwrap();
        assert_eq!(pc.registry(), "{}\n");
    }
}

// spec 11 R108, R100
#[test]
#[cfg_attr(windows, ignore = "`/bin/bash` is a full path on Linux only")]
fn a_hook_that_fails_leaves_no_entry_and_nothing_in_the_program_folder() {
    let pc = pc(Os::Linux);
    pc.addon("rom-manager", GOOD);
    pc.fake.behave(|behaviour| behaviour.failing.push("install.sh".into()));
    let error = pc.run(|addons| addons.install("rom-manager")).0.unwrap_err();
    assert_eq!(error.to_string(), "rom-manager: install.sh failed (exit 1)");
    assert_eq!((pc.registry().as_str(), fs::read_dir(pc.fake.root()).unwrap().count()), ("", 0));
}

// spec 11 R106
#[test]
#[cfg_attr(windows, ignore = "`/bin/bash` is a full path on Linux only")]
fn an_addon_that_does_not_speak_this_api_is_refused_and_can_be_removed() {
    let pc = pc(Os::Linux);
    pc.addon("old", r#"{"name": "old"}"#);
    pc.addon("new", r#"{"name": "new", "api": 2}"#);
    let refusal = |name: &str| pc.run(|addons| addons.install(name)).0.unwrap_err().to_string();
    assert!(refusal("old").contains("'old' does not declare an api version"));
    assert!(refusal("new").contains("'new' speaks api 2"));
    assert!(refusal("none").contains("unknown addon 'none'"));
    assert!(refusal("../evil").contains("invalid addon name"));
    assert!(pc.fake.asked().is_empty());
    pc.run(|addons| addons.remove("old")).0.unwrap();
    assert!(pc.run(|addons| addons.remove("../evil")).0.is_err());
}

#[test]
fn a_system_service_needs_an_administrator() {
    let pc = pc(Os::Linux);
    pc.addon("deep", r#"{"name": "deep", "api": 1, "service": "system"}"#);
    assert!(
        pc.run(|addons| addons.install("deep")).0.unwrap_err().to_string().contains("as an administrator")
    );
}

#[test]
#[cfg_attr(windows, ignore = "`/bin/bash` is a full path on Linux only")]
fn a_hook_has_the_rights_of_the_player_unless_it_brings_a_system_service() {
    let pc = pc(Os::Linux);
    pc.fake.behave(|behaviour| behaviour.is_administrator = true);
    pc.addon("rom-manager", GOOD);
    pc.addon("deep", r#"{"name": "deep", "api": 1, "service": "system"}"#);
    let is_lent = |name: &str| {
        pc.run(|addons| addons.install(name)).0.unwrap();
        let own = pc.fake.data().join("addons").join(name);
        pc.fake.asked().contains(&format!("give {}", own.display()))
    };
    assert_eq!([is_lent("rom-manager"), is_lent("deep")], [true, false]);
}

// The hooks run as the player: a repository root had fetched refused them, and every addon was lost.
#[test]
#[cfg_attr(windows, ignore = "`/bin/bash` is a full path on Linux only")]
fn what_root_fetches_is_the_player_s_before_a_hook_runs() {
    let pc = pc(Os::Linux);
    pc.addon("rom-manager", GOOD);
    pc.run(|addons| addons.install("rom-manager")).0.unwrap();
    pc.fake.behave(|behaviour| behaviour.is_administrator = true);
    pc.fake.asked();
    let base = serve(
        &pc,
        &[("top/addons/rom-manager/addon.json", GOOD), ("top/addons/rom-manager/install.sh", "new")],
    );
    update(&pc, &format!("{base}/addons.tar.gz")).0.unwrap();
    let asked = pc.fake.asked();
    let at = |what: &str| asked.iter().position(|line| line.contains(what)).unwrap();
    let given = format!("give {}", pc.repository().display());
    assert!(at(&given) < at("/install.sh"), "{asked:?}");
    // Nobody is signed in on a PC reached over the network: the services of the player are started first.
    assert!(at("open the services of player") < at("/uninstall.sh"), "{asked:?}");
}

#[test]
fn a_registry_nobody_can_read_is_not_written_over() {
    let pc = pc(Os::Linux);
    pc.addon("rom-manager", GOOD);
    fs::write(pc.fake.data().join("config/addons.json"), "{ torn").unwrap();
    assert!(pc.run(|addons| addons.install("rom-manager")).0.is_err());
    assert_eq!(pc.registry(), "{ torn");
    let (list, said) = pc.run(|addons| addons.list());
    assert_eq!((list["available"].as_array().unwrap().len(), &list["installed"]), (1, &json!({})));
    assert!(said.contains("is broken"));
}

/// An archive as GitHub makes them, served on this PC.
fn serve(pc: &Pc, files: &[(&str, &str)]) -> String {
    let archive = pc.folder.path().join("served.tar.gz");
    crate::archive::tests::pack(&archive, files);
    crate::download::tests::serve(vec![("addons.tar.gz", fs::read(archive).unwrap())])
}

/// `update`, with the repository at this address.
fn update(pc: &Pc, address: &str) -> (Result<()>, String) {
    pc.run(|addons| {
        addons.update_from(&[], &|say| {
            addons.repository.replace(&|staging| addons.repository.download(address, staging, say), say)
        })
    })
}

// spec 11 R107
#[test]
#[cfg_attr(windows, ignore = "`/bin/bash` is a full path on Linux only")]
fn an_update_stops_every_addon_replaces_the_repository_and_starts_them_again() {
    let pc = pc(Os::Linux);
    pc.addon("rom-manager", GOOD);
    pc.addon("gone", r#"{"name": "gone", "api": 1}"#);
    for name in ["rom-manager", "gone"] {
        pc.run(|addons| addons.install(name)).0.unwrap();
    }
    pc.fake.asked();
    let newer = GOOD.replace("1.2", "1.3");
    let base = serve(
        &pc,
        &[("top/addons/rom-manager/addon.json", &newer), ("top/addons/rom-manager/install.sh", "new")],
    );
    let (done, said) = update(&pc, &format!("{base}/addons.tar.gz"));
    done.unwrap();
    assert!(said.contains("'gone' is not in the repository any more"), "{said}");
    assert!(pc.registry().contains("1.3"));
    assert!(!pc.repository().join("addons/gone").exists() && !pc.repository().join(".update").exists());
    let hooks: Vec<_> =
        pc.fake.asked().iter().filter_map(|line| line.rsplit_once('/')?.1.to_owned().into()).collect();
    assert_eq!(hooks, ["uninstall.sh", "uninstall.sh", "install.sh"]);
}

// spec 11 R107
#[test]
#[cfg_attr(windows, ignore = "`/bin/bash` is a full path on Linux only")]
fn a_repository_that_cannot_be_fetched_leaves_the_present_one_running() {
    let pc = pc(Os::Linux);
    pc.addon("rom-manager", GOOD);
    pc.run(|addons| addons.install("rom-manager")).0.unwrap();
    let base = serve(&pc, &[("top/readme", "no addons folder")]);
    for name in ["none.tar.gz", "addons.tar.gz"] {
        pc.fake.asked();
        let (done, said) = update(&pc, &format!("{base}/{name}"));
        assert!(done.is_err() && said.contains("starting the installed addons again"), "{said}");
        assert!(pc.repository().join("addons/rom-manager/addon.json").is_file());
        assert!(pc.fake.asked().iter().any(|line| line.ends_with("rom-manager/install.sh")));
    }
}

#[test]
#[cfg_attr(windows, ignore = "`/bin/bash` is a full path on Linux only")]
fn the_list_is_for_a_program_or_for_a_person() {
    let pc = pc(Os::Linux);
    pc.addon("rom-manager", GOOD);
    pc.addon("_template", GOOD);
    pc.addon("broken", "{");
    pc.run(|addons| addons.install("rom-manager")).0.unwrap();
    pc.addon("rom-manager", &GOOD.replace("1.2", "1.3"));
    let (list, said) = pc.run(|addons| addons.list());
    assert_eq!(list["available"].as_array().unwrap().len(), 1);
    assert!(said.contains("broken"));
    assert!(as_text(&list).contains("installed (update: 1.2 to 1.3) rom-manager"));
}

#[test]
fn a_repository_cut_in_the_middle_of_its_swap_comes_back_without_a_network() {
    let pc = pc(Os::Linux);
    pc.addon("rom-manager", GOOD);
    let kept = pc.repository().join(".update/previous");
    fs::create_dir_all(&kept).unwrap();
    fs::rename(pc.repository().join("addons"), kept.join("addons")).unwrap();
    let nowhere = "http://127.0.0.1:1/a.tar.gz";
    let (done, _) = pc.run(|addons| {
        let repository = &addons.repository;
        repository.replace(&|staging| repository.download(nowhere, staging, &|_| {}), &|_| {})
    });
    assert!(done.is_err());
    assert!(pc.repository().join("addons/rom-manager/addon.json").is_file());
    // And before the network is asked at all.
    fs::create_dir_all(&kept).unwrap();
    fs::rename(pc.repository().join("addons"), kept.join("addons")).unwrap();
    assert!(pc.run(|addons| addons.repository.is_there()).0.unwrap());
    assert!(pc.repository().join("addons/rom-manager/addon.json").is_file());
}
