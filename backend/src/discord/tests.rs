//! Discord over a game: what is suspended, what comes back, and what survives.

mod console;

use std::{
    fs,
    io::{Read, Write},
    net::TcpStream,
    sync::atomic::Ordering,
    time::{Duration, Instant},
};

use axum::http::StatusCode;
use platform::Os;
use serde_json::{Value, json};

use super::{
    close, hide, is_open,
    screen::{self, SHOW, show},
    state, switches, toggle,
    window::Window,
};
use crate::{
    foundation::{Error, errors::Result},
    launch::{self, Why},
    settings::audio::settle,
};
use console::{Console, Script, ZELDA};

/// For something that must not happen to happen.
const A_WHILE: Duration = Duration::from_millis(300);
/// Far more than it takes, on a PC that is busy.
const SOON: Duration = Duration::from_secs(10);

fn status(answer: &Result<Value>) -> u16 {
    match answer {
        Ok(_) => 200,
        Err(Error::Refused { status, .. }) => status.as_u16(),
        Err(Error::Failed(cause)) => panic!("{cause:#}"),
    }
}

// Over a game, and back.

// spec 09 R65
#[tokio::test]
async fn the_game_is_suspended_under_it_and_comes_back() {
    let console = Console::over_a_game().await;
    toggle(&console.app).await.unwrap();
    assert!(is_open(&console.app));
    assert_eq!(console.behind(), [ZELDA]);
    let before = console.pc().calls().len();
    toggle(&console.app).await.unwrap();
    assert!(!is_open(&console.app));
    assert_eq!(console.front(), Some(ZELDA));
    console.until("the order to hide", |console| console.orders().len() == 2).await;
    assert_eq!(console.orders(), ["show", "hide"]);
    assert_eq!(console.announced(), [true, false]);
    let calls = console.pc().calls().split_off(before);
    assert!(!calls.iter().any(|call| call.contains("raise interface")), "the game is there: {calls:?}");
}

// spec 09 R66
#[tokio::test]
async fn the_interface_is_in_front_before_discord_hides() {
    let console = Console::over_a_game().await;
    show(&console.app, SHOW).await.unwrap();
    // A PC that refuses must not keep Discord on the screen either.
    console.pc().refuse("game_windows", true);
    hide(&console.app).await;
    assert!(!is_open(&console.app));
    assert_eq!(console.pc().calls().last().unwrap(), "game_windows: raise interface");
}

// spec 09 R66
#[tokio::test]
async fn discord_stays_until_the_interface_is_in_front() {
    let console = Console::over_a_game().await;
    show(&console.app, SHOW).await.unwrap();
    let held = console.hold_windows();
    let app = console.app.clone();
    let hiding = tokio::spawn(async move { hide(&app).await });
    tokio::time::sleep(A_WHILE).await;
    assert_eq!(console.orders(), ["show"], "nothing is in front yet");
    drop(held);
    hiding.await.unwrap();
    console.until("the order to hide", |console| console.orders() == ["show", "hide"]).await;
}

// Windows: Discord is the program of the interface, whose level is always 100.
#[tokio::test]
async fn a_muted_discord_stays_muted_while_it_hides() {
    let console = Console::ready_on(Os::Windows).await;
    show(&console.app, SHOW).await.unwrap();
    let voices = json!({"name": "voices", "process": 1, "sound_id": "interface"});
    console.pc().happen("plays", &voices).unwrap();
    let quiet = json!({"app": "discord", "volume": 20, "muted": true});
    assert_eq!(console.ask("POST", "/api/settings/audio/app", quiet.clone()).await.0, StatusCode::OK);
    let held = console.hold_windows();
    let app = console.app.clone();
    let hiding = tokio::spawn(async move { hide(&app).await });
    tokio::time::sleep(A_WHILE).await;
    settle(&console.app).unwrap();
    let level = console.app.machine.audio.streams().unwrap()[0].level;
    assert_eq!((level.percent, level.muted), (20, true));
    assert_eq!(console.ask("GET", "/api/settings/audio/apps", json!(null)).await.1[0]["id"], "discord");
    assert_eq!(console.ask("POST", "/api/settings/audio/app", quiet).await.0, StatusCode::OK);
    assert!(!hiding.is_finished(), "it was still hiding");
    drop(held);
    hiding.await.unwrap();
}

