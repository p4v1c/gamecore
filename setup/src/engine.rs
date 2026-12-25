//! Install, change of mode and uninstall: which steps, in which order, and what a failure means.

use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use anyhow::{Context, Result, bail};

use crate::{
    conf::Values,
    lock::Lock,
    record::Record,
    secret::Secret,
    server::Server,
    settings::{Mode, Settings},
    steps,
    system::{Also, Said, Say, Step, SystemSetup},
    update::{
        apply::{self, Pace},
        guard, plan,
    },
    wizard,
};

/// What a script that started the installer reads. The numbers are those of the Windows edition in Python.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Complete = 0,
    /// GameCore does not run.
    Failed = 1,
    /// GameCore runs, without an extra.
    WithoutAnExtra = 4,
}

#[derive(Debug, Default)]
pub struct Request {
    /// `install.conf` with the command line over it.
    pub given: Values,
    pub web_password: Option<Secret>,
    pub logon_password: Option<Secret>,
    /// The unpacked release this program came with. `None`: the program folder is left as it is.
    pub release: Option<PathBuf>,
    /// Names of steps. Empty: all of them.
    pub only: Vec<String>,
    pub is_dry_run: bool,
    /// Set when GameCore was stopped here, for somebody who starts it again later. `None`: it is started at the
    /// end.
    pub starts_later: Option<Arc<AtomicBool>>,
}

/// Also the change from console to application and back: the same steps, with another setting.
pub fn install(system: &Arc<dyn SystemSetup>, request: Request, say: Say) -> Result<Outcome> {
    let state = system.state_dir();
    let is_dry_run = request.is_dry_run;
    let _lock = if is_dry_run {
        None
    } else {
        system.prepare_state_dir()?;
        Some(Lock::take(&state)?)
    };
    let is_asked = |name: &str| request.only.is_empty() || request.only.iter().any(|only| only == name);
    if !is_dry_run && let Err(error) = guard::recover(&**system, &state) {
        if request.release.is_none() || !is_asked(steps::PROGRAM_FILES) {
            return Err(error);
        }
        // Its plan stays until the copy writes its own: only that ends the need for a repair.
        say(Said::Warning(format!(
            "the last update could neither be finished nor undone ({error:#}): this release takes its place"
        )));
    }
    let mut record = Record::open(&state)?;
    let facts = system.facts();
    // An install that is there must stay repairable on a system that has become too old.
    if record.is_empty() {
        system.check_system()?;
    }
    // ponytail: that of the services, unless an install that changed it was cut between the two.
    let present_port = Settings::installed(&record, &facts).ok().flatten().map(|present| present.port);
    let (mut settings, warnings) = Settings::resolve(&request.given, &record, &facts)?;
    settings.web_password_is_new = request.web_password.is_some();
    settings.web_password = request.web_password.or(settings.web_password);
    settings.logon_password = request.logon_password;
    for warning in warnings {
        say(Said::Warning(warning));
    }

    let all = system.steps(steps::common(system, request.release));
    if let Some(unknown) = request.only.iter().find(|name| !all.iter().any(|step| step.name() == *name)) {
        bail!("there is no step named {unknown}");
    }
    let is_out = |step: &dyn Step| settings.mode == Mode::Application && step.is_console_only();
    for step in all.iter().filter(|step| !is_out(step.as_ref())) {
        step.check(&settings)?;
    }
    let server = Server::new(present_port.unwrap_or(settings.port));
    let was_running = !is_dry_run && server.is_listening();
    let start_again = || {
        let started = system.start_all(&settings.root);
        started.inspect_err(|error| say(Said::Warning(format!("GameCore did not start again: {error:#}"))))
    };
    let mut stopped = Ok(());
    if was_running {
        server.close_games().context("GameCore is running")?;
        stopped = apply::stop(&**system, &server, &settings.root, Pace::default().stopping);
    }
    // Written once GameCore has stopped: the record says on which port it runs. One step tried again is not a
    // new choice.
    if stopped.is_ok() && !is_dry_run && request.only.is_empty() {
        stopped = record.set_settings(settings.to_keep());
    }
    if let Err(error) = stopped {
        if was_running {
            let _ = start_again();
        }
        return Err(error);
    }

    // By what is noted, not by the mode of the last install: a change cut in the middle is finished here.
    let mut run = Run {
        settings: &settings,
        record: &mut record,
        say,
        is_dry_run,
        failed_core: false,
        failed_extra: false,
    };
    for step in all.iter().rev().map(AsRef::as_ref).filter(|step| is_out(*step) && is_asked(step.name())) {
        run.take_back(step);
    }
    let asked: Vec<_> =
        all.iter().map(AsRef::as_ref).filter(|step| !is_out(*step) && is_asked(step.name())).collect();
    let total: u32 = asked.iter().map(|step| step.weight()).sum();
    let mut done = 0;
    for step in asked {
        say(Said::Progress { percent: done * 100 / total.max(1), label: step.label().to_owned() });
        let is_done = run.apply(step);
        done += step.weight();
        if !is_done && step.name() == steps::PROGRAM_FILES {
            // Services and a sign-in for a program that is not there would be worse than nothing.
            say(Said::Warning("the install stops here".to_owned()));
            break;
        }
    }
    if was_running {
        match &request.starts_later {
            Some(must_start) => must_start.store(true, Ordering::SeqCst),
            None if start_again().is_err() => run.failed_core = true,
            None => {}
        }
    }
    let outcome = match (run.failed_core, run.failed_extra) {
        (true, _) => Outcome::Failed,
        (false, true) => Outcome::WithoutAnExtra,
        (false, false) => Outcome::Complete,
    };
    say(Said::Progress {
        percent: 100,
        label: if is_dry_run { "Nothing was changed" } else { "Done" }.to_owned(),
    });
    Ok(outcome)
}

