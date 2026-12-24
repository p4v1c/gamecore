//! Freezing the game in front, and bringing one back. Spec 05 §1.10.
//!
//! One at a time. What fails half way is put back, and what could not be put back is told as it is.

use std::{sync::Arc, time::Duration};

use platform::Os;

use super::{
    SessionState, Why, ending, session_file,
    sessions::Session,
    window::{raise_game, raise_interface},
};
use crate::{
    App,
    foundation::{Error, Event, RunId, crash_point, errors::Result, worker::Deadline},
    power,
};

const LIMIT: Duration = Duration::from_secs(10);
/// The pad browser reads the same buttons, and closes itself.
const BROWSER: &str = "--gamecore-browser";
const BROWSER_CLOSES: Duration = Duration::from_secs(10);

/// Freezes the game in front and shows the interface.
pub async fn suspend(app: &App) -> Result<()> {
    let sessions = &app.launch.sessions;
    let alone = sessions.moves.lock().await;
    ending::finish_the_dead(app).await;
    if sessions.is_claimed() {
        return Err(Error::conflict("A game is still starting"));
    }
    let session = sessions.front().ok_or_else(|| Error::conflict("Nothing is running"))?;
    if session.plan.args.iter().any(|word| word == BROWSER) {
        // Closing takes `moves` too.
        drop(alone);
        return leave_browser(app, &session).await;
    }
    if !freeze(app, &session).await {
        return Err(Error::conflict("That session could not be suspended"));
    }
    session_file::save(app).await;
    announce(app, session.run);
    power::on_session(app, false);
    raise_interface_after(app).await;
    Ok(())
}

async fn leave_browser(app: &App, session: &Arc<Session>) -> Result<()> {
    if tokio::time::timeout(BROWSER_CLOSES, session.over.cancelled()).await.is_err() {
        ending::end(app, session, Why::Closed).await?;
    }
    Ok(())
}

/// `None`: the one suspended last.
pub async fn resume(app: &App, run: Option<RunId>) -> Result<()> {
    let sessions = &app.launch.sessions;
    let _alone = sessions.moves.lock().await;
    ending::finish_the_dead(app).await;
    if sessions.is_claimed() {
        return Err(Error::conflict("A game is still starting"));
    }
    bring_back(app, run).await
}

/// For the launch of what is suspended, which holds the place already.
pub async fn resume_claimed(app: &App, run: RunId) -> Result<()> {
    let _alone = app.launch.sessions.moves.lock().await;
    bring_back(app, Some(run)).await
}

/// `moves` is held.
async fn bring_back(app: &App, run: Option<RunId>) -> Result<()> {
    let sessions = &app.launch.sessions;
    let suspended = sessions.suspended();
    let wanted = suspended.into_iter().find(|session| run.is_none_or(|run| session.run == run));
    // One being closed is woken to write its save, not to be played.
    let session = wanted
        .filter(|session| !sessions.is_closing(session.run))
        .ok_or_else(|| Error::conflict("Nothing is in the background"))?;

    let outgoing = sessions.front();
    if let Some(outgoing) = &outgoing
        && !freeze(app, outgoing).await
    {
        return Err(Error::conflict("The running session could not be suspended"));
    }
    if !thaw(app, &session).await {
        if let Some(outgoing) = &outgoing {
            put_back(app, outgoing).await;
        }
        return Err(Error::conflict("That session could not be resumed"));
    }
    sessions.put_in_front(session.run);
    session_file::save(app).await;
    if let Some(outgoing) = &outgoing {
        announce(app, outgoing.run);
    }
    announce(app, session.run);
    power::on_session(app, true);
    raise_game(app, &session).await;
    Ok(())
}

/// After a resume that failed: the screen goes back to who had it.
async fn put_back(app: &App, outgoing: &Arc<Session>) {
    let is_back = thaw(app, outgoing).await;
    if is_back {
        app.launch.sessions.put_in_front(outgoing.run);
    }
    session_file::save(app).await;
    announce(app, outgoing.run);
    power::on_session(app, is_back);
    if is_back {
        raise_game(app, outgoing).await;
    } else {
        raise_interface(app).await;
    }
}

/// All of it or nothing. A game that would not freeze is on the screen as before.
async fn freeze(app: &App, session: &Arc<Session>) -> bool {
    if app.launch.sessions.is_closing(session.run) {
        return false;
    }
    let is_windows = app.machine.capabilities.system == Os::Windows;
    if is_windows {
        // A frozen window in front answers nothing, and could not be put behind any more.
        raise_interface(app).await;
    }
    let tree = session.tree.clone();
    let deadline = Deadline::after(LIMIT);
    let frozen = app.workers.run("processes", LIMIT, move || {
        tree.suspend()?;
        if deadline.commit(|| ()).is_none() {
            // It was given up meanwhile, and is said to run.
            tree.resume()?;
        }
        Ok::<_, platform::Error>(())
    });
    if let Err(error) = frozen.await {
        log::warn!("{} was not frozen: {}", session.plan.game.game_key, error.words());
        if is_windows {
            raise_game(app, session).await;
        }
        return false;
    }
    crash_point("suspend:frozen");
    session.window_wait.cancel();
    app.launch.sessions.put_behind(session.run);
    log::info!("{} is suspended", session.plan.game.game_key);
    true
}

async fn thaw(app: &App, session: &Arc<Session>) -> bool {
    let tree = session.tree.clone();
    let thawed = app.workers.run("processes", LIMIT, move || tree.resume()).await;
    match &thawed {
        Ok(()) => log::info!("{} runs again", session.plan.game.game_key),
        Err(error) => log::warn!("{} stays frozen: {}", session.plan.game.game_key, error.words()),
    }
    thawed.is_ok()
}

/// Linux: once the page knows, so that what comes to the front is already the interface with its session bar.
async fn raise_interface_after(app: &App) {
    if app.machine.capabilities.system != Os::Windows {
        raise_interface(app).await;
    }
}

fn announce(app: &App, run: RunId) {
    let sessions = &app.launch.sessions;
    let Some(game) = sessions.row(run) else { return };
    let state_snapshot = sessions.view();
    app.events.send(&if game.state == SessionState::Foreground {
        Event::GameForegrounded { game, state_snapshot }
    } else {
        Event::GameBackgrounded { game, state_snapshot }
    });
}
