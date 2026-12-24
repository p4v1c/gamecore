use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;
use crate::media::testing::{Bench, dump, record};

// spec 03 R38
#[tokio::test]
async fn it_is_not_built_when_the_installer_says_so() {
    let bench = Bench::new(&[("GAMECORE_MEDIA_INDEX", "0")]);
    run(bench.app.clone()).await;
    assert!(bench.asked().is_empty());
}

// spec 03 R38
#[tokio::test]
async fn it_is_built_beside_the_server_and_a_failure_leaves_nothing() {
    let bench = Bench::new(&[]);
    bench.tell(|_| (0, vec![]));
    build(&bench.app).await.unwrap_err();
    assert!(!launchbox::is_ready(&bench.app));
    let whole = dump(&record(1, "Tetris", "Nintendo Game Boy"), None);
    bench.tell(move |_| (200, whole.clone()));
    assert_eq!(build(&bench.app).await.unwrap(), 1);
    assert!(launchbox::is_ready(&bench.app));
}

// spec 03 R38
#[test]
fn it_ends_with_the_server() {
    let bench = Bench::new(&[]);
    let games: String = (1..5000).map(|number| record(number, "Tetris", "Nintendo Game Boy")).collect();
    let whole = dump(&games, None);
    bench.tell(move |_| (200, whole.clone()));
    let looks = AtomicUsize::new(0);
    let made = launchbox::build(&bench.app, || {
        bench.app.stopping.cancel();
        looks.fetch_add(1, Ordering::Relaxed);
        goes_on(&bench.app)
    });
    assert!(made.unwrap_err().to_string().contains("stopped"));
    assert_eq!(looks.into_inner(), 1);
    assert_eq!(std::fs::read_dir(bench.app.paths.media_index()).unwrap().count(), 0);
}

#[test]
fn a_wrong_word_on_the_command_line_does_nothing() {
    assert!(command(&["--now".to_owned()]).unwrap_err().starts_with("usage"));
}
