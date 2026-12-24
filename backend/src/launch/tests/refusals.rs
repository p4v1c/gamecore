use axum::http::Method;

use super::*;
use crate::{packs::UsbDevice, server::run_tasks};

#[tokio::test]
async fn others_are_told_why_nothing_may_start_now() {
    let server = console();
    let check = || crate::launch::check_free(&server.app).map_err(|error| error.words());
    assert_eq!(check(), Ok(()));
    let game = plan("nes", "a.nes", PlanKind::Game, None).game;
    let claim = crate::launch::sessions::Sessions::claim(&server.app, &game).unwrap();
    // Not in the list yet, but its saves are being placed.
    assert_eq!(session(&server.app), Default::default());
    assert_eq!(check(), Err("A game is still starting".into()));
    drop(claim);
    crate::launch::close_gate(&server.app, "The box is going to sleep.");
    assert_eq!(check(), Err("The box is going to sleep.".into()));
    crate::launch::open_gate(&server.app);
    assert_eq!(check(), Ok(()));
}

// spec 05 R1
#[tokio::test]
async fn of_two_presses_at_once_one_starts() {
    let server = console();
    let (one, two) = tokio::join!(
        launch(&server, game(&server, "nes/one.nes")),
        launch(&server, game(&server, "nes/two.nes"))
    );
    let mut codes = [one.0, two.0];
    codes.sort_unstable();
    assert_eq!(codes, [200, 409]);
    let spawned = server.pc().calls().iter().filter(|call| call.contains("spawn")).count();
    assert_eq!(spawned, 1);
}

// spec 05 R1, R9, R16
#[tokio::test]
async fn a_program_that_is_missing_is_said_and_frees_the_place() {
    let server = console();
    let mut client = server.app.events.subscribe();
    let sentence =
        "Gone could not start: its program is missing. Install it again in Settings > Emulators & apps.";
    assert_eq!(launch(&server, app("gone")).await, (503, json!({"detail": sentence})));
    let (_, told) = events_until(&mut client, "game:failed").await;
    assert_eq!(told, json!({"game_key": "gone", "system_id": "gone", "detail": sentence}));
    assert!(server.pc().calls().contains(&"desktop_access: forget".to_owned()));
    assert_eq!(file(&server), None);
    assert_eq!(launch(&server, app("tv")).await.0, 200);
}

// spec 05 R5
#[tokio::test]
async fn an_unknown_system_changes_nothing() {
    let server = console();
    assert_eq!(launch(&server, app("nothing")).await, (404, json!({"detail": "System not found"})));
    assert_eq!(launch(&server, app("../nes")).await.0, 404);
    assert_eq!(launch(&server, json!({})).await.0, 422);
    assert!(server.pc().calls().is_empty(), "{:?}", server.pc().calls());
}

#[tokio::test]
async fn only_a_file_of_its_own_console_starts() {
    let server = console();
    let refused = |path: String| json!({"system_id": "nes", "rom_path": path});
    let outside = json!({"detail": "ROM path is outside the system's ROMs directory"});
    let snes = rom(&server, "snes/one.nes").display().to_string();
    for path in
        [snes, rom(&server, "nes/../snes/one.nes").display().to_string(), "one.nes".into(), r"\\pc\a".into()]
    {
        assert_eq!(launch(&server, refused(path.clone())).await, (403, outside.clone()), "{path}");
    }
    let bare = json!({"system_id": "bare", "rom_path": "/x"});
    assert_eq!(launch(&server, bare).await, (400, json!({"detail": "System has no ROMs path configured"})));
}

// spec 05 R9, R10
#[tokio::test]
async fn a_game_whose_disk_was_pulled_is_refused_with_a_sentence() {
    let server = console();
    let mut client = server.app.events.subscribe();
    let detail = "gone is not there any more. If it is on a USB disk, plug the disk in again.";
    let answer = launch(&server, game(&server, "nes/disk/gone.nes")).await;
    assert_eq!(answer, (424, json!({"detail": detail})));
    let (names, told) = events_until(&mut client, "game:failed").await;
    // spec 08 R16: on a dark TV nobody would read why.
    assert_eq!((&names[0], &told["detail"]), (&"standby:exit".into(), &json!(detail)));
    assert!(!server.pc().calls().iter().any(|call| call.contains("spawn")));
}

