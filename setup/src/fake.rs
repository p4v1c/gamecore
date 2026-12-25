//! A PC in a temporary folder, for the tests: what the installer asks of a system is written down, and a
//! small server answers on the port as the installed version would.

mod server;
mod steps;

use std::{
    fs,
    net::TcpListener,
    path::{Path, PathBuf},
    process::Command,
    sync::{
        Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU32, Ordering},
    },
    time::Duration,
};

use anyhow::{Result, bail};
use platform::{Answer, Os};
use serde_json::{Value, json};

use crate::{
    release,
    secret::Secret,
    settings::{Facts, Settings},
    steps::Common,
    system::{Step, SystemSetup},
};
pub use steps::FakeStep;

/// What goes wrong, and what a program answers.
#[derive(Debug, Clone)]
pub struct Behaviour {
    /// Versions whose server never gets ready.
    pub sick: Vec<String>,
    /// Versions whose interface shows nothing.
    pub blind: Vec<String>,
    /// Asked for with one of these words in it, a program or a call fails.
    pub failing: Vec<String>,
    /// A word of the command line, and what the program then prints.
    pub answers: Vec<(String, String)>,
    pub is_open: bool,
    /// Whether the server ends when it is told to.
    pub stops: bool,
    /// Of `/api/games/session`.
    pub session: Value,
    /// Of `/api/power/close-games`.
    pub survivors: Value,
    /// The server is the Python edition for Linux: it closes the games on another route.
    pub is_former: bool,
    pub steps: Vec<FakeStep>,
    pub is_administrator: bool,
    pub defender_lock: Option<&'static str>,
    /// Folders that belong to another account than the player's, until they are given.
    pub of_another: Vec<PathBuf>,
    pub missing_account: Option<String>,
}

pub struct FakeSystem {
    os: Os,
    folder: PathBuf,
    port: u16,
    behaviour: Mutex<Behaviour>,
    asked: Mutex<Vec<String>>,
    server: Mutex<Option<server::FakeServer>>,
}

fn held<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Below the ports a system gives by itself, and never twice: one it had given was free again at once, and
/// the server of another test could take it.
fn free_port() -> u16 {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    loop {
        let number = std::process::id().wrapping_add(NEXT.fetch_add(1, Ordering::Relaxed)) % 10_000;
        let port = 20_000 + u16::try_from(number).unwrap_or(0);
        if TcpListener::bind(("127.0.0.1", port)).is_ok() {
            return port;
        }
    }
}

impl FakeSystem {
    /// `program/`, `data/` and `state/` in this folder.
    pub fn new(folder: &Path, os: Os) -> Self {
        Self {
            os,
            folder: folder.to_owned(),
            port: free_port(),
            behaviour: Mutex::new(Behaviour {
                sick: vec![],
                blind: vec![],
                failing: vec![],
                answers: vec![],
                is_open: true,
                stops: true,
                session: json!({}),
                survivors: json!([]),
                is_former: false,
                steps: vec![],
                is_administrator: false,
                defender_lock: None,
                of_another: vec![],
                missing_account: None,
            }),
            asked: Mutex::default(),
            server: Mutex::default(),
        }
    }

    /// The port the installed version was given.
    pub fn on_port(self, port: u16) -> Self {
        Self { port, ..self }
    }

    pub fn root(&self) -> PathBuf {
        self.folder.join("program")
    }

    pub fn data(&self) -> PathBuf {
        self.folder.join("data")
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn behave(&self, change: impl FnOnce(&mut Behaviour)) {
        change(&mut held(&self.behaviour));
    }

    /// Everything asked since the last time.
    pub fn asked(&self) -> Vec<String> {
        std::mem::take(&mut held(&self.asked))
    }

    /// The server alone, with what `behave` changed since.
    pub fn start_again(&self) {
        held(&self.server).take();
        let _ = self.start_all(&self.root());
    }

    fn note(&self, what: impl Into<String>) -> Result<()> {
        let what = what.into();
        let fails = held(&self.behaviour).failing.iter().any(|word| what.contains(word.as_str()));
        held(&self.asked).push(what.clone());
        if fails { bail!("{what}: refused by the fake PC") } else { Ok(()) }
    }

    fn version(&self) -> String {
        release::version_in(&self.root()).ok().flatten().unwrap_or_default()
    }
}

impl SystemSetup for FakeSystem {
    fn facts(&self) -> Facts {
        Facts { os: self.os, player: Some("player".to_owned()), root: self.root(), data: self.data() }
    }

    fn check_system(&self) -> Result<()> {
        self.note("check the system")
    }

    fn state_dir(&self) -> PathBuf {
        self.folder.join("state")
    }

    fn prepare_state_dir(&self) -> Result<()> {
        fs::create_dir_all(self.state_dir())?;
        self.note("prepare the state folder")
    }

    fn protect(&self, folder: &Path) -> Result<()> {
        self.note(format!("protect {}", folder.display()))
    }

