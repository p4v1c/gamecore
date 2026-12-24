//! Second half, as an administrator, started by the first one or by nobody: replaces the version.
//!
//! It believes nothing it is given but the signature. Which folder, which port, which mode: all of that is in
//! the install record, which only administrators write.

use std::{
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::Path,
    thread,
    time::Duration,
};

use anyhow::{Context, Result, bail};
use platform::{Os, crash_point, version_key};

use super::{
    fetch::{installed, need_room, signature_of, version_of},
    folder, guard,
    last::{Ending, Last, now},
    log_file,
    plan::{self, Phase, Plan},
    spoken, swap,
};
use crate::{
    archive,
    command::command,
    download,
    lock::Lock,
    release::{self, Manifest},
    server::{Health, Server, wait},
    settings::{Mode, Settings},
    signature,
    system::{Said, Say, SystemSetup},
};

/// Four times what a release weighs today.
pub const MAX_UNPACKED: u64 = 4_000_000_000;
/// A log is for the last updates, not for all of them.
const LOG_KEPT: u64 = 500_000;

/// How long each thing may take.
#[derive(Debug, Clone, Copy)]
pub struct Pace {
    /// For the TV to say that it restarts, before the server that says it is ended.
    pub goodbye: Duration,
    pub stopping: Duration,
    /// The server, then the interface. The first start of a version on a slow disk takes a minute, and an
    /// antivirus reads every new file: at 60 s good versions would be taken back.
    pub answering: Duration,
}

impl Default for Pace {
    fn default() -> Self {
        let seconds = Duration::from_secs;
        Self { goodbye: seconds(3), stopping: seconds(30), answering: seconds(180) }
    }
}

/// A file from a folder the player may write to: a link would have an administrator read another one, and a
/// pipe would hold him for ever.
fn open_given(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(target_os = "linux")]
    {
        use rustix::fs::OFlags;
        let flags = (OFlags::NOFOLLOW | OFlags::NONBLOCK).bits();
        std::os::unix::fs::OpenOptionsExt::custom_flags(&mut options, flags.cast_signed());
    }
    let file = options.open(path)?;
    if file.metadata()?.is_file() { Ok(file) } else { Err(io::Error::other("this is not a file")) }
}

/// Replaces the installed version by the one in `archive`. What happened is in `last-update.json` too.
pub fn apply(system: &dyn SystemSetup, archive: &Path, pace: &Pace, say: Say) -> Result<()> {
    let state = system.state_dir();
    fs::create_dir_all(folder(&state)).with_context(|| folder(&state).display().to_string())?;
    // The other one is at work and says its own end: nothing may be written over it.
    let _lock = Lock::take(&state)?;
    let log = log_file(&state);
    let say = |said: Said| {
        if let Said::Line(text) | Said::Warning(text) = &said {
            write_log(&log, text);
        }
        say(said);
    };
    if fs::metadata(&log).is_ok_and(|found| found.len() > LOG_KEPT) {
        let _ = fs::remove_file(&log);
    }

    let mut update =
        Update { system, state: &state, pace, say: &say, from: String::new(), to: String::new() };
    let done = update.run(archive);
    if let Err(error) = &done {
        (update.say)(Said::Warning(format!("{error:#}")));
        // Whatever ended before a plan was written has not said so yet.
        if !error.is::<Ended>() {
            Last::write(&state, &update.from, &update.to, Ending::Failed, &format!("{error:#}"))?;
        }
    }
    done
}

/// Marks a failure whose end is already in `last-update.json`.
#[derive(Debug, Clone, Copy)]
struct Ended;

impl std::fmt::Display for Ended {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the update was not installed")
    }
}

fn write_log(log: &Path, text: &str) {
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(log) {
        let _ = writeln!(file, "{}  {}", now(), text.replace('\n', " "));
    }
}

struct Update<'a> {
    system: &'a dyn SystemSetup,
    state: &'a Path,
    pace: &'a Pace,
    say: Say<'a>,
    from: String,
    to: String,
}

