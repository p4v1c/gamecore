use std::{fs, path::Path, thread};

use platform::Os;
use serde_json::{Value, json};
use ureq::Agent;

use super::*;
use crate::{
    fake::{FakeStep, FakeSystem},
    release,
};

/// A wizard that is served, and whoever opened its window.
struct Window {
    fake: Arc<FakeSystem>,
    folder: tempfile::TempDir,
    served: thread::JoinHandle<Result<()>>,
    agent: Agent,
    /// `http://127.0.0.1:<port>`
    site: String,
    token: String,
    cookie: String,
}

fn window(prepare: impl FnOnce(&FakeSystem, &Path)) -> Window {
    let folder = tempfile::tempdir().unwrap();
    let fake = Arc::new(FakeSystem::new(folder.path(), Os::Linux));
    fake.behave(|pc| {
        pc.answers = vec![(
            "emu list".to_owned(),
            json!([{"id": "pcsx2", "kind": "emulator", "label": "PCSX2"},
                {"id": "gone", "kind": "emulator", "label": "Gone", "offered": false}])
            .to_string(),
        )];
    });
    prepare(&fake, folder.path());
    let system: Arc<dyn SystemSetup> = fake.clone();
    system.prepare_state_dir().unwrap();
    let release = folder.path().join("release");
    release::tests::write(&release, Os::Linux, "v2.0.0");
    let installed =
        Settings::installed(&Record::open(&system.state_dir()).unwrap(), &system.facts()).unwrap();
    let work = system.state_dir().join("wizard");
    // The addons repository, as if it had been fetched.
    fs::create_dir_all(work.join("addons/addons/rom-manager")).unwrap();
    fs::write(work.join("addons/addons/rom-manager/addon.json"), r#"{"label": "ROMs", "default": true}"#)
        .unwrap();
    let wizard = Arc::new(Wizard::new(system, release.clone(), Some(release), work, installed.as_ref()));
    let served = thread::spawn(move || server::serve(&wizard));
    let address = loop {
        let asked = fake.asked();
        if let Some(address) = asked.iter().find_map(|line| line.strip_prefix("open ")) {
            break address.to_owned();
        }
        thread::sleep(Duration::from_millis(20));
    };
    let (site, token) = address.split_once("/?token=").unwrap();
    let agent =
        Agent::config_builder().http_status_as_error(false).max_redirects(0).proxy(None).build().into();
    let mut window = Window {
        fake,
        folder,
        served,
        agent,
        site: site.to_owned(),
        token: token.to_owned(),
        cookie: String::new(),
    };
    window.cookie = window.enter().unwrap();
    window
}

impl Window {
    /// Uses the token. The cookie, when it is given one.
    fn enter(&self) -> Option<String> {
        let answer = self.agent.get(format!("{}/?token={}", self.site, self.token)).call().unwrap();
        let cookie = answer.headers().get("set-cookie")?.to_str().unwrap().to_owned();
        assert!(cookie.contains("HttpOnly; SameSite=Strict"));
        Some(cookie.split(';').next().unwrap().to_owned())
    }

    fn get(&self, path: &str) -> Value {
        let asked = self.agent.get(format!("{}/api/{path}", self.site)).header("cookie", &self.cookie);
        asked.call().unwrap().body_mut().read_json().unwrap()
    }

    /// The status and the answer.
    fn post(&self, path: &str, body: &Value) -> (u16, Value) {
        let asked = self.agent.post(format!("{}/api/{path}", self.site));
        let asked = asked.header("cookie", &self.cookie).header("origin", &self.site);
        let mut answer = asked.send_json(body).unwrap();
        (answer.status().as_u16(), answer.body_mut().read_json().unwrap_or_default())
    }

    fn answers(&self) -> Value {
        json!({
            "given": {"MODE": "minimal", "ADDONS": "none", "MEDIA_INDEX": "0", "SS_PASSWORD": "a hidden key",
                "WEB_PORT": self.fake.port().to_string()},
            "web_password": "a hidden word",
            "logon_password": "a hidden word",
        })
    }

    fn until_the_end(&self) -> Value {
        loop {
            let progress = self.get("progress?seen=0");
            if progress["is_running"] == false {
                return progress;
            }
            thread::sleep(Duration::from_millis(50));
        }
    }

    fn leave(self) -> (Arc<FakeSystem>, tempfile::TempDir) {
        assert_eq!(self.post("quit", &json!({"is_sure": true})).0, 200);
        self.served.join().unwrap().unwrap();
        (self.fake, self.folder)
    }
}

/// Every file under this folder, with what it holds.
fn files_of(folder: &Path) -> Vec<(PathBuf, String)> {
    let mut found = Vec::new();
    for entry in fs::read_dir(folder).unwrap().flatten() {
        if entry.path().is_dir() {
            found.extend(files_of(&entry.path()));
        } else {
            found
                .push((entry.path(), String::from_utf8_lossy(&fs::read(entry.path()).unwrap()).into_owned()));
        }
    }
    found
}

#[test]
fn nothing_answers_without_the_cookie_and_the_token_is_good_once() {
    let window = window(|_, _| {});
    assert_eq!(window.enter(), None);
    let status = |change: fn(
        ureq::RequestBuilder<ureq::typestate::WithBody>,
        &str,
    ) -> ureq::RequestBuilder<ureq::typestate::WithBody>,
                  cookie: &str| {
        let asked = window.agent.post(format!("{}/api/quit", window.site)).header("cookie", cookie);
        change(asked, &window.site).send_json(json!({"is_sure": true})).unwrap().status().as_u16()
    };
    let ours = |asked: ureq::RequestBuilder<_>, site: &str| asked.header("origin", site);
    assert_eq!(status(ours, ""), 403);
    assert_eq!(status(ours, "gamecore_setup=0"), 403);
    assert_eq!(status(|asked, _| asked, &window.cookie), 403);
    assert_eq!(status(|asked, _| asked.header("origin", "http://evil.example"), &window.cookie), 403);
    // A name that a web site made lead here.
    assert_eq!(
        status(|asked, site| asked.header("origin", site).header("host", "evil.example"), &window.cookie),
        403
    );
    for page in ["", "wizard.js", "pages.js", "pad.js", "keyboard.js", "style.css", "font.woff2", "logo.png"]
    {
        let asked = |cookie: &str| {
            let asked = window.agent.get(format!("{}/{page}", window.site)).header("cookie", cookie);
            asked.call().unwrap().status().as_u16()
        };
        assert_eq!((asked(&window.cookie), asked("")), (200, 403), "{page}");
    }
    window.leave();
}

// spec 11 R113
#[test]
fn an_install_from_the_pages_leaves_no_password_in_a_file() {
    let window = window(|_, _| {});
    let pc = window.get("pc");
    assert_eq!(pc["packs"], json!([{"id": "pcsx2", "kind": "emulator", "label": "PCSX2"}]));
    assert_eq!((&pc["version"], &pc["is_again"]), (&json!("v2.0.0"), &json!(false)));
    assert_eq!(window.get("addons")["addons"][0]["name"], "rom-manager");
    assert_eq!(window.post("check", &window.answers()).1, json!({}));
    assert_eq!(window.post("install", &window.answers()).0, 200);
    let end = window.until_the_end();
    assert_eq!((&end["outcome"], &end["percent"]), (&json!("complete"), &json!(100)), "{end}");
    // Nobody asked for the addon that takes the games.
    assert_eq!(end["address"], Value::Null);
    assert_eq!(release::version_in(&window.fake.root()).unwrap().as_deref(), Some("v2.0.0"));
    let (_fake, folder) = window.leave();
    for (path, text) in files_of(folder.path()) {
        // Our own program, which holds this test.
        let is_us = path.ends_with("update/gamecore-setup");
        assert!(is_us || !text.contains("a hidden"), "{}", path.display());
    }
}

// spec 11 R113
#[test]
fn a_second_run_starts_from_the_choices_of_the_first() {
    let window = window(|fake, folder| {
        fake.prepare_state_dir().unwrap();
        let mut record = Record::open(&fake.state_dir()).unwrap();
        let kept = json!({"CodeRoot": fake.root(), "DataRoot": folder.join("games"), "ConsoleUser": "player",
            "ConsoleMode": "1", "Kiosk": "0", "Port": "9001", "ADDONS": "save-manager"});
        record.set_settings(kept.as_object().unwrap().clone()).unwrap();
        fs::create_dir_all(folder.join("games/config")).unwrap();
        fs::write(folder.join("games/config/auth.json"), "{}").unwrap();
    });
    let pc = window.get("pc");
    let proposed = &pc["proposed"];
    assert_eq!((&proposed["WEB_PORT"], &proposed["ADDONS"]), (&json!("9001"), &json!("save-manager")));
    assert_eq!(
        (&pc["is_again"], &pc["was_console"], &pc["has_web_password"]),
        (&json!(true), &json!(true), &json!(true))
    );
    // The present web password is enough.
    assert_eq!(window.post("check", &json!({"given": {}})).1, json!({}));
    window.leave();
}

#[test]
fn a_wrong_answer_is_said_before_anything_is_changed() {
    let window = window(|_, _| {});
    let mut answers = window.answers();
    answers["web_password"] = json!("");
    assert!(window.post("check", &answers).1["problem"].as_str().unwrap().contains("web password is needed"));
    answers = window.answers();
    answers["given"]["WEB_PORT"] = json!("0");
    assert!(window.post("check", &answers).1["problem"].as_str().unwrap().starts_with("WEB_PORT"));
    for (password, answer) in [("right", "good"), ("other", "wrong")] {
        let typed = json!({"player": "player", "password": password});
        assert_eq!(window.post("logon-password", &typed).1["answer"], answer);
    }
    // Asked again by the install itself: a page may be wrong.
    assert_eq!(window.post("install", &answers).0, 200);
    let end = window.until_the_end();
    assert_eq!(end["outcome"], "failed");
    assert!(end["problems"][0]["text"].as_str().unwrap().contains("WEB_PORT"));
    assert!(!window.fake.root().exists());
    window.leave();
}

#[test]
fn a_failure_is_shown_with_its_step_and_can_be_tried_again() {
    let window = window(|fake, folder| {
        let step = FakeStep { is_core: false, fails: true, ..FakeStep::new("extra", folder) };
        fake.behave(|pc| pc.steps = vec![step]);
    });
    window.post("install", &window.answers());
    let end = window.until_the_end();
    assert_eq!(end["outcome"], "without-an-extra", "{end}");
    assert_eq!(end["problems"], json!([{"step": "extra", "text": "extra: no luck"}]));
    window.fake.behave(|pc| pc.steps[0].fails = false);
    window.post("install", &window.answers());
    assert_eq!(window.until_the_end()["outcome"], "complete");
    // Asked with the number of lines of the try before.
    assert_ne!(window.get("progress?seen=9999")["log"], json!([]));
    window.leave();
}

// Found in a VM: GameCore came back over the last page, which says to restart and what was left out.
#[test]
fn a_gamecore_that_ran_starts_again_only_once_the_wizard_is_left() {
    let window = window(|fake, _| {
        fake.prepare_state_dir().unwrap();
        let mut record = Record::open(&fake.state_dir()).unwrap();
        let kept = json!({"CodeRoot": fake.root(), "DataRoot": fake.data(), "ConsoleUser": "player",
            "Port": fake.port().to_string()});
        record.set_settings(kept.as_object().unwrap().clone()).unwrap();
        release::tests::write(&fake.root(), Os::Linux, "v1.0.0");
        fake.start_all(&fake.root()).unwrap();
        fake.asked();
    });
    window.post("install", &window.answers());
    let end = window.until_the_end();
    assert_eq!(end["outcome"], "complete", "{end}");
    let started = |asked: Vec<String>| asked.iter().any(|line| line.starts_with("start "));
    let asked = window.fake.asked();
    assert!(asked.iter().any(|line| line.starts_with("stop ")) && !started(asked));
    let (fake, _folder) = window.leave();
    assert!(started(fake.asked()));
}

// spec 11 R115
#[test]
fn leaving_during_an_install_is_asked_first_and_stops_it() {
    let window = window(|_, _| {});
    // As if the engine were at work.
    assert_eq!(window.post("quit", &json!({"is_sure": false})).0, 200);
    window.served.join().unwrap().unwrap();

    let folder = tempfile::tempdir().unwrap();
    let fake = Arc::new(FakeSystem::new(folder.path(), Os::Linux));
    let wizard = Wizard::new(fake.clone(), PathBuf::new(), None, PathBuf::new(), None);
    held(&wizard.run).is_running = true;
    wizard.is_leaving.store(true, Ordering::SeqCst);
    let wizard = Arc::new(wizard);
    let engine = wizard.clone();
    let asked = fake.clone();
    let work = thread::spawn(move || {
        while !asked.asked().iter().any(|line| line == "stop the programs") {
            thread::sleep(Duration::from_millis(20));
        }
        held(&engine.run).is_running = false;
    });
    tokio::runtime::Runtime::new().unwrap().block_on(wizard.ended()).unwrap();
    work.join().unwrap();
}

#[test]
fn folders_are_found_without_typing() {
    let window = window(|_, folder| {
        for name in ["usb/Bios", "usb/.hidden", "usb/a"] {
            fs::create_dir_all(folder.join(name)).unwrap();
        }
        fs::write(folder.join("usb/file"), "").unwrap();
    });
    let usb = window.folder.path().join("usb");
    let found = window.get(&format!("folders?path={}", usb.display()));
    let names: Vec<_> = found["folders"].as_array().unwrap().iter().map(|one| one["name"].clone()).collect();
    assert_eq!((names, &found["parent"]), (vec![json!("a"), json!("Bios")], &json!(window.folder.path())));
    assert!(!window.get("folders?path=")["folders"].as_array().unwrap().is_empty());
    assert!(window.get(&format!("folders?path={}/none", usb.display()))["problem"].is_string());
    window.leave();
}
