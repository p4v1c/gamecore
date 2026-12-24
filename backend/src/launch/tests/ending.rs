use std::time::Instant;

use super::*;
use crate::profiles::Placement;

// spec 05 R17
#[tokio::test]
async fn an_emulator_that_ends_as_it_starts_is_said_and_one_we_closed_is_not() {
    let server = console();
    let mut client = server.app.events.subscribe();
    let broken = || plan("nes", "a.nes", PlanKind::Game, Some(pack("nes", json!({}))));
    start(&server.app, broken()).await.unwrap();
    server.pc().happen("game-ends", &Value::Null).unwrap();
    crate::launch::ending::finish_the_dead(&server.app).await;
    let (_, failed) = events_until(&mut client, "game:failed").await;
    let sentence = "The NES emulator closed as it started. Try again, or install it again in Settings > \
                    Emulators & apps.";
    assert_eq!(failed["detail"], sentence);

    let run = start(&server.app, broken()).await.unwrap();
    end(&server.app, run, Why::Closed).await.unwrap();
    launch(&server, app("tv")).await;
    let (names, _) = events_until(&mut client, "game:started").await;
    assert!(!names.contains(&"game:failed".to_owned()), "{names:?}");
}

// spec 05 R20, R19
#[tokio::test]
async fn a_dead_game_holds_no_place_and_the_next_one_has_its_own_number() {
    let server = console();
    launch(&server, game(&server, "nes/one.nes")).await;
    server.pc().happen("game-ends", &Value::Null).unwrap();
    // Nobody has noticed yet.
    let mut client = server.app.events.subscribe();
    assert_eq!(launch(&server, game(&server, "nes/two.nes")).await.0, 200);
    let (names, started) = events_until(&mut client, "game:started").await;
    assert!(
        names.ends_with(&["game:finished".into(), "standby:exit".into(), "game:started".into()]),
        "{names:?}"
    );
    assert_eq!(started["session"], 2);
    // Late news of the first one ends nothing.
    end(&server.app, RunId(1), Why::Closed).await.unwrap();
    assert_eq!(running(&server).await["session"], 2);
}

// spec 05 R27, spec 04 R43
#[tokio::test]
async fn a_suspended_game_is_woken_to_be_closed() {
    let server = console();
    let retro = pack("nes", json!({"savesOnClose": true}));
    let run = start(&server.app, plan("nes", "a.nes", PlanKind::Game, Some(retro))).await.unwrap();
    suspend(&server.app).await.unwrap();
    let before = asked(&server).len();
    end(&server.app, run, Why::Closed).await.unwrap();
    assert_eq!(asked(&server)[before..], ["tree: resume", "tree: ask to close by CloseWindow"]);
    assert_eq!(running(&server).await, json!({}));
}

// spec 05 R28, R75; spec 04 R43, R44
#[tokio::test]
async fn only_an_emulator_that_saves_as_it_closes_is_asked_and_once() {
    let server = console();
    server.pc().happen("game-refuses-to-close", &json!({"refuses": true})).unwrap();
    let retro = pack("nes", json!({"savesOnClose": true}));
    let run = start(&server.app, plan("nes", "a.nes", PlanKind::Game, Some(retro.clone()))).await.unwrap();
    let start_of_close = Instant::now();
    let (one, two) = tokio::join!(end(&server.app, run, Why::Closed), end(&server.app, run, Why::Closed));
    one.unwrap();
    two.unwrap();
    assert!(start_of_close.elapsed() >= Duration::from_secs(3), "it was cut short");
    assert_eq!(asked(&server), ["tree: ask to close by CloseWindow", "tree: terminate"]);

    // A port runs without the emulator, and the others answer with a box no pad can press.
    let port = plan("nes", "a.sh", PlanKind::Port, Some(retro));
    let other = plan("nes", "b.nes", PlanKind::Game, Some(pack("nes", json!({}))));
    for quiet in [port, other] {
        let before = asked(&server).len();
        let run = start(&server.app, quiet).await.unwrap();
        end(&server.app, run, Why::Closed).await.unwrap();
        assert_eq!(asked(&server)[before..], ["tree: terminate"]);
    }
}

