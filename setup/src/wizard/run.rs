//! The install itself, followed by the last page.

use std::{sync::Arc, thread};

use anyhow::Result;
use platform::Os;
use serde::{Deserialize, Serialize};

use super::{Wizard, held};
use crate::{
    conf::Values,
    engine::{self, Outcome, Request},
    record::Record,
    secret::Secret,
    settings::{Choice, Settings},
    system::Said,
};

/// What the pages asked. Never shown in a log: it holds the passwords and the keys.
#[derive(Deserialize)]
pub struct Answers {
    /// As in `install.conf`.
    pub given: Values,
    #[serde(default)]
    web_password: Option<String>,
    /// An empty one is an answer: an account without a password.
    #[serde(default)]
    logon_password: Option<String>,
}

#[derive(Default)]
pub struct Run {
    pub is_running: bool,
    percent: u32,
    step: String,
    log: Vec<String>,
    problems: Vec<Problem>,
    /// `complete`, `without-an-extra` or `failed`.
    outcome: Option<&'static str>,
    address: Option<String>,
}

#[derive(Clone, Serialize)]
struct Problem {
    step: String,
    text: String,
}

#[derive(Serialize)]
pub struct Progress {
    is_running: bool,
    percent: u32,
    step: String,
    /// Those after the ones already seen.
    log: Vec<String>,
    seen: usize,
    problems: Vec<Problem>,
    outcome: Option<&'static str>,
    /// Where a phone of the home sends games.
    address: Option<String>,
}

impl Run {
    fn hear(&mut self, said: Said) {
        match said {
            Said::Progress { percent, label } => (self.percent, self.step) = (percent.min(100), label),
            Said::Line(text) => self.log.push(text),
            Said::Warning(text) => {
                self.log.push(format!("WARNING: {text}"));
                // Said again at the end: the first one knows its step.
                if !self.problems.iter().any(|problem| problem.text == text) {
                    self.problems.push(Problem { step: self.step.clone(), text });
                }
            }
        }
    }

    pub fn progress(&self, seen: usize) -> Progress {
        // More than there is: they were those of the try before.
        let seen = if seen > self.log.len() { 0 } else { seen };
        Progress {
            is_running: self.is_running,
            percent: self.percent,
            step: self.step.clone(),
            log: self.log.get(seen..).unwrap_or_default().to_vec(),
            seen: self.log.len(),
            problems: self.problems.clone(),
            outcome: self.outcome,
            address: self.address.clone(),
        }
    }
}

impl Wizard {
    /// What is wrong with the answers, in words for the player.
    pub fn check(&self, answers: &Answers) -> Result<Settings> {
        let record = Record::open(&self.system.state_dir())?;
        let (settings, _) = Settings::resolve(&answers.given, &record, &self.system.facts())?;
        if answers.web_password().is_none() && !settings.has_web_password() {
            anyhow::bail!(
                "A web password is needed: it protects your games and settings from the rest of your network."
            );
        }
        Ok(settings)
    }

    /// `false`: there is one already. Also tries again after a failure: only what differs is changed.
    pub fn install(self: &Arc<Self>, answers: Answers) -> bool {
        {
            let mut run = held(&self.run);
            if run.is_running {
                return false;
            }
            *run = Run { is_running: true, step: "Starting".to_owned(), ..Run::default() };
        }
        let wizard = self.clone();
        thread::spawn(move || {
            // Also when the engine falls: a page that waits for ever is the worst answer.
            let _end = End(wizard.clone());
            let settings = wizard.check(&answers);
            let request = Request {
                web_password: answers.web_password().map(Secret::new),
                logon_password: answers.logon_password.map(Secret::new),
                given: answers.given,
                release: wizard.release.clone(),
                starts_later: Some(wizard.must_start.clone()),
                ..Request::default()
            };
            let say = |said| held(&wizard.run).hear(said);
            let outcome =
                settings.and_then(|settings| Ok((engine::install(&wizard.system, request, &say)?, settings)));
            let mut run = held(&wizard.run);
            match outcome {
                Ok((outcome, settings)) => {
                    run.outcome = Some(match outcome {
                        Outcome::Complete => "complete",
                        Outcome::WithoutAnExtra => "without-an-extra",
                        Outcome::Failed => "failed",
                    });
                    let os = wizard.system.facts().os;
                    run.address = (outcome == Outcome::Complete).then(|| address(os, &settings)).flatten();
                }
                Err(error) => run.hear(Said::Warning(format!("{error:#}"))),
            }
        });
        true
    }
}

impl Answers {
    fn web_password(&self) -> Option<&str> {
        self.web_password.as_deref().filter(|password| !password.is_empty())
    }
}

/// Only one that answers: after an install with nothing left out, with the addon that takes the games, on a
/// network GameCore may be reached from.
fn address(os: Os, settings: &Settings) -> Option<String> {
    let is_let_in = settings.trusts_network.unwrap_or(os == Os::Linux);
    let takes_games = match &settings.addons {
        Choice::All => true,
        Choice::These(names) => names.iter().any(|name| name == "rom-manager"),
    };
    let name = super::pc::name()?;
    (is_let_in && takes_games).then(|| format!("https://{}.local:{}", name.to_lowercase(), settings.lan_port))
}

struct End(Arc<Wizard>);

impl Drop for End {
    fn drop(&mut self) {
        let mut run = held(&self.0.run);
        run.is_running = false;
        run.outcome.get_or_insert("failed");
    }
}
