//! `gamecore fake-game`: a program that behaves as badly as real ones. It has no window and no sound.
//!
//! `GAMECORE_FAKE_GAME` says how, separated by commas:
//! - `save=<file>`: asked to end, it writes this file and leaves; `late=<ms>`: only after this time;
//! - `refuses`: asked to end, it stays;
//! - `leaves`: starts another process of the same kind and ends, as a launcher does;
//! - `ends=<ms>`: ends by itself;
//! - `beat=<file>`: writes a growing number in this file, for as long as it runs.

use std::{
    process::{Command, ExitCode, Stdio},
    time::Duration,
};

use platform::{files, supervisor};

const VARIABLE: &str = "GAMECORE_FAKE_GAME";
/// No test leaves one behind for good.
const LONGEST: Duration = Duration::from_secs(3600);
const BEAT: Duration = Duration::from_millis(50);

pub fn fake_game_command(_args: &[String]) -> ExitCode {
    let wishes = std::env::var(VARIABLE).unwrap_or_default();
    match play(&wishes) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("fake-game: {error}");
            ExitCode::FAILURE
        }
    }
}

fn play(wishes: &str) -> std::io::Result<()> {
    let wished = |name: &str| wishes.split(',').any(|wish| wish == name);
    let value = |name: &str| wishes.split(',').find_map(|wish| wish.strip_prefix(name)?.strip_prefix('='));
    let time = |name: &str| value(name).and_then(|text| text.parse().ok()).map(Duration::from_millis);
    if wished("leaves") {
        let others: Vec<_> = wishes.split(',').filter(|wish| *wish != "leaves").collect();
        Command::new(std::env::current_exe()?)
            .args(std::env::args_os().skip(1))
            .env(VARIABLE, others.join(","))
            .stdin(Stdio::null())
            .spawn()?;
        return Ok(());
    }
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
    runtime.block_on(async {
        let end = tokio::time::sleep(time("ends").unwrap_or(LONGEST));
        // One for all the beats: made anew at each, it lost the request that came with one.
        let asked = supervisor::stop_requested();
        tokio::pin!(end, asked);
        let mut beats = tokio::time::interval(BEAT);
        let mut number = 0;
        loop {
            tokio::select! {
                () = &mut end => return Ok(()),
                _ = beats.tick() => {
                    number += 1;
                    if let Some(beat) = value("beat") {
                        files::write_atomically(beat.as_ref(), number.to_string().as_bytes())?;
                    }
                    continue;
                }
                heard = &mut asked => heard?,
            }
            if wished("refuses") {
                asked.set(supervisor::stop_requested());
                continue;
            }
            tokio::time::sleep(time("late").unwrap_or_default()).await;
            if let Some(save) = value("save") {
                files::write_atomically(save.as_ref(), b"the save")?;
            }
            return Ok(());
        }
    })
}