// spec 05 R42
#[tokio::test]
async fn nothing_starts_where_nobody_can_see_it() {
    let server = console_on(Os::Windows);
    server.pc().happen("signed-out", &Value::Null).unwrap();
    let (status, body) = launch(&server, game(&server, "nes/one.nes")).await;
    assert_eq!(status, 503);
    assert_eq!(body["detail"], "Nobody is logged on to the TV. Sign in on the PC, then try again.");
}

// spec 05 R21
#[tokio::test]
async fn the_programs_that_live_at_once_are_counted() {
    let server = console();
    // The fake PC has 8 GiB: two.
    assert_eq!(launch(&server, game(&server, "nes/one.nes")).await.0, 200);
    suspend(&server.app).await.unwrap();
    assert_eq!(launch(&server, app("tv")).await.0, 200);
    suspend(&server.app).await.unwrap();
    let mut client = server.app.events.subscribe();
    let detail = "2 games and apps are already open (one.nes, tv). Close one first.";
    assert_eq!(launch(&server, app("web")).await, (409, json!({"detail": detail})));
    assert_eq!(events_until(&mut client, "game:failed").await.1["detail"], detail);
    let sessions = crate::launch::sessions::Sessions::new(&server.app.paths);
    assert_eq!(sessions.most(|| Some(16 << 30)), 3);
    assert_eq!(sessions.most(|| panic!("asked twice")), 3);
}

// spec 05 R44
#[tokio::test]
async fn a_closed_gate_refuses_with_its_sentence() {
    let server = console();
    crate::launch::close_gate(&server.app, "The PC is going to sleep");
    let refused = (409, json!({"detail": "The PC is going to sleep"}));
    assert_eq!(launch(&server, app("tv")).await, refused);
    crate::launch::open_gate(&server.app);
    assert_eq!(launch(&server, app("tv")).await.0, 200);
}

// spec 05 R6, spec 08 R84
#[tokio::test]
async fn a_missing_accessory_is_said_and_the_game_starts() {
    let server = console();
    let mut with_usb = Pack::clone(&pack("wii", json!({})));
    let device = |vid_pid: &str| UsbDevice {
        vid_pid: vid_pid.into(),
        class: crate::packs::UsbClass::Adapter,
        label: Some("Adapter".into()),
        note: "Plug it in.".into(),
        udev_rule: None,
    };
    // The first one is plugged in the fake PC.
    with_usb.usb = vec![device("057E:0337"), device("1111:2222")];
    let mut client = server.app.events.subscribe();
    start(&server.app, plan("wii", "a.iso", PlanKind::Game, Some(Arc::new(with_usb)))).await.unwrap();
    let (_, told) = events_until(&mut client, "game:notice").await;
    assert_eq!(told["detail"], "WII: Adapter (1111:2222) is not plugged in. Plug it in.");
    assert_eq!(running(&server).await["game_key"], "a.iso");
}

// spec 05 R57
#[tokio::test]
async fn a_launch_says_what_it_does_in_order() {
    let server = console();
    let mut client = server.app.events.subscribe();
    let watching = server.app.clone();
    tokio::spawn(async move { run_tasks(&watching).await });
    let run =
        start(&server.app, plan("nes", "a.nes", PlanKind::Game, Some(pack("nes", json!({}))))).await.unwrap();
    let (names, shown) = events_until(&mut client, "game:presented").await;
    assert_eq!(names, ["standby:exit", "game:loading", "game:started", "game:presented"]);
    assert_eq!(shown, json!({"game_key": "a.nes", "system_id": "nes", "session": run, "window": true}));
    let (_, ready) = events_until(&mut client, "game:ready").await;
    assert_eq!(ready["reason"], "painted");
    // It leaves by itself, long after a crash at the start would.
    server.pc().happen("game-ends", &Value::Null).unwrap();
    let (_, over) = events_until(&mut client, "game:finished").await;
    assert_eq!((&over["session"], &over["elapsed"]), (&json!(run), &json!(0)));
    assert_eq!(running(&server).await, json!({}));
    assert_eq!(file(&server), None);
}

