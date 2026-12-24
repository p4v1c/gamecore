//! `gamecore-session`: what SDDM starts on a console, what the icon starts on a desktop, and which of the two
//! this PC opens.

mod application;
pub mod autologin;
mod console;
mod installed;
pub mod runtime;
pub mod select;
mod signals;
pub mod user_units;
mod window_manager;

use std::{process::ExitCode, sync::Arc};

use anyhow::{Result, bail};

use self::select::Select;
use super::{Linux, pc::Pc};
use crate::{record::Record, system::SystemSetup};

const USAGE: &str = "usage: gamecore-session                        the console, started by SDDM
       gamecore-session open|close             GameCore on a desktop
       gamecore-session select <what>          what this PC opens when it starts";

pub fn run(arguments: &[String]) -> ExitCode {
    let pc = Pc::new(Arc::new(Linux));
    let words: Vec<_> = arguments.iter().map(String::as_str).collect();
    let done = match words.as_slice() {
        [] => console::run(&pc),
        ["select", ..] => select(pc, arguments.get(1..).unwrap_or_default()),
        ["open"] => application::open(&pc),
        ["close"] => application::close(&pc),
        ["adopt"] => application::adopt(&pc),
        // For the update, which wants to see the interface on the screen again.
        ["is-shown"] => return is_shown(),
        _ => Err(anyhow::anyhow!(USAGE)),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            runtime::log(&format!("{error:#}"));
            ExitCode::FAILURE
        }
    }
}

fn select(pc: Pc, words: &[String]) -> Result<()> {
    let is_question = words.first().is_some_and(|word| word == "status");
    if !is_question && !Linux.is_administrator() {
        bail!("this changes how the PC starts: sudo gamecore-session-select {}", words.join(" "));
    }
    let state = Linux.state_dir();
    // Another account cannot read it, and needs it for no question.
    let record = Record::open(&state).ok();
    let noted = |name: &str| record.as_ref().and_then(|record| record.setting(name).map(str::to_owned));
    let select = Select {
        pc,
        player: noted("ConsoleUser"),
        asks_who_plays: noted("Autologon").as_deref() == Some("0"),
        state,
    };
    select.obey(words)
}

/// 0: its window is there. 1: it is not. 2: nobody can tell.
fn is_shown() -> ExitCode {
    match platform::real().game_windows.raise_interface() {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(_) => ExitCode::from(2),
    }
}