impl Update<'_> {
    fn line(&self, text: impl Into<String>) {
        (self.say)(Said::Line(text.into()));
    }

    fn run(&mut self, archive: &Path) -> Result<()> {
        let done = self.check_and_replace(archive);
        // Hundreds of MB, on what may be a full disk. Once there is a plan, its end cleans up.
        if done.as_ref().is_err_and(|error| !error.is::<Ended>())
            && let Ok(settings) = installed(self.system)
        {
            let _ = plan::remove(&settings.root.join(plan::WORK).join("new"));
        }
        done
    }

    fn check_and_replace(&mut self, archive: &Path) -> Result<()> {
        // An update that was cut, on a PC whose start-up job did not run.
        guard::recover(self.system, self.state)?;
        let settings = installed(self.system)?;
        self.from = release::version_in(&settings.root)?.unwrap_or_default();

        let manifest = self.prepare(&settings, archive)?;
        if manifest
            .oldest_reader
            .as_deref()
            .is_some_and(|oldest| version_key(oldest) > version_key(&self.from))
        {
            self.line(format!(
                "After this update GameCore cannot go back to {}: it would not read its own files any more.",
                spoken(&self.from)
            ));
        }
        let was_open = settings.mode == Mode::Console || self.system.is_open();
        let plan = Plan::new(&settings.root, settings.port, &self.to, manifest.entries, was_open)?;
        self.replace(plan)
    }

    /// Everything that can be refused while GameCore still runs.
    fn prepare(&mut self, settings: &Settings, given: &Path) -> Result<Manifest> {
        let os = self.system.facts().os;
        let name = release::asset(os);
        // Checked on a copy the player cannot change between the check and the use.
        let archive = folder(self.state).join(name);
        let mut source = open_given(given).with_context(|| given.display().to_string())?;
        need_room(&folder(self.state), source.metadata()?.len())?;
        io::copy(&mut source, &mut File::create(&archive)?).map_err(download::full_disk)?;
        let signed = open_given(&signature_of(given))
            .and_then(io::read_to_string)
            .context("the signature of the release is missing")?;
        let checked = signature::check(name, &download::sha256(&archive)?, &signed);
        let manifest = checked.and_then(|()| self.unpack(settings, os, &archive)).and_then(|manifest| {
            // From the checked archive, and not from the program folder: in an old install the player may write
            // there, and this one is run with every right.
            let next = guard::next_program(self.state, os);
            fs::create_dir_all(next.parent().unwrap_or(self.state))?;
            archive::extract(&archive, &release::program(os, "gamecore-setup"), &next)?;
            Ok(manifest)
        });
        let _ = fs::remove_file(&archive);
        let manifest = manifest?;
        self.try_programs(settings, &settings.root.join(plan::WORK).join("new"), os)?;
        Ok(manifest)
    }

    fn unpack(&mut self, settings: &Settings, os: Os, archive: &Path) -> Result<Manifest> {
        let staging = settings.root.join(plan::WORK).join("new");
        plan::remove(&staging)?;
        fs::create_dir_all(&staging).with_context(|| staging.display().to_string())?;
        self.system.protect(&settings.root.join(plan::WORK))?;
        self.to = version_of(archive)?;
        // Twice: a nearly full disk is no place to start a new version.
        need_room(&staging, archive::unpacked_size(archive)?.saturating_mul(2))?;
        self.line("Unpacking...");
        archive::unpack(archive, &staging, 0, MAX_UNPACKED)?;
        let manifest = release::check(&staging, os, None)?;
        // A true release of last year is signed too, with the faults it had.
        if version_key(&self.to) < version_key(&self.from) {
            bail!("{} is older than the version installed", spoken(&self.to));
        }
        Ok(manifest)
    }

    /// A program that cannot start on this PC is found while the one that can still runs.
    fn try_programs(&self, settings: &Settings, tree: &Path, os: Os) -> Result<()> {
        self.line("Trying the new version...");
        let tried = [
            (release::program(os, "gamecore"), "help"),
            (release::program(os, "gamecore-setup"), "help"),
            // Electron as plain Node: its libraries are loaded and no window is made.
            (release::shell(os).to_owned(), "--eval=0"),
        ];
        for (name, argument) in tried {
            let mut command = command(&tree.join(&name))?;
            command.arg(argument).env("ELECTRON_RUN_AS_NODE", "1").current_dir(tree);
            let mut command = self.system.as_player(settings, command);
            let answer = self.system.run(&mut command, Duration::from_secs(60), &mut |_| {});
            let answer = answer.with_context(|| format!("{name} of the new version does not start"))?;
            if !answer.is_success() {
                bail!("{name} of the new version does not start: {}", answer.complaint());
            }
        }
        Ok(())
    }

    fn replace(&self, mut plan: Plan) -> Result<()> {
        let server = Server::new(plan.port);
        if let Some(game) = server.running_game() {
            bail!("{game} was started in the meantime. Close it, then start the update again");
        }
        // Their saves are put away before anything is stopped. Before the plan too: it takes the place of the one
        // that knows the way back to the version before this one.
        server.close_games()?;
        let showed = self.system.interface_is_shown() == Some(true);
        plan.write(self.state)?;
        crash_point("update:planned");
        let moved = self.under_guard(&mut plan, &server, showed);
        let Err(error) = moved else {
            Last::write(self.state, &plan.from, &plan.to, Ending::Installed, "")?;
            crash_point("update:said");
            self.system.update_notice(false);
            self.guard_off(&plan);
            self.line(format!("GameCore {} is installed.", spoken(&plan.to)));
            return Ok(());
        };
        self.line(format!("{error:#}"));
        let (ending, detail) = self.go_back(&plan, &format!("{error:#}"));
        Last::write(self.state, &plan.from, &plan.to, ending, &detail)?;
        crash_point("update:told");
        self.system.update_notice(false);
        // The guard stays when nothing is whole: the next start of the PC tries again, with nothing running.
        if ending != Ending::Broken {
            self.guard_off(&plan);
        }
        Err(error.context(Ended))
    }

    /// Up to the moment the new version is known to work.
    fn under_guard(&self, plan: &mut Plan, server: &Server, showed: bool) -> Result<()> {
        guard::keep_program(self.state, self.system.facts().os)?;
        swap::clear_the_way(plan)?;
        self.system.guard(true).context("the job that repairs a cut update cannot be made")?;
        crash_point("update:guarded");
        plan.phase = Phase::Swapping;
        plan.write(self.state)?;
        crash_point("update:begun");
        self.line(format!("GameCore stops, and comes back in version {}.", spoken(&plan.to)));
        thread::sleep(self.pace.goodbye);
        self.system.update_notice(true);
        stop(self.system, server, &plan.root, self.pace.stopping)?;
        crash_point("update:stopped");
        swap::swap(plan)?;
        crash_point("update:swapped");
        self.refresh_with_the_new_one(&plan.root)?;
        crash_point("update:refreshed");
        if plan.was_open {
            self.system.start_all(&plan.root).context("the new version does not start")?;
            self.see_it_work(server, showed)?;
        }
        crash_point("update:works");
        let done = Plan { phase: Phase::Done, ..plan.clone() };
        done.write(self.state)?;
        *plan = done;
        crash_point("update:done");
        Ok(())
    }

    /// What lives outside the program folder is brought to a version by that version.
    fn refresh_with_the_new_one(&self, root: &Path) -> Result<()> {
        let mut command = command(&guard::next_program(self.state, self.system.facts().os))?;
        command.args(["refresh", "--root"]).arg(root);
        let answer = self.system.run(&mut command, Duration::from_secs(300), &mut |line| self.line(line))?;
        if !answer.is_success() {
            bail!("the services could not be brought to the new version: {}", answer.complaint());
        }
        Ok(())
    }

    fn see_it_work(&self, server: &Server, showed: bool) -> Result<()> {
        if !wait(self.pace.answering, || server.health() == Health::Ready) {
            bail!("the new version does not answer");
        }
        // Only where there was one: a PC updated by ssh may have no screen on.
        if showed && !wait(self.pace.answering, || self.system.interface_is_shown() != Some(false)) {
            bail!("the new version answers, and shows nothing");
        }
        Ok(())
    }

    /// The version before, whatever was done. Says how it ended.
    fn go_back(&self, plan: &Plan, why: &str) -> (Ending, String) {
        if plan.phase == Phase::Preparing {
            return (Ending::Failed, why.to_owned());
        }
        self.line(format!("Going back to {}.", spoken(&plan.from)));
        let has_moved = plan.previous().read_dir().is_ok_and(|mut entries| entries.next().is_some());
        if has_moved && let Err(error) = self.system.stop_all(&plan.root) {
            self.line(format!("{error:#}"));
        }
        let undone = swap::undo(plan);
        crash_point("update:undone");
        if undone.is_ok()
            && has_moved
            && let Err(error) = self.system.refresh(&plan.root)
        {
            self.line(format!("the services were not put back: {error:#}"));
        }
        // Also a mixed one: it may still show the TV what happened, and the next start of the PC repairs it first.
        if plan.was_open
            && let Err(error) = self.system.start_all(&plan.root)
        {
            self.line(format!("GameCore did not start again: {error:#}"));
        }
        if let Err(error) = undone {
            return (Ending::Broken, format!("{why}. The version before could not be put back: {error:#}"));
        }
        (if has_moved { Ending::RolledBack } else { Ending::Failed }, why.to_owned())
    }

    fn guard_off(&self, plan: &Plan) {
        if let Err(error) = guard::finish(self.system, self.state, plan) {
            // It finds nothing to do at the next start, and goes then.
            self.line(format!("{error:#}"));
        }
    }
}

