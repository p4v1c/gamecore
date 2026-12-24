//! The program that shows Discord: its start, the orders it gets, and its end.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use axum::http::StatusCode;
use platform::{EnvChange, Launch, SESSION_VARIABLE, SpawnError, Tree};
use tokio::{
    net::{TcpListener, tcp::OwnedWriteHalf},
    sync::Mutex,
    time::{Instant, sleep, timeout},
};
use tokio_util::sync::CancellationToken;

use super::{line, screen, share_sound};
use crate::{
    App,
    foundation::{Error, errors::Result, log_files, worker::Deadline},
};

/// The shell of GameCore, under the name of each system.
const SHELL: [&str; 2] = ["shell/GameCore", "shell/GameCore.exe"];
/// An old disk may first have to spin up.
const START: Duration = Duration::from_secs(15);
/// A few system calls.
const ASK: Duration = Duration::from_secs(5);
/// Between two looks at whether it still runs, and while its end is waited for.
const LOOK_EVERY: Duration = Duration::from_millis(500);
const LOOK_AT_END: Duration = Duration::from_millis(50);
/// A word fits in the buffer of any line that is not dead.
const SAY: Duration = Duration::from_secs(1);

#[derive(Default)]
struct Link {
    line: Option<OwnedWriteHalf>,
    /// The last order. Before the program has called back there is nobody to tell: it hears it then.
    is_wanted: bool,
}

pub struct Window {
    pub tree: Arc<dyn Tree>,
    link: Mutex<Link>,
    /// It has ended, or is not ours any more.
    over: CancellationToken,
}

impl Window {
    /// Starts it, hidden.
    pub async fn start(app: &App) -> Result<Arc<Self>> {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.map_err(|error| could_not(&error))?;
        let port = listener.local_addr()?.port();
        let token = random_hex::<32>()?;
        let session = random_hex::<16>()?;

        let (of_worker, of_program) = (app.clone(), token.clone());
        let deadline = Deadline::after(START);
        let started = app.workers.run("Discord", START + Duration::from_secs(1), move || {
            let program = shell(&of_worker.paths.roots().root)?;
            let tree = match of_worker
                .machine
                .processes
                .spawn(launch(&of_worker, program, port, of_program, &session))
            {
                Ok(tree) => Arc::<dyn Tree>::from(tree),
                Err(error) => return Result::Ok(Err(error)),
            };
            // Nobody waits any more: two of them on one profile lose what the second one saves.
            if deadline.commit(|| ()).is_none() {
                tree.terminate()?;
            }
            Ok(Ok(tree))
        });
        let tree = started.await.map_err(too_slow)?.map_err(|error| {
            app.machine.desktop_access.forget();
            could_not(&reason(error))
        })?;
        let window = Arc::new(Self { tree, link: Mutex::default(), over: CancellationToken::new() });
        tokio::spawn(listen(app.clone(), window.clone(), listener, token));
        tokio::spawn(watch(app.clone(), window.clone()));
        Ok(window)
    }

    pub async fn show(&self) {
        self.order(true).await;
    }

    pub async fn hide(&self) {
        self.order(false).await;
    }

    async fn order(&self, is_wanted: bool) {
        let mut link = self.link.lock().await;
        link.is_wanted = is_wanted;
        if let Some(line) = &link.line {
            Self::tell(line, if is_wanted { "show" } else { "hide" }).await;
        }
    }

    /// It has called back.
    async fn answer(&self, line: OwnedWriteHalf) {
        let mut link = self.link.lock().await;
        if link.is_wanted {
            Self::tell(&line, "show").await;
        }
        link.line = Some(line);
    }

    async fn tell(line: &OwnedWriteHalf, word: &str) {
        if !matches!(timeout(SAY, line::say(line, word)).await, Ok(Ok(()))) {
            log::info!("Discord could not be told to {word}: it has ended");
        }
    }

    pub async fn is_alive(&self, app: &App) -> bool {
        let tree = self.tree.clone();
        app.workers.run("Discord", ASK, move || tree.is_alive()).await.unwrap_or_else(|error| {
            log::warn!("whether Discord runs is not known: {}", error.words());
            true
        })
    }

