//! The pads around a launch, with the tasks that watch them.

use std::time::Instant;

use super::*;
use crate::{controllers, server::run_tasks};

/// The tasks of the server, once they have set up the two pads of the fake PC.
async fn watching(server: &TestServer) -> tokio::task::JoinHandle<()> {
    let app = server.app.clone();
    let tasks = tokio::spawn(async move { run_tasks(&app).await });
    let is_set_up = async || {
        controllers::pads(&server.app).len() == 2
            && controllers::await_profiled(&server.app, Duration::ZERO).await.is_empty()
    };
    eventually("the pads are set up", is_set_up).await;
    tasks
}

fn chord(server: &TestServer, is_down: bool) {
    for button in ["start", "select"] {
        server.pc().happen("pad-button", &json!({"pad": 1, "button": button, "down": is_down})).unwrap();
    }
}

// spec 05 R4
#[tokio::test]
async fn a_game_waits_for_a_pad_that_is_not_set_up_and_no_longer() {
    let server = console();
    // Two pads that came, and nobody who sets them up.
    watching(&server).await.abort();
    tokio::time::sleep(Duration::from_millis(100)).await;
    controllers::request_reprofile(&server.app);

    // An application reads no settings of ours.
    let begin = Instant::now();
    let tv = start(&server.app, plan("tv", "tv", PlanKind::App, None)).await.unwrap();
    assert!(begin.elapsed() < Duration::from_secs(4), "{:?}", begin.elapsed());
    end(&server.app, tv, Why::Closed).await.unwrap();

    let mut client = server.app.events.subscribe();
    let begin = Instant::now();
    start(&server.app, plan("nes", "a.nes", PlanKind::Game, None)).await.unwrap();
    assert!(begin.elapsed() >= Duration::from_secs(8), "{:?}", begin.elapsed());
    let (_, told) = events_until(&mut client, "game:notice").await;
    assert!(told["detail"].as_str().unwrap().contains("was not configured in time"), "{told}");
    suspend(&server.app).await.unwrap();

    // Set up at last: the wait ends there.
    let app = server.app.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(500)).await;
        run_tasks(&app).await;
    });
    end(&server.app, RunId(2), Why::Closed).await.unwrap();
    let begin = Instant::now();
    start(&server.app, plan("nes", "b.nes", PlanKind::Game, None)).await.unwrap();
    assert!(begin.elapsed() < Duration::from_secs(7), "{:?}", begin.elapsed());
}

// spec 04 R47
#[tokio::test]
async fn a_pad_that_came_during_the_game_is_set_up_again() {
    let server = console();
    watching(&server).await.abort();
    tokio::time::sleep(Duration::from_millis(100)).await;
    let waiting = async || controllers::await_profiled(&server.app, Duration::ZERO).await.len();
    assert_eq!(waiting().await, 0);
    // There was no pad when the game was closed.
    crate::launch::ending::KeptSettings::of_files(Vec::new()).put_back(&server.app).await;
    assert_eq!(waiting().await, 2);
}

// spec 06 R29
#[tokio::test]
async fn a_chord_whose_suspend_fails_kills_nothing() {
    let server = console();
    let _tasks = watching(&server).await;
    launch(&server, game(&server, "nes/one.nes")).await;
    server.pc().refuse("tree", true);
    let mut client = server.app.events.subscribe();
    chord(&server, true);
    let (_, told) = events_until(&mut client, "gp:guide").await;
    assert_eq!(told, json!({"action": "failed", "gesture": "start+select"}));
    assert!(!asked(&server).contains(&"tree: terminate".to_owned()));
    server.pc().refuse("tree", false);
    assert_eq!(running(&server).await["state"], "foreground");
}

// spec 06 R35
#[tokio::test]
async fn the_chord_lets_the_browser_close_itself() {
    let server = console();
    let _tasks = watching(&server).await;
    launch(&server, app("web")).await;
    chord(&server, true);
    // Longer than the chord must be held: it has been seen, and nothing was asked of the browser.
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert_eq!(running(&server).await["game_key"], "web");
    server.pc().happen("game-ends", &Value::Null).unwrap();
    eventually("the browser is over", async || running(&server).await == json!({})).await;
    assert_eq!(asked(&server), [""; 0]);
}
