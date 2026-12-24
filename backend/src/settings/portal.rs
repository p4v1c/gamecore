//! A network with a sign-in page: noticed, shown and opened. Spec 08 §1.12.
//!
//! The way every phone notices one: an address known to answer 204 answers something else. By plain HTTP,
//! which the network can put its own page in; HTTPS would only fail.

mod demo;
mod routes;
#[cfg(test)]
mod tests;

use std::{
    sync::{Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use axum::http::StatusCode;
use platform::{EnvChange, PROBE_HOST, PROBE_PATH, ProbeAnswer};
use serde::Serialize;

use crate::{
    App,
    foundation::{
        Event, GameKey, SystemId,
        errors::{Error, Result},
        paths::Paths,
        url::Url,
    },
    launch,
    packs::{LaunchPlan, PlanKind},
    server::Task,
};

pub use routes::routes;

/// More than the limits of the question itself; a name that no server resolves can take long.
const LIMIT: Duration = Duration::from_secs(12);
const STATE_PATH: &str = "/api/settings/wifi/portal";
const DEMO_PATH: &str = "/api/settings/wifi/portal/demo";
const SESSION: &str = "wifi-portal";
/// The shell of GameCore, under the name of each system.
const SHELL: [&str; 2] = ["shell/GameCore", "shell/GameCore.exe"];

#[derive(Default)]
pub struct State {
    demo: Mutex<Demo>,
}

/// Nobody has a hotel at home: the next probes find a sign-in page that this server gives.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Demo {
    #[default]
    None,
    Shown,
    /// The next probe is online, once.
    Accepted,
}

impl State {
    pub fn new(_paths: &Paths) -> Self {
        Self::default()
    }

    fn demo(&self) -> MutexGuard<'_, Demo> {
        self.demo.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

pub fn background() -> Vec<Task> {
    Vec::new()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Reach {
    Online,
    Portal,
    Offline,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Answer {
    pub state: Reach,
    /// Of the sign-in page, empty for the others.
    pub url: String,
}

impl Answer {
    fn without_page(state: Reach) -> Self {
        Self { state, url: String::new() }
    }
}

pub async fn probe(app: &App) -> Answer {
    {
        let mut demo = app.settings.portal.demo();
        match *demo {
            Demo::None => {}
            Demo::Shown => return Answer { state: Reach::Portal, url: local(app, DEMO_PATH) },
            Demo::Accepted => {
                *demo = Demo::None;
                return Answer::without_page(Reach::Online);
            }
        }
    }
    let wifi = app.machine.wifi.clone();
    match app.workers.run("the internet", LIMIT, move || wifi.probe_internet()).await {
        Ok(answer) => read(&answer),
        // No network is not a sign-in page.
        Err(error) => {
            log::info!("the internet does not answer: {}", error.words());
            Answer::without_page(Reach::Offline)
        }
    }
}

fn read(answer: &ProbeAnswer) -> Answer {
    if answer.status == 204 {
        return Answer::without_page(Reach::Online);
    }
    let asked = Url::new(format!("http://{PROBE_HOST}{PROBE_PATH}"));
    let page = answer.location.as_deref().filter(|_| (300..400).contains(&answer.status));
    // Any network can say anything: nothing but a web page is opened, and it is one argument.
    let page = page.map(|location| asked.join(location)).filter(is_web);
    Answer { state: Reach::Portal, url: page.unwrap_or(asked).reveal().to_owned() }
}

fn is_web(url: &Url) -> bool {
    let address = url.reveal();
    let scheme = address.split_once("://").map_or("", |(scheme, _)| scheme);
    let is_plain = !address.contains(|letter: char| letter.is_control() || letter.is_whitespace());
    ["http", "https"].iter().any(|web| scheme.eq_ignore_ascii_case(web)) && is_plain && !url.host().is_empty()
}

fn local(app: &App, path: &str) -> String {
    format!("http://127.0.0.1:{}{path}", app.config.port)
}

/// Probes, and tells the interface when a page stands in the way.
pub async fn announce(app: &App, ssid: &str) -> Answer {
    let answer = probe(app).await;
    if answer.state == Reach::Portal {
        app.events.send(&Event::WifiPortal { ssid: ssid.to_owned(), url: answer.url.clone() });
    }
    answer
}

/// Opens the page in GameCore's own browser: a tile the owner may not have cannot be what a hotel needs. Does
/// nothing without a page to open.
pub async fn open(app: &App) -> Result<Reach> {
    let answer = probe(app).await;
    if answer.state == Reach::Portal {
        launch::start(app, plan(app, &answer.url)?).await?;
    }
    Ok(answer.state)
}

fn plan(app: &App, url: &str) -> Result<LaunchPlan> {
    let root = &app.paths.roots().root;
    let program = SHELL.iter().map(|shell| root.join(shell)).find(|shell| shell.is_file());
    let program = program.ok_or_else(|| {
        Error::refused(
            StatusCode::FAILED_DEPENDENCY,
            "GameCore’s browser is missing from this install. Update GameCore.",
        )
    })?;
    let system_id = SystemId::parse(SESSION).ok_or_else(|| Error::not_found(SESSION))?;
    Ok(LaunchPlan {
        game: GameKey { game_key: SESSION.to_owned(), system_id },
        kind: PlanKind::App,
        label: "Wi-Fi sign-in".to_owned(),
        pack: None,
        rom: None,
        program,
        args: vec![
            // First, or Linux takes Wayland. Windows does not know it.
            "--ozone-platform=x11".into(),
            "--gamecore-browser".into(),
            // Where it asks whether we are online: it closes itself then.
            format!("--portal-check={}", local(app, STATE_PATH)).into(),
            // Last: Electron ends on Windows when anything follows an address.
            url.into(),
        ],
        env: EnvChange::default(),
        folder: None,
        // A page of a stranger does not get the rights of the server.
        as_user: true,
        fullscreen: None,
        port: None,
    })
}