    fn steps(&self, common: Common) -> Vec<Box<dyn Step>> {
        let mut steps = vec![
            common.program_files,
            common.data_folder,
            common.bios_folder,
            common.web_password,
            common.emulators,
            common.addons,
            common.media_index,
        ];
        for step in held(&self.behaviour).steps.clone() {
            steps.push(Box::new(step));
        }
        steps
    }

    fn is_open(&self) -> bool {
        held(&self.behaviour).is_open
    }

    fn stop_all(&self, _root: &Path) -> Result<()> {
        self.note(format!("stop {}", self.version()))?;
        if held(&self.behaviour).stops {
            held(&self.server).take();
        }
        Ok(())
    }

    fn start_all(&self, _root: &Path) -> Result<()> {
        let version = self.version();
        self.note(format!("start {version}"))?;
        let behaviour = held(&self.behaviour).clone();
        let started = server::FakeServer::start(self.port, version, behaviour)?;
        *held(&self.server) = Some(started);
        Ok(())
    }

    fn update_notice(&self, is_on: bool) {
        let _ = self.note(format!("notice {}", if is_on { "on" } else { "off" }));
    }

    fn interface_is_shown(&self) -> Option<bool> {
        Some(held(&self.server).is_some() && !held(&self.behaviour).blind.contains(&self.version()))
    }

    fn refresh(&self, _root: &Path) -> Result<()> {
        self.note(format!("refresh {}", self.version()))
    }

    fn guard(&self, is_on: bool) -> Result<()> {
        self.note(format!("guard {}", if is_on { "on" } else { "off" }))?;
        let mark = self.folder.join("guard");
        if is_on {
            fs::write(mark, "")?;
        } else if mark.exists() {
            fs::remove_file(mark)?;
        }
        Ok(())
    }

    fn hand_over(&self, archive: &Path) -> Result<()> {
        self.note(format!("hand over {}", archive.display()))
    }

    fn download_dir(&self) -> PathBuf {
        self.folder.join("download")
    }

    fn as_player(&self, _settings: &Settings, command: Command) -> Command {
        command
    }

    fn check_account(&self, settings: &Settings) -> Result<()> {
        let is_missing = held(&self.behaviour).missing_account.as_ref() == Some(&settings.player);
        if is_missing { bail!("no account named {}", settings.player) } else { Ok(()) }
    }

    fn give_to_player(&self, settings: &Settings, folder: &Path) -> Result<()> {
        self.check_account(settings)?;
        self.behave(|pc| pc.of_another.retain(|other| !other.starts_with(folder)));
        self.note(format!("give {}", folder.display()))
    }

    fn is_the_players(&self, _settings: &Settings, folder: &Path) -> bool {
        !held(&self.behaviour).of_another.iter().any(|other| other == folder)
    }

    fn open_player_services(&self, settings: &Settings) {
        let _ = self.note(format!("open the services of {}", settings.player));
    }

    fn leave(&self, root: &Path) -> Result<()> {
        self.note(format!(
            "leave {} ({})",
            root.display(),
            if root.join("bin").is_dir() { "whole" } else { "gone" }
        ))
    }

    fn addon_python(&self, _data: &Path, _refresh: bool) -> Result<Option<PathBuf>> {
        Ok((self.os == Os::Windows).then(|| self.folder.join("python.exe")))
    }

    fn addon_was_installed(&self, _data: &Path) -> Result<()> {
        self.note("an addon was installed")
    }

    fn is_administrator(&self) -> bool {
        held(&self.behaviour).is_administrator
    }

    fn open_wizard(&self, _release: &Path, address: &str) -> Result<()> {
        self.note(format!("open {address}"))
    }

    fn check_logon_password(&self, _player: &str, password: &Secret) -> Option<bool> {
        Some(password.reveal() == "right")
    }

    fn stop_programs(&self) {
        let _ = self.note("stop the programs");
        self.behave(|pc| pc.failing.push(String::new()));
    }

    fn defender_lock(&self) -> Option<&'static str> {
        held(&self.behaviour).defender_lock
    }

    fn open_defender(&self, page: &str) -> Result<()> {
        self.note(format!("open Windows Security: {page}"))
    }

    fn restart_pc(&self) -> Result<()> {
        self.note("restart the PC")
    }

    /// Runs nothing.
    fn run(&self, command: &mut Command, _limit: Duration, on_line: &mut dyn FnMut(&str)) -> Result<Answer> {
        let words = [command.get_program()].into_iter().chain(command.get_args());
        let line = words.map(|word| word.to_string_lossy().into_owned()).collect::<Vec<_>>().join(" ");
        let answers = held(&self.behaviour).answers.clone();
        let stdout = answers
            .iter()
            .find(|(word, _)| line.contains(word.as_str()))
            .map_or("", |(_, text)| text.as_str());
        let refused = self.note(line);
        for line in stdout.lines() {
            on_line(line);
        }
        let stderr = refused.as_ref().err().map(ToString::to_string).unwrap_or_default();
        Ok(Answer { code: Some(i32::from(refused.is_err())), stdout: stdout.to_owned(), stderr })
    }
}
