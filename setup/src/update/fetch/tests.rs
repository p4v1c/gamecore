use std::cell::RefCell;

use serde_json::json;

use super::{super::testing::*, *};
use crate::{download::tests::serve, fake::FakeSystem};

const NAME: &str = "gamecore-ota.tar.gz";

/// A release as GitHub shows it, with one thing changed.
struct Published {
    tag: &'static str,
    archive: Vec<u8>,
    sum: String,
    signature: String,
    digest: String,
    without: &'static str,
}

fn published(folder: &Path, version: &'static str) -> Published {
    let archive = archive_of(folder, Os::Linux, version);
    let sum = download::sha256(&archive).unwrap();
    let published = Published {
        tag: version,
        archive: fs::read(&archive).unwrap(),
        signature: fs::read_to_string(signature_of(&archive)).unwrap(),
        digest: format!("sha256:{sum}"),
        sum,
        without: "",
    };
    fs::remove_dir_all(folder.join("download")).unwrap();
    published
}

impl Published {
    /// Puts it online. The address of what GitHub says about it.
    fn online(&self) -> String {
        let files = serve(vec![
            (NAME, self.archive.clone()),
            ("gamecore-ota.tar.gz.sha256", format!("{}  {NAME}\n", self.sum).into_bytes()),
            ("gamecore-ota.tar.gz.sig", format!("{}\n", self.signature).into_bytes()),
        ]);
        let assets: Vec<_> =
            [NAME, "gamecore-ota.tar.gz.sha256", "gamecore-ota.tar.gz.sig", "gamecore-ota.zip"]
                .into_iter()
                .filter(|name| *name != self.without)
                .map(|name| {
                    json!({"name": name, "browser_download_url": format!("{files}/{name}"), "size": 1000,
                "digest": if name == NAME { Some(&self.digest) } else { None }})
                })
                .collect();
        let latest = json!({"tag_name": self.tag, "assets": assets}).to_string();
        format!("{}/latest", serve(vec![("latest", latest.into_bytes())]))
    }

    fn ask(&self, system: &FakeSystem, change: impl FnOnce(&mut Request)) -> (Result<bool>, String) {
        let mut request =
            Request { latest: self.online(), patience: Duration::from_millis(100), ..Request::default() };
        change(&mut request);
        let said = RefCell::new(String::new());
        let done = update(system, &request, &|line| *said.borrow_mut() += &format!("{line:?}\n"));
        (done, said.into_inner())
    }
}

fn handed(system: &FakeSystem) -> bool {
    system.asked().iter().any(|line| line.starts_with("hand over"))
}

// spec 11 R114
#[test]
fn an_installer_alone_fetches_a_whole_release_or_none() {
    let folder = tempfile::tempdir().unwrap();
    let system = FakeSystem::new(folder.path(), Os::Linux);
    let mut published = published(folder.path(), "v2.0.0");
    let work = folder.path().join("work");
    let ask = |published: &Published| unpacked(&system, &published.online(), &work, &|_| {});
    let tree = ask(&published).unwrap();
    assert_eq!(release::version_in(&tree).unwrap().as_deref(), Some("v2.0.0"));
    // The archive is not kept, and a second try begins with an empty folder.
    assert_eq!(fs::read_dir(&work).unwrap().count(), 1);
    fs::write(tree.join("left"), "").unwrap();
    assert!(!ask(&published).unwrap().join("left").exists());

    published.archive.push(0);
    assert!(ask(&published).unwrap_err().to_string().contains("does not match"));
    assert!(fs::read_dir(&work).unwrap().count() <= 1 && !tree.join("VERSION").exists());
    let refused = unpacked(&system, "http://127.0.0.1:1/latest", &work, &|_| {}).unwrap_err();
    assert!(refused.to_string().contains("connected to the internet"));
}

// spec 11 R88
#[test]
fn a_release_is_handed_over_only_with_its_two_sums_and_its_signature() {
    let folder = tempfile::tempdir().unwrap();
    let system = installed_pc(folder.path(), Layout::Apart, Os::Linux);
    let mut good = published(folder.path(), "v2.0.0");
    let other = "0".repeat(64);
    type Break = fn(&mut Published, &str);
    let faults: [(&str, Break); 7] = [
        ("cannot be checked", |it, _| it.without = "gamecore-ota.tar.gz.sha256"),
        ("cannot be checked", |it, _| it.without = "gamecore-ota.tar.gz.sig"),
        ("has no gamecore-ota.tar.gz", |it, _| it.without = NAME),
        ("disagree", |it, other| it.digest = format!("sha256:{other}")),
        ("is not one", |it, _| it.sum = "nothing".into()),
        ("is not GameCore's", |it, _| it.signature = "0".repeat(128)),
        ("does not match", |it, _| it.archive.push(0)),
    ];
    for (says, fault) in faults {
        let mut wrong = published(folder.path(), "v2.0.0");
        fault(&mut wrong, &other);
        let error = format!("{:#}", wrong.ask(&system, |_| {}).0.unwrap_err());
        assert!(error.contains(says), "{error}");
        assert!(!handed(&system), "{says}");
        assert!(!system.download_dir().join(NAME).exists(), "{says}");
    }
    // Without GitHub's own sum, which older answers did not have.
    good.digest = String::new();
    system.behave(|pc| pc.failing.push("hand over".into()));
    assert!(format!("{:#}", good.ask(&system, |_| {}).0.unwrap_err()).contains("refused by the fake PC"));
    assert!(handed(&system));
    assert_eq!(fs::read_dir(system.download_dir()).unwrap().count(), 0);
}

