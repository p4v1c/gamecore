//! Linux: runs one game of Lutris, and ends when it ends.
//!
//! Lutris cannot stand for it. One that already runs is told by message, and the new one leaves at once; and
//! one may stay after its game, behind a question. So an idle one is closed first, and the game is followed by
//! the `lutris-wrapper` every game runs under.

use std::{
    env,
    path::Path,
    process::{Child, Command, ExitCode},
    thread,
    time::Duration,
};

use platform::{Machine, Running, SessionTools, flatpak_app};

use super::{entries, places::Places};
use crate::{
    packs::SettingsFormat,
    profiles::settings_text::{Entry, read_file},
};

const LOOK_EVERY: Duration = Duration::from_millis(500);
/// Counted in looks: how long Lutris may stay after its game, and to close.
const TO_LEAVE: u32 = 20;
const TO_CLOSE: u32 = 10;
const ASK: Duration = Duration::from_secs(10);
/// A player sets it to 0 in the environment of a game, in Lutris, for one that knows his pad by itself.
const XBOX_PAD: &str = "GAMECORE_XBOX_PAD";

/// `gamecore session lutris flatpak run <id> [<file>]`.
pub fn run(machine: &Machine, command: &[String]) -> ExitCode {
    let words: Vec<&str> = command.iter().map(String::as_str).collect();
    let Some((app_id, own)) = flatpak_app(&words).zip(words.first()) else {
        eprintln!("lutris: no Flatpak in the command");
        return ExitCode::from(2);
    };
    let tools = &*machine.session_tools;
    let entry = words.last().filter(|word| **word != app_id).map(Path::new);
    let Some(entry) = entry else {
        // Its own window, until the player closes it.
        let done = Command::new(own).args(["run", app_id]).status();
        return done.ok().and_then(|status| status.code()).map_or(ExitCode::FAILURE, code);
    };
    let Some(id) = entries::game_of(entry) else {
        eprintln!("lutris: {} is no game of Lutris", entry.display());
        return ExitCode::from(2);
    };
    if is_game_running(&tools.every_process()) {
        eprintln!("lutris: it already runs a game or an installer");
        return ExitCode::FAILURE;
    }
    if is_open(own, app_id) {
        println!("lutris: closing the one that waits");
        close(own, app_id);
        for _ in 0..TO_CLOSE {
            if !is_open(own, app_id) {
                break;
            }
            thread::sleep(LOOK_EVERY);
        }
    }
    let mut lutris = Command::new(own);
    lutris.args(["run", app_id, &format!("lutris:rungameid/{id}")]);
    // Kept until the end of the game: dropped, the copies are gone.
    let _pads = copy_pads(tools, app_id, id, &mut lutris);
    match lutris.spawn() {
        Ok(mut child) => code(follow(
            &mut || is_game_running(&tools.every_process()),
            &mut || has_ended(&mut child),
            &mut || close(own, app_id),
        )),
        Err(error) => {
            eprintln!("lutris: {error}");
            ExitCode::from(2)
        }
    }
}

fn code(code: i32) -> ExitCode {
    ExitCode::from(u8::try_from(code).unwrap_or(1))
}

/// `None`: it still runs.
fn has_ended(child: &mut Child) -> Option<i32> {
    child.try_wait().ok().flatten().map(|status| status.code().unwrap_or(1))
}

fn is_game_running(running: &[Running]) -> bool {
    running.iter().any(|process| {
        // Lutris gives it the name of the game.
        process.args.first().is_some_and(|first| first.starts_with("lutris-wrapper:"))
            || process.args.iter().take(3).any(|arg| arg.ends_with("/lutris-wrapper"))
    })
}

fn is_open(flatpak: &str, app_id: &str) -> bool {
    let asked = platform::ask(Command::new(flatpak).args(["ps", "--columns=application"]), ASK);
    asked.is_ok_and(|answer| answer.stdout.lines().any(|line| line.trim() == app_id))
}

fn close(flatpak: &str, app_id: &str) {
    if let Err(error) = platform::ask(Command::new(flatpak).args(["kill", app_id]), ASK) {
        eprintln!("lutris: it does not close: {error}");
    }
}

/// Waits for the game to start and to end, then for Lutris. Gives what to leave with.
fn follow(
    is_playing: &mut dyn FnMut() -> bool,
    ended: &mut dyn FnMut() -> Option<i32>,
    close: &mut dyn FnMut(),
) -> i32 {
    let pause = || thread::sleep(if cfg!(test) { Duration::ZERO } else { LOOK_EVERY });
    while !is_playing() {
        if let Some(code) = ended() {
            eprintln!("lutris: it ended with {code} and no game");
            return if code == 0 { 1 } else { code };
        }
        pause();
    }
    while is_playing() {
        pause();
    }
    let mut leaves_within = |looks: u32| {
        (0..looks).any(|_| {
            let has_left = ended().is_some();
            if !has_left {
                pause();
            }
            has_left
        })
    };
    if !leaves_within(TO_LEAVE) {
        println!("lutris: closing it after its game");
        close();
        // What is left of it goes with this group, as soon as this program ends.
        leaves_within(TO_CLOSE);
    }
    0
}