// spec 09 R67
#[tokio::test]
async fn the_interface_lets_go_of_the_pad_before_the_game_stops_covering_it() {
    let console = Console::over_a_game().await;
    show(&console.app, SHOW).await.unwrap();
    let events = console.events();
    let place = |name: &str| events.iter().position(|event| event["event"] == name).unwrap();
    let (opened, frozen) = (place("discord:state"), place("game:backgrounded"));
    assert_eq!(events[opened]["data"]["open"], true);
    assert!(opened < frozen, "{events:?}");
}

// spec 09 R68
#[tokio::test]
async fn a_call_outlives_the_trip_back_to_the_game() {
    let console = Console::over_a_game().await;
    for _ in 0..2 {
        show(&console.app, SHOW).await.unwrap();
        screen::hide(&console.app, true).await;
    }
    assert_eq!(console.started().len(), 1);
    assert!(console.started()[0].is_alive());
}

// spec 09 R69
#[tokio::test]
async fn only_the_game_that_was_under_it_comes_back() {
    let console = Console::without_a_game().await;
    let other = console.play("other").await;
    launch::suspend(&console.app).await.unwrap();
    let zelda = console.play("zelda").await;
    show(&console.app, SHOW).await.unwrap();
    assert_eq!(console.front(), None);
    toggle(&console.app).await.unwrap();
    assert_eq!((console.front(), console.behind()), (Some(zelda), vec![other]));

    show(&console.app, SHOW).await.unwrap();
    // The game has ended meanwhile.
    launch::end(&console.app, zelda, Why::Closed).await.unwrap();
    toggle(&console.app).await.unwrap();
    assert_eq!((console.front(), console.behind()), (None, vec![other]));
    assert!(!is_open(&console.app));
}

// spec 09 R69
#[tokio::test]
async fn asked_to_close_by_its_window_it_leaves_the_game_suspended() {
    let console = Console::over_a_game().await;
    console.script(Script { says: vec!["shown", "close"], ..Script::default() });
    show(&console.app, SHOW).await.unwrap();
    console.until("Discord closing", |console| !is_open(&console.app)).await;
    assert_eq!((console.front(), console.behind()), (None, vec![ZELDA]));
}

// spec 09 R70
#[tokio::test]
async fn its_window_is_raised_once_it_is_up() {
    let console = Console::without_a_game().await;
    show(&console.app, SHOW).await.unwrap();
    assert_eq!(console.pc().calls(), ["game_windows: activate"]);
}

// Who may answer.

// spec 09 R70
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_the_program_that_was_started_is_heard() {
    let console = Console::over_a_game().await;
    console.script(Script { calls_after: Some(Duration::from_millis(800)), ..Script::default() });
    let app = console.app.clone();
    let opening = tokio::spawn(async move { show(&app, SHOW).await });
    console.until("the start", |console| !console.started().is_empty()).await;
    let port = console.started()[0].port.load(Ordering::SeqCst) as u16;
    // One that says nothing holds nobody up.
    let _silent = TcpStream::connect(("127.0.0.1", port)).unwrap();
    for said in [&b"POST / HTTP/1.1\r\n\r\nshown\n"[..], b"\xff\xfe\nshown\n", b"\nshown\n"] {
        let mut stranger = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stranger.set_read_timeout(Some(SOON)).unwrap();
        stranger.write_all(said).unwrap();
        let heard = stranger.read(&mut [0; 8]);
        assert!(!matches!(heard, Ok(1..)), "hung up on, not answered");
    }
    assert!(!opening.is_finished());
    assert_eq!(opening.await.unwrap().unwrap()["open"], true);
    assert!(TcpStream::connect(("127.0.0.1", port)).is_err(), "the port is closed once it has called");
}

