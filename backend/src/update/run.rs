//! Runs `gamecore-setup update` and sends its lines to the page. It fetches and checks; the part that
//! replaces this server is started by it, and outlives both.

use std::{
    io::{BufRead, BufReader, Read},
    path::Path,
    process::{Child, Command, Stdio},
    sync::{atomic::Ordering, mpsc},
    thread,
    time::{Duration, Instant},
};

use platform::{Os, files};
use serde::{Deserialize, Serialize};

use crate::{
    App,
    foundation::{Error, Event, errors::Result},
};

/// `gamecore-setup update` ends by itself before: an hour for the download, 5 minutes for a game that is still
/// played, 10 for the second half to be ready. Shorter, "aborted" would be said of an update that goes on.
const LIMIT: Duration = Duration::from_secs(90 * 60);
/// For what a program that has ended left in its pipe.
const LAST_WORDS: Duration = Duration::from_millis(500);

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct Status {
    pub running: bool,
    /// The version that could not be installed over this one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failed: Option<String>,
}

/// `last-update.json`, as `gamecore-setup` writes it.
#[derive(Debug, Deserialize)]
struct Last {
    from: String,
    to: String,
    result: String,
}

pub async fn status(app: &App) -> Result<Status> {
    let path = app.paths.roots().state.join("update").join("last-update.json");
    let version = app.config.version.clone();
    let read = move || Ok::<_, Error>(not_installed(&path, &version));
    let failed = app.workers.run("update status", Duration::from_secs(5), read).await?;
    Ok(Status { running: app.update.is_running.load(Ordering::SeqCst), failed })
}

/// An update put back by itself looks, on the TV, like one that never happened. The file of another version,
/// kept after a later update, tells nothing about this one.
fn not_installed(path: &Path, version: &str) -> Option<String> {
    let last: Last = serde_json::from_slice(&files::read_shared(path).ok()?).ok()?;
    let is_told = last.from == version && last.result != "installed";
    // Refused before anybody knew which version it was: whoever asked has read why.
    Some(last.to).filter(|to| is_told && !to.is_empty())
}

pub fn start(app: &App) -> Result<()> {
    let name = match app.machine.capabilities.system {
        Os::Linux => "gamecore-setup",
        Os::Windows => "gamecore-setup.exe",
    };
    let program = app.paths.roots().root.join("bin").join(name);
    if !program.is_file() {
        return Err(Error::not_found(format!("Update script not found: {}", program.display())));
    }
    let mut command = Command::new(program);
    command.arg("update");
    start_command(app, command, LIMIT)
}

pub(super) fn start_command(app: &App, command: Command, limit: Duration) -> Result<()> {
    if !app.update.begin() {
        return Err(Error::conflict("an update is already running"));
    }
    let app = app.clone();
    tokio::spawn(async move {
        let inside = app.clone();
        let work = move || Ok::<_, Error>(follow(command, limit, &|line| tell(&inside, line)));
        let ended = app.workers.run("update", limit + Duration::from_secs(30), work).await;
        let code = match ended {
            Ok(Ended::Code(code)) => code,
            Ok(Ended::TooLong) => {
                tell(&app, format!("[ERROR] Update timed out after {}s — aborted.", limit.as_secs()));
                -1
            }
            Ok(Ended::NotStarted(why)) => {
                tell(&app, format!("[ERROR] {why}"));
                -1
            }
            Err(error) => {
                tell(&app, format!("[ERROR] {}", error.words()));
                -1
            }
        };
        // Before the news: whoever hears it may ask for another try at once.
        app.update.is_running.store(false, Ordering::SeqCst);
        app.events.send(&Event::UpdateDone { success: code == 0, code });
    });
    Ok(())
}

fn tell(app: &App, line: String) {
    log::info!("update: {line}");
    app.events.send(&Event::UpdateLog { line });
}

enum Ended {
    Code(i32),
    TooLong,
    NotStarted(String),
}

/// The limit is for reading and for waiting together: a program that hangs never closes its pipe.
fn follow(mut command: Command, limit: Duration, on_line: &dyn Fn(String)) -> Ended {
    command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => return Ended::NotStarted(error.to_string()),
    };
    let (lines, heard) = mpsc::channel();
    read(child.stdout.take(), lines.clone());
    read(child.stderr.take(), lines);
    let end = Instant::now() + limit;
    loop {
        match heard.recv_timeout(Duration::from_millis(100)) {
            Ok(line) => on_line(line),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => thread::sleep(Duration::from_millis(20)),
        }
        if let Ok(Some(status)) = child.try_wait() {
            while let Ok(line) = heard.recv_timeout(LAST_WORDS) {
                on_line(line);
            }
            return Ended::Code(status.code().unwrap_or(-1));
        }
        if Instant::now() > end {
            end_it(&mut child);
            return Ended::TooLong;
        }
    }
}

/// Alone: until it hands over it starts nobody, and what it hands over to must live on.
fn end_it(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

fn read(pipe: Option<impl Read + Send + 'static>, lines: mpsc::Sender<String>) {
    thread::spawn(move || {
        let Some(pipe) = pipe else { return };
        for line in BufReader::new(pipe).split(b'\n').map_while(std::io::Result::ok) {
            let _ = lines.send(String::from_utf8_lossy(&line).trim_end().to_owned());
        }
    });
}