// spec 05 R29
#[tokio::test]
async fn a_late_save_is_waited_for_behind_the_interface_but_not_at_a_sleep() {
    let server = console();
    let late = json!({"lateSave": {"log": "x.log", "held": "a", "written": "b"}});
    let plan = || plan("ps1", "a.cue", PlanKind::Game, Some(pack("ps1", late.clone())));
    let run = start(&server.app, plan()).await.unwrap();
    end(&server.app, run, Why::Closed).await.unwrap();
    assert_eq!(asked(&server), ["game_windows: raise interface", "tree: terminate"]);
    let run = start(&server.app, plan()).await.unwrap();
    end(&server.app, run, Why::Sleep).await.unwrap();
    assert_eq!(asked(&server)[2..], ["tree: terminate"]);
}

// spec 05 R44; spec 05 R81
#[tokio::test]
async fn a_sleep_ends_every_game_in_the_time_it_has() {
    let server = console_on(Os::Windows);
    server.pc().happen("game-refuses-to-close", &json!({"refuses": true})).unwrap();
    let saves = pack("nes", json!({"savesOnClose": true}));
    start(&server.app, plan("nes", "a.nes", PlanKind::Game, Some(saves))).await.unwrap();
    suspend(&server.app).await.unwrap();
    launch(&server, app("tv")).await;
    let begin = Instant::now();
    assert_eq!(end_all(&server.app, Why::Sleep).await, []);
    // The whole of the fake Windows PC is 1.5 s.
    assert!(begin.elapsed() < Duration::from_millis(1500), "{:?}", begin.elapsed());
    assert_eq!(session(&server.app), Default::default());
    assert_eq!(file(&server), None);
}

// spec 05 R44
#[tokio::test]
async fn a_sleep_ends_what_runs_while_a_launch_is_still_prepared() {
    let server = console_on(Os::Windows);
    launch(&server, game(&server, "nes/one.nes")).await;
    suspend(&server.app).await.unwrap();
    // What a launch that waits for its pads holds.
    let tv = plan("tv", "tv", PlanKind::App, None);
    let claim = crate::launch::sessions::Sessions::claim(&server.app, &tv.game).unwrap();
    let (of_task, begin) = (server.app.clone(), Instant::now());
    let sweep = tokio::spawn(async move { end_all(&of_task, Why::Sleep).await });
    eventually("the game is over", async || session(&server.app).background.is_empty()).await;
    assert!(begin.elapsed() < Duration::from_millis(500), "{:?}", begin.elapsed());

    // It becomes a game in time, and is ended too.
    let env = Placement { run: claim.run, env: Vec::new() };
    crate::launch::spawn::start(&server.app, &claim, tv, env).await.unwrap();
    drop(claim);
    assert_eq!(sweep.await.unwrap(), []);
    assert_eq!(session(&server.app), Default::default());
}

// spec 05 R44
#[tokio::test]
async fn a_game_that_will_not_end_is_named_and_may_be_closed_again() {
    let server = console();
    launch(&server, app("tv")).await;
    server.pc().refuse("tree", true);
    assert_eq!(end_all(&server.app, Why::Sleep).await, [RunId(1)]);
    let (status, body) = ask(&server, "kill", json!(null)).await;
    assert_eq!(
        (status, &body["detail"]),
        (503, &json!("TV does not close. Restart the PC from the Power menu."))
    );
    server.pc().refuse("tree", false);
    assert_eq!(ask(&server, "kill", json!(null)).await.0, 200);
}

// spec 05 R30, spec 04 R47
#[tokio::test]
async fn the_settings_come_back_as_they_were_at_the_close() {
    let server = console();
    let file = server.folder.path().join("emu.cfg");
    std::fs::write(&file, "pad = new").unwrap();
    let kept = crate::launch::ending::KeptSettings::of_files(vec![file.clone()]);
    std::fs::write(&file, "pad = old").unwrap();
    kept.put_back(&server.app).await;
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "pad = new");
}

// spec 05 R26
#[tokio::test]
async fn seconds_suspended_are_not_played() {
    let server = console();
    launch(&server, app("tv")).await;
    suspend(&server.app).await.unwrap();
    let long = Duration::from_millis(1200);
    tokio::time::sleep(long).await;
    let ended = server.app.launch.sessions.begin_end(RunId(1)).unwrap();
    assert!(ended.played < long, "{:?}", ended.played);
}