/// Everything of GameCore has ended when this comes back. Nothing may move before.
pub(crate) fn stop(system: &dyn SystemSetup, server: &Server, root: &Path, limit: Duration) -> Result<()> {
    system.stop_all(root).context("GameCore did not stop")?;
    server.wait_for_its_end(limit)
}

/// The version the last update replaced, put back because somebody asks for it.
pub fn roll_back(system: &dyn SystemSetup, pace: &Pace, say: Say) -> Result<()> {
    let state = system.state_dir();
    let _lock = Lock::take(&state)?;
    guard::recover(system, &state)?;
    let settings = installed(system)?;
    let Some(mut plan) = Plan::read(&state)?.filter(|plan| plan.phase == Phase::Done) else {
        bail!("there is no version before to go back to");
    };
    let present = release::version_in(&settings.root)?.unwrap_or_default();
    if plan.root != settings.root
        || plan.to != present
        || release::version_in(&plan.previous())? != Some(plan.from.clone())
    {
        bail!("the version kept beside {} is not the one before it", spoken(&present));
    }
    // Its server, its services and its start are not those of this one, and nothing would put them back.
    if !plan.previous().join(release::MANIFEST).is_file() {
        bail!("{} is the Python edition: there is no way back to it", spoken(&plan.from));
    }
    let manifest = fs::read_to_string(settings.root.join(release::MANIFEST))?;
    let manifest: Manifest = serde_json::from_str(&manifest)?;
    if manifest.oldest_reader.is_some_and(|oldest| version_key(&oldest) > version_key(&plan.from)) {
        bail!(
            "{} cannot read the files {} wrote: there is no way back",
            spoken(&plan.from),
            spoken(&plan.to)
        );
    }
    let server = Server::new(plan.port);
    plan.was_open = settings.mode == Mode::Console || system.is_open();
    server.close_games()?;
    let update = Update { system, state: &state, pace, say, from: plan.from.clone(), to: plan.to.clone() };
    system.update_notice(true);
    let ready =
        stop(system, &server, &plan.root, pace.stopping).and_then(|()| system.guard(true)).and_then(|()| {
            plan.phase = Phase::Swapping;
            plan.write(&state)
        });
    if let Err(error) = ready {
        // Nothing has moved: the present version goes on.
        if plan.was_open
            && let Err(error) = system.start_all(&plan.root)
        {
            update.line(format!("GameCore did not start again: {error:#}"));
        }
        system.update_notice(false);
        let _ = system.guard(false);
        return Err(error);
    }
    crash_point("back:begun");
    let (ending, detail) = update.go_back(&plan, "asked for");
    system.update_notice(false);
    if ending == Ending::Broken {
        Last::write(&state, &plan.from, &plan.to, ending, &detail)?;
        bail!("{detail}");
    }
    // Asked for: the TV has no failure to tell.
    let _ = fs::remove_file(Last::path(&state));
    guard::finish(system, &state, &plan)
}

#[cfg(test)]
mod tests;