#[test]
fn nothing_newer_is_not_a_failure_and_the_same_one_can_be_forced() {
    let folder = tempfile::tempdir().unwrap();
    let system = installed_pc(folder.path(), Layout::Apart, Os::Linux);
    let same = published(folder.path(), "v1.0.0");
    let (done, said) = same.ask(&system, |_| {});
    assert!(!done.unwrap() && said.contains("up to date") && !handed(&system));
    system.behave(|pc| pc.failing.push("hand over".into()));
    assert!(same.ask(&system, |request| request.is_forced = true).0.is_err());
    assert!(handed(&system));
}

#[test]
fn a_game_that_goes_on_is_named_and_nothing_is_replaced() {
    let folder = tempfile::tempdir().unwrap();
    let system = installed_pc(folder.path(), Layout::Apart, Os::Linux);
    system.behave(|pc| pc.session = json!({"background": [{"game_key": "zelda.nes"}]}));
    system.start_again();
    let (done, said) = published(folder.path(), "v2.0.0").ask(&system, |_| {});
    assert!(done.unwrap_err().to_string().contains("zelda.nes is still running"));
    assert!(said.contains("Close it, and the update goes on") && !handed(&system));
}

// spec 11 R92, R93
#[test]
fn the_folder_to_replace_comes_from_the_record_and_from_nowhere_else() {
    let folder = tempfile::tempdir().unwrap();
    let system = reopen(folder.path(), Os::Linux);
    let release = published(folder.path(), "v2.0.0");
    assert!(release.ask(&system, |_| {}).0.unwrap_err().to_string().contains("does not say where"));
    let system = installed_pc(folder.path(), Layout::Apart, Os::Linux);
    fs::create_dir(system.root().join(".git")).unwrap();
    assert!(release.ask(&system, |_| {}).0.unwrap_err().to_string().contains("source checkout"));
}

// spec 11 R90
#[test]
fn a_full_disk_is_said_with_its_figures() {
    let folder = tempfile::tempdir().unwrap();
    need_room(folder.path(), 1).unwrap();
    let error = need_room(folder.path(), u64::MAX).unwrap_err().to_string();
    assert!(error.contains("not enough room") && error.contains("MB are free"), "{error}");
}

#[test]
fn the_first_half_says_what_the_second_says_and_ends_when_it_begins() {
    let folder = tempfile::tempdir().unwrap();
    let state = folder.path().join("state");
    fs::create_dir_all(super::super::folder(&state)).unwrap();
    fs::write(super::super::log_file(&state), "2026-12-23T10:00:00  of another day\n").unwrap();
    Last::write(&state, "v1.0.0", "v1.5.0", Ending::Failed, "of another day").unwrap();
    let said = RefCell::new(String::new());
    let say = |line: Said| *said.borrow_mut() += &format!("{line:?}\n");
    let log = |text: &str| {
        let mut file = fs::OpenOptions::new().append(true).open(super::super::log_file(&state)).unwrap();
        std::io::Write::write_all(&mut file, text.as_bytes()).unwrap();
    };
    follow(&state, &say, || {
        log("2026-12-24T10:00:00  Unpacking...\n2026-12-24T10:00:01  half a li");
        let mut plan = Plan::new(folder.path(), 1, "v2.0.0", ["bin".to_owned()].into(), true).unwrap();
        plan.phase = Phase::Swapping;
        plan.write(&state)
    })
    .unwrap();
    assert_eq!(said.borrow().as_str(), "Line(\"Unpacking...\")\n");
    fs::remove_file(Plan::path(&state)).unwrap();
    let ended = follow(&state, &say, || Last::write(&state, "v1.0.0", "v2.0.0", Ending::Failed, "no room"));
    assert_eq!(ended.unwrap_err().to_string(), "no room");
}

#[test]
fn an_update_that_was_cut_is_put_right_before_another() {
    let folder = tempfile::tempdir().unwrap();
    let system = installed_pc(folder.path(), Layout::Apart, Os::Linux);
    fs::create_dir_all(super::super::folder(&system.state_dir())).unwrap();
    let mut plan = Plan::new(&system.root(), 1, "v2.0.0", ["bin".to_owned()].into(), true).unwrap();
    plan.phase = Phase::Swapping;
    plan.write(&system.state_dir()).unwrap();
    let error = published(folder.path(), "v2.0.0").ask(&system, |_| {}).0.unwrap_err().to_string();
    assert!(error.contains("restart the PC"), "{error}");
}

// spec 11 R89
#[test]
fn an_archive_of_another_version_than_its_tag_is_not_handed_over() {
    let folder = tempfile::tempdir().unwrap();
    let system = installed_pc(folder.path(), Layout::Apart, Os::Linux);
    let mut wrong = published(folder.path(), "v1.0.0");
    wrong.tag = "v9.0.0";
    let error = format!("{:#}", wrong.ask(&system, |_| {}).0.unwrap_err());
    assert!(error.contains("says v1.0.0") && error.contains("v9.0.0"), "{error}");
    assert!(!handed(&system) && !system.download_dir().join(NAME).exists());
}

#[test]
fn a_log_begun_again_by_the_second_half_is_read_from_its_start() {
    let folder = tempfile::tempdir().unwrap();
    let state = folder.path().join("state");
    fs::create_dir_all(super::super::folder(&state)).unwrap();
    let log = super::super::log_file(&state);
    fs::write(&log, "2026  of another day\n".repeat(100)).unwrap();
    let said = RefCell::new(String::new());
    let say = |line: Said| *said.borrow_mut() += &format!("{line:?}\n");
    let _ = follow(&state, &say, || {
        fs::write(&log, "2026  Unpacking...\n")?;
        Last::write(&state, "v1.0.0", "v2.0.0", Ending::Failed, "no room")
    });
    assert_eq!(said.borrow().as_str(), "Line(\"Unpacking...\")\n");
}
