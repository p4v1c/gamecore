//! With `gamecore fake-game` as a real process. The test program plays its part: it starts itself again, for
//! the one test that is the game.

use std::ffi::OsString;

use super::*;

/// The game itself. Alone, it has no wishes and is not run.
#[test]
#[ignore = "started by the other tests, as their game"]
fn the_game_itself() {
    let ended = crate::launch::fake_game_command(&[]);
    assert_eq!(ended, std::process::ExitCode::SUCCESS);
}

fn real(wishes: String, pack: Option<Arc<Pack>>) -> LaunchPlan {
    let words = ["launch::tests::real_processes::the_game_itself", "--exact", "--ignored"];
    LaunchPlan {
        program: std::env::current_exe().unwrap(),
        args: words.map(OsString::from).into(),
        env: EnvChange { set: vec![("GAMECORE_FAKE_GAME".into(), wishes.into())], remove: Vec::new() },
        ..plan("nes", "a.nes", PlanKind::Game, pack)
    }
}

/// Without a Flatpak, so that Linux asks with a signal.
fn saves_on_close() -> Arc<Pack> {
    let mut pack = Pack::clone(&pack("nes", json!({"savesOnClose": true})));
    pack.install = None;
    Arc::new(pack)
}

fn is_running(run: RunId, app: &App) -> bool {
    app.launch.sessions.get(run).is_some_and(|session| session.tree.is_alive().unwrap())
}

// spec 05 R27, R28
#[tokio::test(flavor = "multi_thread")]
#[cfg_attr(windows, ignore = "Windows asks a window to close, and the game of the tests has none")]
async fn a_frozen_game_writes_its_save_before_it_ends() {
    let server = console();
    let save = server.folder.path().join("a.srm");
    let wishes = format!("save={},late=400", save.display());
    let run = start(&server.app, real(wishes, Some(saves_on_close()))).await.unwrap();
    // Until it listens to the signal.
    tokio::time::sleep(Duration::from_millis(500)).await;
    suspend(&server.app).await.unwrap();
    end(&server.app, run, Why::Closed).await.unwrap();
    assert_eq!(std::fs::read(&save).unwrap(), b"the save");
}

// spec 05 R28
#[tokio::test(flavor = "multi_thread")]
async fn a_game_that_refuses_to_close_is_ended_all_the_same() {
    let server = console();
    let run = start(&server.app, real("refuses".into(), Some(saves_on_close()))).await.unwrap();
    let session = server.app.launch.sessions.get(run).unwrap();
    tokio::time::sleep(Duration::from_millis(500)).await;
    end(&server.app, run, Why::Closed).await.unwrap();
    assert!(!session.tree.is_alive().unwrap());
}

// spec 05 R23, R39
#[tokio::test(flavor = "multi_thread")]
async fn a_launcher_that_leaves_does_not_end_the_session() {
    let server = console();
    let watching = server.app.clone();
    tokio::spawn(async move { crate::server::run_tasks(&watching).await });
    let run = start(&server.app, real("leaves".into(), None)).await.unwrap();
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert!(is_running(run, &server.app));
    let session = server.app.launch.sessions.get(run).unwrap();
    end(&server.app, run, Why::Closed).await.unwrap();
    assert!(!session.tree.is_alive().unwrap());
}

// spec 05 R38
#[tokio::test(flavor = "multi_thread")]
async fn a_game_that_ends_by_itself_is_noticed() {
    let server = console();
    let mut client = server.app.events.subscribe();
    let watching = server.app.clone();
    tokio::spawn(async move { crate::server::run_tasks(&watching).await });
    start(&server.app, real("ends=300".into(), None)).await.unwrap();
    events_until(&mut client, "game:finished").await;
    eventually("the file goes away", async || file(&server).is_none()).await;
}