// spec 05 R65
#[tokio::test]
async fn a_command_file_of_mame_is_held_before_it_starts_and_may_only_name_a_game() {
    let server = console();
    let file = rom(&server, "nes/pong.cmd");
    std::fs::write(&file, "pong -cart pong.bin").unwrap();
    assert_eq!(launch(&server, game(&server, "nes/pong.cmd")).await.0, 200);
    let calls = server.pc().calls();
    let at = |what: &str| calls.iter().position(|call| call.contains(what)).unwrap();
    assert!(at("ports: hold") < at("processes: spawn"), "{calls:?}");
    end(&server.app, RunId(1), Why::Closed).await.unwrap();

    std::fs::write(&file, "pong -autoboot_script evil.lua").unwrap();
    let (status, body) = launch(&server, game(&server, "nes/pong.cmd")).await;
    assert_eq!((status, &body["detail"]), (403, &json!("pong.cmd asks MAME for more than a game")));
}

// spec 05 R57
#[tokio::test]
async fn a_game_that_ended_without_a_window_gets_no_screen() {
    let server = console();
    server.pc().happen("no-window", &json!({"noWindow": true})).unwrap();
    let mut client = server.app.events.subscribe();
    let watching = server.app.clone();
    tokio::spawn(async move { run_tasks(&watching).await });
    start(&server.app, plan("nes", "a.nes", PlanKind::Game, None)).await.unwrap();
    server.pc().happen("game-ends", &Value::Null).unwrap();
    let (names, _) = events_until(&mut client, "game:finished").await;
    assert!(!names.contains(&"game:presented".to_owned()), "{names:?}");

    // Nor one that takes its time to end: the interface would hide for a game that is about to be gone.
    server.pc().happen("game-refuses-to-close", &json!({"refuses": true})).unwrap();
    let saves = pack("nes", json!({"savesOnClose": true}));
    let run = start(&server.app, plan("nes", "b.nes", PlanKind::Game, Some(saves))).await.unwrap();
    end(&server.app, run, Why::Closed).await.unwrap();
    let (names, _) = events_until(&mut client, "game:finished").await;
    assert!(!names.contains(&"game:presented".to_owned()), "{names:?}");
}

// spec 04 R5; the place of a launch is taken before its saves are placed and before `session` shows it
#[tokio::test]
async fn nobody_changes_profile_while_a_launch_is_prepared() {
    let server = console();
    let first = server.get("/api/profiles/active").await.json()["id"].as_str().unwrap().to_owned();
    let path = format!("/api/profiles/{first}");
    server.ask(Method::PATCH, &path, &[], json!({"name": "Maple"}).to_string().into()).await;
    let second = server.post("/api/profiles", json!({"name": "Robin"})).await.json()["id"].clone();
    let switch = json!({"id": second}).to_string();
    let delete = format!("/api/profiles/{}", second.as_str().unwrap());

    let game = plan("nes", "one.nes", PlanKind::Game, None).game;
    let claim = crate::launch::sessions::Sessions::claim(&server.app, &game).unwrap();
    for (method, path, body) in [
        (Method::PUT, "/api/profiles/active", switch.clone()),
        (Method::DELETE, delete.as_str(), String::new()),
    ] {
        let refused = server.ask(method, path, &[], body.into()).await;
        assert_eq!(
            (refused.status.as_u16(), refused.json()["detail"].clone()),
            (409, json!("A game is still starting"))
        );
    }
    assert_eq!(server.get("/api/profiles/active").await.json()["id"], json!(first));
    drop(claim);
    let switched = server.ask(Method::PUT, "/api/profiles/active", &[], switch.into()).await;
    assert_eq!((switched.status.as_u16(), &switched.json()["id"]), (200, &second));
}

// The next server would not know of the game: a second one would start beside it, on the same saves.
#[tokio::test]
async fn a_game_that_cannot_be_written_down_does_not_start() {
    let server = console();
    let path = server.app.paths.config_file("session.json");
    // Something no file can take the place of, on both systems.
    std::fs::create_dir_all(path.join("in the way")).unwrap();
    let (status, body) = launch(&server, app("tv")).await;
    assert_eq!(status, 503);
    assert_eq!(body["detail"], "TV could not start: GameCore cannot write on its disk. It may be full.");
    assert!(!server.pc().calls().iter().any(|call| call.contains("spawn")));
    std::fs::remove_dir_all(&path).unwrap();
    assert_eq!(launch(&server, app("tv")).await.0, 200);
}