struct Run<'a> {
    settings: &'a Settings,
    record: &'a mut Record,
    say: Say<'a>,
    is_dry_run: bool,
    failed_core: bool,
    failed_extra: bool,
}

impl Run<'_> {
    fn line(&self, text: String) {
        (self.say)(Said::Line(text));
    }

    /// `false`: it failed, and was told.
    fn apply(&mut self, step: &dyn Step) -> bool {
        if step.replaces_the_desktop() && self.failed_core {
            self.fail(
                step,
                "left out: something GameCore needs is missing, and this PC would start into nothing",
            );
            return false;
        }
        let answer = match step.plan(self.settings, self.record) {
            Err(error) => Err(error),
            Ok(changes) if changes.is_empty() => {
                self.line(format!("{}: nothing to do", step.label()));
                Ok(())
            }
            Ok(changes) => {
                for change in changes {
                    self.line(if self.is_dry_run { format!("would {change}") } else { change });
                }
                if self.is_dry_run { Ok(()) } else { self.apply_and_note(step) }
            }
        };
        answer.inspect_err(|error| self.fail(step, &format!("{error:#}"))).is_ok()
    }

    fn apply_and_note(&mut self, step: &dyn Step) -> Result<()> {
        step.apply(self.settings, self.record, self.say)?;
        // A step that replaced no value still has something to take away.
        if !step.is_recorded(self.record) { self.record.note(step.name(), "applied", true) } else { Ok(()) }
    }

    fn take_back(&mut self, step: &dyn Step) {
        if !step.is_recorded(self.record) {
            return;
        }
        if self.is_dry_run {
            self.line(format!("would undo: {}", step.label()));
            return;
        }
        self.line(format!("undo: {}", step.label()));
        if let Err(error) =
            step.undo(self.record, self.say).and_then(|()| self.record.forget_step(step.name()))
        {
            self.fail(step, &format!("not undone: {error:#}"));
        }
    }

    fn fail(&mut self, step: &dyn Step, why: &str) {
        (self.say)(Said::Warning(format!("{}: {why}", step.label())));
        if step.is_core() {
            self.failed_core = true;
        } else {
            self.failed_extra = true;
        }
    }
}

/// Puts back what the record says, last change first. The player's folder stays, whatever happens.
pub fn uninstall(system: &Arc<dyn SystemSetup>, also: Also, is_dry_run: bool, say: Say) -> Result<Outcome> {
    let state = system.state_dir();
    let is_there = state.is_dir();
    let mut record = Record::open(&state)?;
    let Some(settings) = Settings::installed(&record, &system.facts())? else {
        if record.is_empty() && system.facts().os == platform::Os::Linux {
            say(Said::Line("GameCore is not installed on this PC".to_owned()));
            return Ok(Outcome::Complete);
        }
        // Without it nothing says what Windows had before.
        bail!(
            "there is no install record in {}: nothing says what GameCore changed on this PC",
            state.display()
        );
    };
    let _lock = if is_there && !is_dry_run { Some(Lock::take(&state)?) } else { None };
    if !is_dry_run {
        // The games first, while there is a server to end them and to put their saves away.
        if let Err(error) = Server::new(settings.port).close_games() {
            bail!("{error:#}. Close the game, then uninstall again");
        }
        if let Err(error) = system.stop_all(&settings.root) {
            say(Said::Warning(format!("GameCore did not stop: {error:#}")));
        }
    }

    let all = system.steps(steps::common(system, None));
    let recorded: Vec<_> =
        all.iter().rev().filter(|step| step.is_recorded(&record)).map(AsRef::as_ref).collect();
    let (recorded, kept): (Vec<&dyn Step>, Vec<_>) = recorded.into_iter().partition(|step| step.goes(also));
    for step in kept {
        say(Said::Line(format!("{}: left as they are", step.label())));
    }
    let (last, first): (Vec<_>, Vec<_>) = recorded.into_iter().partition(|step| step.is_undone_last());
    let total = u32::try_from(first.len() + last.len()).unwrap_or(1).max(1);
    let mut run = Run {
        settings: &settings,
        record: &mut record,
        say,
        is_dry_run,
        failed_core: false,
        failed_extra: false,
    };
    for (done, step) in (0..).zip(first.into_iter().chain(last)) {
        say(Said::Progress { percent: done * 100 / total, label: step.label().to_owned() });
        if step.is_undone_last() && (run.failed_core || run.failed_extra) {
            say(Said::Warning(format!("{}: kept, so that you can uninstall again", step.label())));
            continue;
        }
        run.take_back(step);
    }
    let has_failed = run.failed_core || run.failed_extra;
    say(Said::Line(format!("{} is yours and stays: games, saves, covers", settings.data.display())));
    if is_dry_run {
        return Ok(Outcome::Complete);
    }
    if has_failed {
        return Ok(Outcome::Failed);
    }
    guard::forget(&**system, &state)?;
    if let Err(error) = plan::remove(&state.join(wizard::FOLDER)) {
        say(Said::Warning(format!("{error:#}")));
    }
    record.delete().context("everything was undone, but not the record of it")?;
    say(Said::Progress { percent: 100, label: "GameCore is removed".to_owned() });
    Ok(Outcome::Complete)
}

#[cfg(test)]
mod tests;