// When it goes wrong, the player gets the screen back.

// spec 09 R71
#[tokio::test]
async fn a_crash_gives_the_game_back() {
    let console = Console::over_a_game().await;
    show(&console.app, SHOW).await.unwrap();
    console.started()[0].crash();
    console.until("the crash being noticed", |console| !is_open(&console.app)).await;
    assert_eq!(console.front(), Some(ZELDA));
    show(&console.app, SHOW).await.unwrap();
    assert_eq!(console.started().len(), 2, "the next opening starts afresh");
}

// spec 09 R71
#[tokio::test]
async fn a_window_that_never_comes_gives_the_game_back() {
    let console = Console::over_a_game().await;
    console.script(Script { says: vec![], ..Script::default() });
    let refused = show(&console.app, Duration::from_millis(300)).await;
    assert_eq!(status(&refused), 503);
    assert_eq!(console.front(), Some(ZELDA));
    assert!(!is_open(&console.app));
    assert!(!console.started()[0].is_alive(), "stuck once, it would be stuck the next time too");

    console.script(Script::default());
    assert_eq!(show(&console.app, SHOW).await.unwrap()["open"], true);
}

// spec 09 R71
#[tokio::test]
async fn a_program_that_dies_before_its_window_is_an_error() {
    let console = Console::over_a_game().await;
    console.script(Script { dies_when_shown: true, ..Script::default() });
    let begin = Instant::now();
    assert_eq!(status(&show(&console.app, SHOW).await), 503);
    assert!(begin.elapsed() < SHOW, "Settings waits for this answer");
    assert_eq!(console.front(), Some(ZELDA));
    assert!(!is_open(&console.app));
}

// spec 09 R71
#[tokio::test]
async fn it_is_said_to_have_died_once_the_screen_is_given_back() {
    let console = Console::without_a_game().await;
    console.script(Script { dies_when_shown: true, ..Script::default() });
    let held = console.hold_windows();
    let app = console.app.clone();
    let opening = tokio::spawn(async move { show(&app, SHOW).await });
    console.until("the crash", |console| console.started().first().is_some_and(|one| !one.is_alive())).await;
    // It is looked at twice a second.
    tokio::time::sleep(Duration::from_millis(500) + A_WHILE).await;
    assert!(!opening.is_finished(), "Discord still has the screen");
    drop(held);
    assert_eq!(status(&opening.await.unwrap()), 503);
    assert!(!is_open(&console.app));
}

// spec 09 R71
#[tokio::test]
async fn a_crash_that_leaves_a_child_behind_gives_the_game_back() {
    let console = Console::over_a_game().await;
    console.script(Script { leaves_a_child: true, ..Script::default() });
    show(&console.app, SHOW).await.unwrap();
    console.until("the crash being noticed", |console| !is_open(&console.app)).await;
    assert_eq!(console.front(), Some(ZELDA));
    console.script(Script::default());
    show(&console.app, SHOW).await.unwrap();
    assert!(console.started()[0].was_killed.load(Ordering::SeqCst), "two of them never share a profile");
    assert_eq!(console.started().len(), 2);
}

#[tokio::test]
async fn the_end_of_a_former_program_does_not_touch_the_new_one() {
    let console = Console::over_a_game().await;
    show(&console.app, SHOW).await.unwrap();
    let former = Window::start(&console.app).await.unwrap();
    screen::gone(&console.app, &former).await;
    assert!(is_open(&console.app));
    assert_eq!(console.behind(), [ZELDA]);
}