/// Copies the pads as Xbox ones and hides the real ones from the game, which would see each player twice.
fn copy_pads(tools: &dyn SessionTools, app_id: &str, id: i64, lutris: &mut Command) -> Option<Box<dyn Send>> {
    if !wants_xbox_pad(&Places::of(&env::home_dir()?, app_id), id) {
        println!("lutris: this game gets the pads as they are");
        return None;
    }
    match tools.mirror_pads() {
        Ok(mirror) => {
            let mirror = mirror?;
            let present = env::var("SDL_GAMECONTROLLER_IGNORE_DEVICES").unwrap_or_default();
            lutris.envs(hiding(&mirror.hidden, &present));
            Some(mirror.running)
        }
        Err(error) => {
            println!("lutris: the pads stay as they are: {error}");
            None
        }
    }
}

/// For SDL, which Wine reads the pads with, and for the way Proton gives those of Sony whole to a game.
fn hiding(pads: &[(u16, u16)], present: &str) -> [(&'static str, String); 2] {
    let own: Vec<String> =
        pads.iter().map(|(vendor, product)| format!("0x{vendor:04x}/0x{product:04x}")).collect();
    let own = own.join(",");
    let every = if present.is_empty() { own.clone() } else { format!("{present},{own}") };
    [("SDL_GAMECONTROLLER_IGNORE_DEVICES", every), ("PROTON_DISABLE_HIDRAW", own)]
}

fn wants_xbox_pad(places: &Places, id: i64) -> bool {
    let Some(name) = entries::settings_name(&places.library(), id) else { return true };
    let settings = read_file(&places.config.join("games").join(format!("{name}.yml")));
    let Ok(Some(text)) = settings else { return true };
    let entry = Entry { format: SettingsFormat::Yaml, section: Some("system"), key: XBOX_PAD };
    let said = entry.read(&text).unwrap_or_default().to_lowercase();
    !["0", "false", "no", "off"].contains(&said.trim().trim_matches(['\'', '"']))
}

#[cfg(test)]
mod tests {
    use std::{cell::Cell, fs};

    use super::*;

    /// The code, and whether Lutris had to be closed. Lutris ends at the look `ends_at`, or once closed.
    fn followed(playing: &[bool], ends_at: u32, with: i32) -> (i32, bool) {
        let (mut looks, asked, is_closed) = (playing.iter(), Cell::new(0), Cell::new(false));
        let code = follow(
            &mut || looks.next().copied().unwrap_or(false),
            &mut || {
                asked.set(asked.get() + 1);
                (asked.get() > ends_at || is_closed.get()).then_some(with)
            },
            &mut || is_closed.set(true),
        );
        (code, is_closed.get())
    }

    #[test]
    fn the_session_ends_with_the_game() {
        assert_eq!(followed(&[false, true, true, false], 3, 0), (0, false), "Lutris leaves by itself");
        assert_eq!(followed(&[true, false], 1000, 0), (0, true), "it stays behind a question");
        assert_eq!(followed(&[], 2, 0), (1, false), "no game ever started");
        assert_eq!(followed(&[], 2, 7), (7, false));
    }

    #[test]
    fn a_game_is_known_by_its_wrapper() {
        let process = |args: &[&str]| Running {
            args: args.iter().map(|arg| (*arg).to_owned()).collect(),
            ..Running::default()
        };
        assert!(is_game_running(&[process(&["lutris-wrapper: Celeste"])]));
        assert!(is_game_running(&[process(&["python3", "/app/share/lutris/bin/lutris-wrapper", "x"])]));
        assert!(!is_game_running(&[process(&["python3", "/app/bin/lutris"]), process(&[])]));
        assert!(!is_game_running(&[process(&["vi", "a", "b", "/x/lutris-wrapper"])]));
    }

    #[test]
    fn the_real_pads_are_hidden_with_what_was_hidden_before() {
        let [sdl, proton] = hiding(&[(0x054c, 0x05c4), (0x057e, 0x2009)], "0x1/0x2");
        assert_eq!(sdl.1, "0x1/0x2,0x054c/0x05c4,0x057e/0x2009");
        assert_eq!(proton.1, "0x054c/0x05c4,0x057e/0x2009");
    }

    #[test]
    fn a_game_may_ask_for_the_pads_as_they_are() {
        let home = tempfile::tempdir().unwrap();
        let places = Places::of(home.path(), "net.lutris.Lutris");
        entries::tests::library(&places.library(), &[(1, "A", "a", true), (2, "B", "b", true)]);
        fs::create_dir_all(places.config.join("games")).unwrap();
        let put = |name: &str, value: &str| {
            let text = format!("game:\n  exe: x\nsystem:\n  env:\n    {XBOX_PAD}: {value}\n");
            fs::write(places.config.join("games").join(name), text).unwrap();
        };
        put("a-1.yml", "'0'");
        put("b-1.yml", "'1'");
        assert!(!wants_xbox_pad(&places, 1));
        assert!(wants_xbox_pad(&places, 2));
        assert!(wants_xbox_pad(&places, 3));
    }
}
