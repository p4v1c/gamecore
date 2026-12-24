//! `gamecore share-sound --exclude <pid>`: the sound of the PC without that program, on stdout. The shell
//! runs it for the time of a share, and ends it.

use std::{io, process::ExitCode};

/// Its words, to which the shell adds its process number. `None`: this program does not know where it is,
/// and a share has no sound.
pub fn words() -> Option<String> {
    let program =
        std::env::current_exe().inspect_err(|error| log::warn!("where GameCore is: {error}")).ok()?;
    serde_json::to_string(&[program.to_str()?, "share-sound", "--exclude"]).ok()
}

pub fn command(args: &[String]) -> ExitCode {
    let Some(own) = excluded(args) else {
        eprintln!("usage: gamecore share-sound --exclude <process number>");
        return ExitCode::from(2);
    };
    match platform::real().sound_capture.record(own, &mut io::stdout().lock()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("gamecore: the sound cannot be shared: {error}");
            ExitCode::FAILURE
        }
    }
}

fn excluded(args: &[String]) -> Option<u32> {
    match args {
        [flag, number] if flag == "--exclude" => number.parse().ok().filter(|number| *number > 0),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec 09 R83
    #[test]
    fn the_shell_is_given_a_command_that_only_misses_its_number() {
        let words: Vec<String> = serde_json::from_str(&words().unwrap()).unwrap();
        assert!(std::path::Path::new(&words[0]).is_file());
        assert_eq!(words[1], "share-sound");
        let args = |last: &str| [words[2].clone(), last.to_owned()];
        assert_eq!(excluded(&args("4120")), Some(4120));
        for wrong in ["", "0", "-1", "all"] {
            assert_eq!(excluded(&args(wrong)), None, "{wrong}: the call itself would be shared");
        }
        assert_eq!(excluded(&words[2..]), None);
    }
}