// spec 09 R72
#[tokio::test]
async fn a_disk_that_refuses_does_not_stop_the_listening() {
    let console = Console::over_a_game().await;
    console.script(Script { says: vec!["shown", "account in", "close"], ..Script::default() });
    // Nothing can be renamed over a folder that is not empty.
    let file = console.folder.path().join("data/config/discord.json");
    show(&console.app, SHOW).await.unwrap();
    console.until("the request to close", |console| !is_open(&console.app)).await;
    assert_eq!(state(&console.app)["signed_in"], true);

    console.script(Script { says: vec!["shown", "account out", "close"], ..Script::default() });
    close(&console.app, SOON).await;
    fs::remove_file(&file).unwrap();
    fs::create_dir_all(file.join("in the way")).unwrap();
    // Switched on as far as anybody knows: the last good value is kept.
    show(&console.app, SHOW).await.unwrap();
    console.until("the request to close", |console| !is_open(&console.app)).await;
    assert_eq!(state(&console.app)["signed_in"], true, "what is not on the disk is not said");
}

// spec 09 R73
#[tokio::test]
async fn an_install_without_the_browser_says_so_and_gives_the_game_back() {
    let console = Console::over_a_game().await;
    fs::remove_file(console.folder.path().join("program/shell/GameCore")).unwrap();
    let refused = show(&console.app, SHOW).await;
    assert_eq!(status(&refused), 424);
    assert!(refused.unwrap_err().words().ends_with("Update GameCore."));
    assert_eq!(console.front(), Some(ZELDA));
    assert_eq!(console.announced(), [true, false]);
}

// spec 09 R74
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn holding_the_button_again_cancels_a_slow_start() {
    let console = Console::over_a_game().await;
    console.script(Script { says: vec![], ..Script::default() });
    let app = console.app.clone();
    let opening = tokio::spawn(async move { show(&app, SHOW).await });
    console.until("the order to show", |console| console.orders() == ["show"]).await;
    toggle(&console.app).await.unwrap();
    assert_eq!(opening.await.unwrap().unwrap()["open"], false);
}

// spec 09 R74
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancelled_before_it_called_back_it_stays_hidden() {
    let console = Console::over_a_game().await;
    console.script(Script { calls_after: Some(Duration::from_millis(500)), ..Script::default() });
    let app = console.app.clone();
    let opening = tokio::spawn(async move { show(&app, SHOW).await });
    console.until("the start", |console| !console.started().is_empty()).await;
    toggle(&console.app).await.unwrap();
    assert_eq!(opening.await.unwrap().unwrap()["open"], false);
    tokio::time::sleep(Duration::from_millis(800)).await;
    show(&console.app, SHOW).await.unwrap();
    assert_eq!(console.orders(), ["show"], "only the second opening");
}

// spec 09 R74
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_window_that_comes_after_the_cancel_is_not_raised() {
    let console = Console::without_a_game().await;
    console.script(Script { answers_after: A_WHILE, ..Script::default() });
    let app = console.app.clone();
    let opening = tokio::spawn(async move { show(&app, SHOW).await });
    console.until("the order to show", |console| console.orders() == ["show"]).await;
    toggle(&console.app).await.unwrap();
    assert_eq!(opening.await.unwrap().unwrap()["open"], false);
    // Heard after it has said that its window is up.
    console.until("the order to hide", |console| console.orders().len() == 2).await;
    tokio::time::sleep(A_WHILE).await;
    assert_eq!(console.pc().calls(), ["game_windows: raise interface"], "it would cover the interface");
}

// spec 09 R75
#[tokio::test]
async fn a_game_that_starts_takes_the_screen() {
    let console = Console::over_a_game().await;
    show(&console.app, SHOW).await.unwrap();
    let other = console.play("other").await;
    assert!(!is_open(&console.app), "one pad, one screen");
    assert_eq!((console.front(), console.behind()), (Some(other), vec![ZELDA]));
}

