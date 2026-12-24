use super::*;

// spec 05 R35, R37, R38
#[tokio::test]
async fn a_new_server_finds_the_games_of_the_former_one() {
    let server = console();
    launch(&server, game(&server, "nes/one.nes")).await;
    suspend(&server.app).await.unwrap();
    launch(&server, app("tv")).await;
    let before = running(&server).await;

    let again = started_again(&server);
    adopt(&again).await.unwrap();
    assert_eq!(serde_json::to_value(session(&again)).unwrap(), before);
    let mut client = again.events.subscribe();
    end(&again, RunId(2), Why::Closed).await.unwrap();
    let (_, over) = events_until(&mut client, "game:finished").await;
    assert_eq!(over["game_key"], "tv");
    // The numbers go on.
    let next = start(&again, plan("tv", "tv", PlanKind::App, None)).await.unwrap();
    assert_eq!(next, RunId(3));
}

// spec 05 R37
#[tokio::test]
async fn a_game_that_will_not_freeze_is_never_said_to_be_frozen() {
    let server = console();
    launch(&server, game(&server, "nes/one.nes")).await;
    let path = server.app.paths.config_file("session.json");
    let text = std::fs::read_to_string(&path).unwrap();
    let mut rows: Value = serde_json::from_str(&text).unwrap();
    let mut other = rows["sessions"][0].clone();
    other["session"] = json!(7);
    // Cut in the middle of a swap: both say that they are in front.
    rows["sessions"].as_array_mut().unwrap().push(other);
    std::fs::write(&path, rows.to_string()).unwrap();
    let again = started_again(&server);
    adopt(&again).await.unwrap();
    let view = session(&again);
    assert_eq!(view.front.unwrap().session, RunId(1));
    assert_eq!(view.background[0].session, RunId(7));
    assert_eq!(asked(&server), ["tree: resume", "tree: resume", "tree: suspend"]);

    // One that cannot be woken either is not said to run.
    server.pc().refuse("tree", true);
    let stuck = started_again(&server);
    adopt(&stuck).await.unwrap();
    let view = session(&stuck);
    assert_eq!((view.front, view.background.len()), (None, 2));
}

// spec 05 R35, R36
#[tokio::test]
async fn a_file_of_games_that_have_ended_is_taken_away() {
    let server = console();
    launch(&server, app("tv")).await;
    server.pc().happen("game-ends", &Value::Null).unwrap();
    let again = started_again(&server);
    adopt(&again).await.unwrap();
    assert_eq!(session(&again), Default::default());
    assert_eq!(file(&server), None);
}

#[tokio::test]
async fn the_file_follows_what_runs() {
    let server = console();
    assert_eq!(file(&server), None);
    launch(&server, game(&server, "nes/one.nes")).await;
    let written = file(&server).unwrap();
    assert_eq!((&written["game_key"], &written["state"]), (&json!("one.nes"), &json!("foreground")));
    assert_eq!(written["pgid"], written["sessions"][0]["pgid"]);
    suspend(&server.app).await.unwrap();
    assert_eq!(file(&server).unwrap()["state"], "background");
    end(&server.app, RunId(1), Why::Closed).await.unwrap();
    assert_eq!(file(&server), None);
}