    /// Ends it. Its line is cut, which lets it save the sign-in; it is killed after `patience`.
    pub async fn end(&self, app: &App, patience: Duration) {
        let line = self.link.lock().await.line.take();
        // One that has not called back has nothing to save, and nobody can tell it.
        let patience = if line.is_some() { patience } else { Duration::ZERO };
        drop(line);
        self.over.cancel();
        let end = Instant::now() + patience;
        while Instant::now() < end {
            if !self.is_alive(app).await {
                return;
            }
            sleep(LOOK_AT_END).await;
        }
        if !self.is_alive(app).await {
            return;
        }
        log::warn!("Discord still runs after {patience:?}: killed");
        let tree = self.tree.clone();
        if let Err(error) = app.workers.run("Discord", ASK, move || tree.terminate()).await {
            log::error!("Discord was not killed: {}", error.words());
        }
    }
}

/// Hears what it says, until the line is cut.
async fn listen(app: App, window: Arc<Window>, listener: TcpListener, token: String) {
    let hear = async {
        let (mut lines, line) = line::wait_for(listener, token).await;
        window.answer(line).await;
        while let Some(said) = lines.next().await {
            screen::heard(&app, &window, &said).await;
        }
    };
    // Cut by the program: it has crashed, even if one that it started lives on.
    if window.over.run_until_cancelled(hear).await.is_some() {
        screen::gone(&app, &window).await;
    }
}

/// Gone by itself: a game must not stay frozen under a window that crashed. Also before it has called back.
async fn watch(app: App, window: Arc<Window>) {
    let gone = async {
        while window.is_alive(&app).await {
            sleep(LOOK_EVERY).await;
        }
    };
    if window.over.run_until_cancelled(gone).await.is_some() {
        screen::gone(&app, &window).await;
    }
}

fn could_not(error: &dyn std::fmt::Display) -> Error {
    Error::unavailable(format!("Discord could not start: {error}"))
}

/// The page knows 503 for a Discord that does not start, and no 504.
fn too_slow(error: Error) -> Error {
    match error {
        Error::Refused { status: StatusCode::GATEWAY_TIMEOUT, .. } => could_not(&"the PC took too long"),
        error => error,
    }
}

fn shell(root: &Path) -> Result<PathBuf> {
    SHELL.iter().map(|shell| root.join(shell)).find(|shell| shell.is_file()).ok_or_else(|| {
        let sentence = "GameCore’s browser is missing from this install. Update GameCore.";
        Error::refused(StatusCode::FAILED_DEPENDENCY, sentence)
    })
}

/// Blocks.
fn launch(app: &App, program: PathBuf, port: u16, token: String, session: &str) -> Launch {
    // The first: said later, Linux has taken Wayland already. Windows does not know it.
    let args = ["--ozone-platform=x11", "--gamecore-browser", "--discord"];
    let line = format!("{} {}", program.display(), args.join(" "));
    let EnvChange { mut set, remove } = app.machine.desktop_access.child_env();
    // Windows names the job after it.
    set.push((SESSION_VARIABLE.into(), format!(r"Local\GameCore-{session}").into()));
    set.push(("GAMECORE_DISCORD_PORT".into(), port.to_string().into()));
    set.push(("GAMECORE_DISCORD_TOKEN".into(), token.into()));
    if let Some(words) = share_sound::words() {
        set.push(("GAMECORE_DISCORD_SOUND".into(), words.into()));
    }
    Launch {
        program,
        args: args.map(Into::into).into(),
        env: EnvChange { set, remove },
        folder: None,
        log: log_files::open_launch(&app.paths.logs(), "discord", "discord", &line),
        // Pages of the internet do not get the rights of the server.
        as_user: true,
        held_script: None,
    }
}

fn reason(error: SpawnError) -> String {
    match error {
        SpawnError::NotFound => "its program is missing".to_owned(),
        SpawnError::NotExecutable => "its program may not be run".to_owned(),
        SpawnError::NeedsElevation => "it asks for administrator rights".to_owned(),
        SpawnError::NoShell => "part of GameCore has stopped. Restart the PC from the Power menu".to_owned(),
        SpawnError::ScriptChanged => "its program changed as it started".to_owned(),
        SpawnError::Other(cause) => cause,
    }
}

fn random_hex<const SIZE: usize>() -> Result<String> {
    let mut bytes = [0u8; SIZE];
    getrandom::fill(&mut bytes)?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec 09 R71
    #[test]
    fn a_pc_too_slow_to_start_it_is_a_503_and_other_refusals_keep_their_words() {
        let too_late = Error::refused(StatusCode::GATEWAY_TIMEOUT, "The PC did not answer in time.");
        let Error::Refused { status, detail } = too_slow(too_late) else { panic!("a refusal") };
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert!(detail.starts_with("Discord could not start"));
        let missing = Error::refused(StatusCode::FAILED_DEPENDENCY, "Update GameCore.");
        assert_eq!(too_slow(missing).words(), "Update GameCore.");
    }
}