// spec 09 R75
#[tokio::test]
async fn it_does_not_open_while_the_pc_goes_to_sleep() {
    let console = Console::over_a_game().await;
    launch::close_gate(&console.app, "The PC is going to sleep");
    let refused = show(&console.app, SHOW).await;
    assert_eq!(status(&refused), 409);
    assert_eq!(refused.unwrap_err().words(), "The PC is going to sleep");
    assert!(console.started().is_empty() && console.announced().is_empty());
    assert_eq!(console.front(), Some(ZELDA));
    launch::open_gate(&console.app);
    assert_eq!(show(&console.app, SHOW).await.unwrap()["open"], true);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn who_stops_waiting_does_not_leave_half_a_move() {
    let console = Console::over_a_game().await;
    console.script(Script { calls_after: Some(Duration::from_millis(300)), ..Script::default() });
    // As the page that asks is left.
    let left = tokio::time::timeout(Duration::from_millis(50), toggle(&console.app)).await;
    assert!(left.is_err());
    console.until("the window", |console| console.orders() == ["show"]).await;
    assert!(is_open(&console.app));
}

// The switch and the account.

// spec 09 R76
#[tokio::test]
async fn switched_off_the_button_does_nothing() {
    let console = Console::over_a_game().await;
    console.switch(false).await;
    console.announced();
    toggle(&console.app).await.unwrap();
    assert_eq!(console.front(), Some(ZELDA));
    assert!(console.announced().is_empty() && console.started().is_empty());
}

// spec 09 R76
#[tokio::test]
async fn switching_off_ends_the_program_and_gives_the_game_back() {
    let console = Console::over_a_game().await;
    show(&console.app, SHOW).await.unwrap();
    let state = console.switch(false).await;
    assert_eq!(state, json!({"enabled": false, "signed_in": false, "open": false}));
    let program = &console.started()[0];
    assert!(!program.is_alive());
    assert!(!program.was_killed.load(Ordering::SeqCst), "its line was cut, so it could save");
    assert_eq!(console.front(), Some(ZELDA));
}

// spec 09 R77
#[tokio::test]
async fn signing_in_is_remembered_and_announced() {
    let console = Console::over_a_game().await;
    console.script(Script { says: vec!["shown", "account in", "account in"], ..Script::default() });
    show(&console.app, SHOW).await.unwrap();
    console.until("the sign-in", |console| state(&console.app)["signed_in"] == true).await;
    let text = fs::read_to_string(console.folder.path().join("data/config/discord.json")).unwrap();
    assert_eq!(serde_json::from_str::<Value>(&text).unwrap(), json!({"enabled": true, "signed_in": true}));
}

// spec 09 R77
#[tokio::test]
async fn an_unreadable_file_is_discord_off() {
    for text in ["{half a fi", "[]", "null", ""] {
        let console = Console::new();
        fs::write(console.folder.path().join("data/config/discord.json"), text).unwrap();
        let known = switches::read(&console.app).await;
        assert_eq!((known.enabled, known.signed_in), (false, false), "{text}");
        assert_eq!(status(&show(&console.app, SHOW).await), 409);
    }
}

// The file as the Python edition writes it.
#[tokio::test]
async fn the_file_of_the_present_edition_is_read_and_a_page_already_there_is_told() {
    let console = Console::new();
    let file = console.folder.path().join("data/config/discord.json");
    fs::write(file, "{\n  \"enabled\": true,\n  \"signed_in\": true\n}").unwrap();
    assert_eq!(state(&console.app)["enabled"], false, "nothing is read yet");
    switches::read_at_start(console.app.clone()).await;
    assert_eq!(state(&console.app), json!({"enabled": true, "signed_in": true, "open": false}));
    assert_eq!(console.announced(), [false]);
}

// What the rest of the box does about it.

// spec 09 R78
#[tokio::test]
async fn a_sleep_ends_it_without_playing_the_game() {
    let console = Console::over_a_game().await;
    show(&console.app, SHOW).await.unwrap();
    close(&console.app, SOON).await;
    assert!(!is_open(&console.app), "left open, the box wakes on an interface that ignores the pad");
    let program = &console.started()[0];
    assert!(!program.is_alive() && !program.was_killed.load(Ordering::SeqCst));
    assert_eq!(console.front(), None);
}

// spec 09 R78
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stuck_discord_does_not_hold_up_the_sleep() {
    let does_not_leave = Script { leaves: false, ..Script::default() };
    let never_calls = Script { calls_after: None, ..Script::default() };
    for (script, patience) in [(does_not_leave, 300), (never_calls, 0)] {
        let console = Console::over_a_game().await;
        console.script(script);
        let app = console.app.clone();
        let opening = tokio::spawn(async move { show(&app, SHOW).await });
        console
            .until("the start", |console| {
                !console.started().is_empty() && (patience == 0 || !console.orders().is_empty())
            })
            .await;
        let begin = Instant::now();
        close(&console.app, Duration::from_millis(300)).await;
        assert!(begin.elapsed() >= Duration::from_millis(patience));
        assert!(console.started()[0].was_killed.load(Ordering::SeqCst));
        assert!(!is_open(&console.app));
        opening.await.unwrap().unwrap();
    }
}

// spec 08 R45, spec 09 R78
#[tokio::test(flavor = "multi_thread")]
async fn whoever_closes_the_games_ends_it_beside_them() {
    let console = Console::over_a_game().await;
    console.script(Script { leaves: false, ..Script::default() });
    show(&console.app, SHOW).await.unwrap();
    let program = &console.started()[0];
    let close = async {
        let answer = console.ask("POST", "/api/power/close-games", Value::Null).await;
        assert!(!program.is_alive(), "a call would go on through the sleep");
        answer
    };
    let look = async {
        console.until("the game is closed", |console| console.behind().is_empty()).await;
        assert!(program.is_alive(), "it saves its sign-in, and the game did not wait for it");
        tokio::time::sleep(A_WHILE).await;
        program.crash();
    };
    let (answer, ()) = tokio::join!(close, look);
    assert_eq!(answer, (StatusCode::OK, json!({"forced": 0, "survivors": []})));
    assert!(!is_open(&console.app));
}

// spec 09 R79
#[tokio::test]
async fn the_routes_of_the_settings_page() {
    let console = Console::over_a_game().await;
    let state = |enabled: bool, open: bool| json!({"enabled": enabled, "signed_in": false, "open": open});
    assert_eq!(console.ask("GET", "/api/discord", Value::Null).await.1, state(true, false));
    assert_eq!(console.ask("POST", "/api/discord/open", Value::Null).await.1, state(true, true));
    assert_eq!(console.ask("POST", "/api/discord/open", Value::Null).await.1, state(true, true), "at once");
    let off = json!({"enabled": false});
    assert_eq!(console.ask("POST", "/api/discord/config", off).await.1, state(false, false));
    let (code, refused) = console.ask("POST", "/api/discord/open", Value::Null).await;
    assert_eq!(code, StatusCode::CONFLICT);
    assert_eq!(refused, json!({"detail": "Discord is turned off in Settings"}));
}

// spec 09 R83
#[tokio::test]
async fn the_program_is_started_as_the_player_with_all_it_needs() {
    let console = Console::over_a_game().await;
    show(&console.app, SHOW).await.unwrap();
    let logs = console.folder.path().join("data/logs/launch/discord");
    let log = fs::read_dir(logs).unwrap().next().unwrap().unwrap().path();
    let log = fs::read_to_string(log).unwrap();
    console.with_launch(|launch| {
        assert!(launch.as_user, "it shows pages of the internet");
        assert_eq!(launch.args, ["--ozone-platform=x11", "--gamecore-browser", "--discord"]);
        let value = |wanted: &str| {
            let found = launch.env.set.iter().find(|(name, _)| name == wanted);
            found.unwrap_or_else(|| panic!("{wanted}")).1.to_str().unwrap().to_owned()
        };
        let sound: Vec<String> = serde_json::from_str(&value("GAMECORE_DISCORD_SOUND")).unwrap();
        assert_eq!(sound[1..], ["share-sound", "--exclude"]);
        assert!(value("GAMECORE_JOB").starts_with(r"Local\GameCore-"));
        assert_eq!(value("GAMECORE_DISCORD_TOKEN").len(), 64);
        assert!(!log.contains(&value("GAMECORE_DISCORD_TOKEN")), "a log is read by others");
    });
}
