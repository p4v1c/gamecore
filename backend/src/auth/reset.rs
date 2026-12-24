//! `gamecore auth-reset`: a new password, and every session ended. Behind `gamecore-addon auth-reset`, the
//! name the sign-in page tells. Spec 01 §2.13.

use std::{
    env,
    io::{self, BufRead, Write},
    process::ExitCode,
};

use platform::roots::Roots;

use super::credentials::Credentials;
use crate::foundation::{errors::Result, paths::Paths};

/// The installer gives the password here: a command line can be read by every program of the PC.
const VARIABLE: &str = "GAMECORE_WEB_PASSWORD";

pub fn reset_command(args: &[String]) -> ExitCode {
    if !args.is_empty() {
        eprintln!("gamecore: auth-reset takes no argument. It asks for the password.");
        return ExitCode::from(2);
    }
    let given = env::var(VARIABLE).ok().filter(|password| !password.is_empty());
    let password = match given.map_or_else(|| ask(&mut io::stdin().lock()), Ok) {
        Ok(password) => password,
        Err(error) => {
            eprintln!("gamecore: no password was given: {error}");
            return ExitCode::FAILURE;
        }
    };
    let paths = Paths::new(Roots::find());
    match reset(&paths, &password) {
        Ok(()) => {
            println!("Password changed in {}. Every web session is over.", paths.config().display());
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("gamecore: the password was not changed: {}", error.words());
            ExitCode::FAILURE
        }
    }
}

/// The running server reads the files at each question: it need not be told.
fn reset(paths: &Paths, password: &str) -> Result<()> {
    Credentials::new(paths).set(password, true)
}

/// Until the same one is typed twice.
fn ask(input: &mut impl BufRead) -> io::Result<String> {
    // ponytail: shown while typed; hidden needs a call of each system, asked of `platform` in the journal.
    println!("The password is shown while you type it.");
    loop {
        let first = ask_once(input, "New web password: ")?;
        if first.is_empty() {
            println!("It cannot be empty.");
        } else if ask_once(input, "The same again: ")? == first {
            return Ok(first);
        } else {
            println!("They are not the same. Try again.");
        }
    }
}

fn ask_once(input: &mut impl BufRead, question: &str) -> io::Result<String> {
    print!("{question}");
    io::stdout().flush()?;
    let mut line = String::new();
    if input.read_line(&mut line)? == 0 {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    Ok(line.trim_end_matches(['\r', '\n']).to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        auth::{auth_required, tests::HEAVY},
        server::testing::TestServer,
    };

    #[test]
    fn the_password_is_asked_until_it_was_typed_twice() {
        let mut typed = &b"\none\ntwo\n my password\r\n my password\nnever read\n"[..];
        assert_eq!(ask(&mut typed).unwrap(), " my password");
        assert!(ask(&mut &b"one\n"[..]).is_err(), "nobody is there to type");
    }

    // spec 01 §2.11
    #[test]
    fn a_running_server_sees_the_new_password_at_once() {
        let _heavy = HEAVY.blocking_lock();
        let server = TestServer::start();
        assert!(!auth_required(&server.app));
        reset(&server.app.paths, "first").unwrap();
        let credentials = &server.app.auth.credentials;
        let cookie = credentials.new_cookie().unwrap();
        reset(&server.app.paths, "second").unwrap();
        assert!(auth_required(&server.app));
        assert!(!credentials.is_cookie_good(&cookie) && credentials.is_right("second"));
    }

    #[test]
    fn a_data_folder_that_is_not_there_is_not_made() {
        let _heavy = HEAVY.blocking_lock();
        let folder = tempfile::tempdir().unwrap();
        let place = |name: &str| folder.path().join(name);
        let roots =
            Roots { root: place("program"), data: place("gone"), state: place("state"), home: place("home") };
        assert!(reset(&Paths::new(roots), "password").is_err());
        assert!(!place("gone").exists());
    }
}
