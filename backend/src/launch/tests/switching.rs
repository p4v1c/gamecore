use super::*;

// spec 05 R33
#[tokio::test]
async fn nothing_runs_and_everything_answers() {
    let server = console();
    assert_eq!(running(&server).await, json!({}));
    let empty = server.ask(axum::http::Method::POST, "/api/games/kill", &[], Vec::new()).await;
    assert_eq!(empty.json(), json!({"ok": true}));
    assert_eq!(ask(&server, "kill", json!({"session": 9})).await, (200, json!({"ok": true})));
    assert_eq!(ask(&server, "background", json!(null)).await, (409, json!({"detail": "Nothing is running"})));
    let nothing = (409, json!({"detail": "Nothing is in the background"}));
    assert_eq!(ask(&server, "foreground", json!(null)).await, nothing);
    assert_eq!(ask(&server, "interface", json!(null)).await, (200, json!({"ok": true})));
}

// spec 05 R22
#[tokio::test]
async fn a_suspended_game_comes_back_when_it_is_chosen_again() {
    let server = console();
    let started = launch(&server, game(&server, "nes/one.nes")).await;
    assert_eq!(started, (200, json!({"ok": true, "game_key": "one.nes", "resumed": false})));
    let mut client = server.app.events.subscribe();
    let (_, held) = ask(&server, "background", json!(null)).await;
    assert_eq!(held["background"][0]["state"], "background");
    assert!(held.get("game_key").is_none());
    let (_, told) = events_until(&mut client, "game:backgrounded").await;
    assert_eq!((&told["session"], &told["state_snapshot"]["background"]), (&json!(1), &held["background"]));

    let other = "Another game is still running (one.nes). Close it before starting a different game";
    assert_eq!(launch(&server, game(&server, "nes/two.nes")).await, (409, json!({"detail": other})));
    // The same name on another console is another game.
    assert_eq!(launch(&server, game(&server, "snes/one.nes")).await.0, 409);
    assert_eq!(launch(&server, app("tv")).await.0, 200);

    // An application gives its place to the game that comes back.
    suspend(&server.app).await.unwrap();
    let (status, back) = launch(&server, game(&server, "nes/one.nes")).await;
    assert_eq!((status, &back["resumed"], &back["session"]), (200, &json!(true), &json!(1)));
    assert_eq!(back["background"][0]["game_key"], "tv");
    let (names, _) = events_until(&mut client, "game:foregrounded").await;
    assert!(!names.contains(&"game:failed".to_owned()));
}

#[tokio::test]
async fn bringing_one_back_freezes_the_one_in_front() {
    let server = console();
    launch(&server, game(&server, "nes/one.nes")).await;
    suspend(&server.app).await.unwrap();
    launch(&server, app("tv")).await;
    let mut client = server.app.events.subscribe();
    let (_, swapped) = ask(&server, "foreground", json!({"session": 1})).await;
    assert_eq!(
        (&swapped["game_key"], &swapped["background"][0]["game_key"]),
        (&json!("one.nes"), &json!("tv"))
    );
    let (names, _) = events_until(&mut client, "game:foregrounded").await;
    assert!(names.ends_with(&["game:backgrounded".into(), "game:foregrounded".into()]), "{names:?}");
    // Without a number, the one suspended last.
    suspend(&server.app).await.unwrap();
    let (_, back) = ask(&server, "foreground", json!({})).await;
    assert_eq!(back["game_key"], "one.nes");
}

// spec 05 R25
#[tokio::test]
async fn windows_shows_the_interface_before_it_freezes_and_linux_after() {
    for (system, order) in [
        (Os::Windows, ["game_windows: raise interface", "tree: suspend"]),
        (Os::Linux, ["tree: suspend", "game_windows: raise interface"]),
    ] {
        let server = console_on(system);
        launch(&server, app("tv")).await;
        suspend(&server.app).await.unwrap();
        assert_eq!(asked(&server), order);
    }
}

// spec 05 R24, R25
#[tokio::test]
async fn a_suspend_that_fails_leaves_the_game_on_the_screen() {
    let server = console_on(Os::Windows);
    launch(&server, game(&server, "nes/one.nes")).await;
    server.pc().refuse("tree", true);
    let refused = (409, json!({"detail": "That session could not be suspended"}));
    assert_eq!(ask(&server, "background", json!(null)).await, refused);
    assert_eq!(running(&server).await["state"], "foreground");
    assert!(server.pc().calls().ends_with(&["game_windows: activate".into()]));
    server.pc().refuse("tree", false);
    suspend(&server.app).await.unwrap();
}

// spec 05 R24, R25
#[tokio::test]
async fn a_swap_that_fails_destroys_neither_game() {
    let server = console();
    launch(&server, game(&server, "nes/one.nes")).await;
    suspend(&server.app).await.unwrap();
    launch(&server, app("tv")).await;
    server.pc().refuse("tree", true);
    let refused = (409, json!({"detail": "The running session could not be suspended"}));
    assert_eq!(ask(&server, "foreground", json!(null)).await, refused);
    let after = running(&server).await;
    assert_eq!((&after["game_key"], &after["background"][0]["game_key"]), (&json!("tv"), &json!("one.nes")));
}

// spec 05 R25
#[tokio::test]
async fn a_failed_resume_puts_the_app_back_in_front() {
    let server = console();
    launch(&server, game(&server, "nes/one.nes")).await;
    suspend(&server.app).await.unwrap();
    launch(&server, app("tv")).await;
    // The game stays frozen, the application does not.
    server.pc().happen("resume-refuses", &json!({"times": 1})).unwrap();
    let mut client = server.app.events.subscribe();
    let refused = (409, json!({"detail": "That session could not be resumed"}));
    assert_eq!(ask(&server, "foreground", json!(null)).await, refused);
    let after = running(&server).await;
    assert_eq!((&after["game_key"], &after["background"][0]["game_key"]), (&json!("tv"), &json!("one.nes")));
    let (_, told) = events_until(&mut client, "game:foregrounded").await;
    assert_eq!(told["game_key"], "tv");
    assert!(server.pc().calls().ends_with(&["tree: resume".into(), "game_windows: activate".into()]));
}

// spec 05 R34
#[tokio::test]
async fn a_suspend_never_ends_the_game() {
    let server = console();
    launch(&server, game(&server, "nes/one.nes")).await;
    suspend(&server.app).await.unwrap();
    assert!(suspend(&server.app).await.is_err());
    assert_eq!(running(&server).await["background"][0]["game_key"], "one.nes");
    assert!(!asked(&server).contains(&"tree: terminate".to_owned()));
}

// spec 09 R88
#[tokio::test]
async fn the_browser_closes_itself_and_is_never_suspended() {
    let server = console();
    let watching = server.app.clone();
    tokio::spawn(async move { crate::server::run_tasks(&watching).await });
    launch(&server, app("web")).await;
    let pc = server.pc();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(300)).await;
        pc.happen("game-ends", &Value::Null).unwrap();
    });
    suspend(&server.app).await.unwrap();
    assert_eq!(running(&server).await, json!({}));
    assert_eq!(asked(&server), [""; 0]);
}

// spec 09 R92
#[tokio::test]
async fn who_has_the_screen_gets_the_front() {
    let server = console();
    launch(&server, app("tv")).await;
    assert_eq!(ask(&server, "interface", json!(null)).await, (200, json!({"ok": true})));
    assert!(server.pc().calls().contains(&"game_windows: activate".into()));
    suspend(&server.app).await.unwrap();
    crate::launch::clear_screen(&server.app).await;
    assert!(server.pc().calls().ends_with(&["game_windows: minimise".into()]));
}
