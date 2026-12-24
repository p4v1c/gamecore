//! Runs `gamecore-setup update` and sends its lines to the page. It fetches and checks; the part that
//! replaces this server is started by it, and outlives both.

use std::{path::Path, process::Command, sync::atomic::Ordering, time::Duration};

use platform::files;
use serde::{Deserialize, Serialize};

use crate::{
    App,
    foundation::{
        Error, Event,
        child_lines::{Ended, follow},
        errors::Result,
    },
};

/// `gamecore-setup update` ends by itself before: an hour for the download, 5 minutes for a game that is still
/// played, 10 for the second half to be ready. Shorter, "aborted" would be said of an update that goes on.
const LIMIT: Duration = Duration::from_secs(90 * 60);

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
    let program = app.paths.setup_program();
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
        let work = move || {
            let screens = inside.events.flow();
            let on_line = |line| {
                log::info!("update: {line}");
                screens.send(&Event::UpdateLog { line });
            };
            Ok::<_, Error>(follow(command, limit, &on_line))
        };
        let ended = app.workers.run("update", limit + Duration::from_secs(30), work).await;
        let code = match ended {
            Ok(Ended::Code(code)) => code,
            Ok(Ended::TooLate) => {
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
