//! Joining a network: the one question to `nmcli` that carries a secret.

use std::{
    io::{Read, Write},
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use crate::{Error, JoinError};

/// A 5 GHz network that is busy, and then its address, take more than 30 s.
const LIMIT: Duration = Duration::from_secs(45);
const LOOK_EVERY: Duration = Duration::from_millis(50);
/// What `nmcli` and NetworkManager say of a password that is not the right one.
const WRONG: [&str; 6] =
    ["secrets", "incorrect", "wrong", "authentication", "802-11-wireless-security.psk", "invalid password"];

/// Nothing tells `nmcli` where its options end.
pub fn check(ssid: &str) -> Result<(), JoinError> {
    if ssid.starts_with('-') {
        return Err(JoinError::Refused("SSIDs starting with '-' are not supported".to_owned()));
    }
    Ok(())
}

pub fn join(nmcli: impl Fn() -> Command, ssid: &str, password: Option<&str>) -> Result<(), JoinError> {
    check(ssid)?;
    let mut command = nmcli();
    // `--ask` reads the password from stdin: every account of the PC can read the arguments of a program.
    command.args(password.map(|_| "--ask")).args(["dev", "wifi", "connect", ssid]);
    ask(&mut command, password, LIMIT)
}

fn ask(command: &mut Command, password: Option<&str>, limit: Duration) -> Result<(), JoinError> {
    let refused = |error: std::io::Error| JoinError::Refused(Error::from(error).to_string());
    let input = if password.is_some() { Stdio::piped() } else { Stdio::null() };
    let mut child =
        command.stdin(input).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(refused)?;
    if let (Some(mut stdin), Some(password)) = (child.stdin.take(), password) {
        // One that ended before it read says why in its answer.
        let _ = writeln!(stdin, "{password}");
    }
    let end = Instant::now() + limit;
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(()),
            Ok(Some(_)) => return Err(why(&words(&mut child))),
            Ok(None) if Instant::now() < end => thread::sleep(LOOK_EVERY),
            // Left alive, it goes on asking for a password, and two minutes later the desktop opens a window
            // for it.
            ended => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(ended.map_or_else(refused, |_| JoinError::TimedOut));
            }
        }
    }
}

/// Of a child that has ended. A few lines: they fit in the pipe, so nobody had to read them before.
fn words(child: &mut Child) -> String {
    let mut words = String::new();
    if let Some(stderr) = &mut child.stderr {
        let _ = stderr.read_to_string(&mut words);
    }
    if let Some(stdout) = child.stdout.as_mut().filter(|_| words.trim().is_empty()) {
        let _ = stdout.read_to_string(&mut words);
    }
    words.trim().to_owned()
}

fn why(words: &str) -> JoinError {
    let lower = words.to_lowercase();
    if WRONG.iter().any(|sign| lower.contains(sign)) {
        return JoinError::WrongPassword;
    }
    JoinError::Refused(if words.is_empty() { "Connection failed".to_owned() } else { words.to_owned() })
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    /// Writes its arguments and what it reads in a folder.
    fn recorder(folder: &std::path::Path) -> Command {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", r#"printf '%s\n' "$@" > args; cat > input"#, "nmcli"]).current_dir(folder);
        command
    }

    // spec 08 R76, R79
    #[test]
    fn the_password_goes_by_stdin_and_the_ssid_is_one_argument() {
        let folder = tempfile::tempdir().unwrap();
        let read = |name: &str| fs::read_to_string(folder.path().join(name)).unwrap();
        let hostile = "Home; rm -rf ~ \"$(id)\" --ask";
        join(|| recorder(folder.path()), hostile, Some("top secret")).unwrap();
        assert_eq!(read("args"), format!("--ask\ndev\nwifi\nconnect\n{hostile}\n"));
        assert_eq!(read("input"), "top secret\n");

        join(|| recorder(folder.path()), "Cafe", None).unwrap();
        assert_eq!((read("args").as_str(), read("input").as_str()), ("dev\nwifi\nconnect\nCafe\n", ""));
    }

    // spec 08 R79
    #[test]
    fn an_ssid_that_looks_like_an_option_starts_nothing() {
        let refused = join(|| panic!("nothing may start"), "--help", None);
        assert_eq!(refused, Err(JoinError::Refused("SSIDs starting with '-' are not supported".to_owned())));
    }

    // spec 08 R78
    #[test]
    fn a_join_that_never_ends_is_killed() {
        let folder = tempfile::tempdir().unwrap();
        let mut command = Command::new("/bin/sh");
        command.args(["-c", "echo $$ > pid; exec sleep 30"]).current_dir(folder.path());
        assert_eq!(ask(&mut command, Some("x"), Duration::from_millis(500)), Err(JoinError::TimedOut));
        let id = fs::read_to_string(folder.path().join("pid")).unwrap();
        assert!(!std::path::Path::new("/proc").join(id.trim()).exists());
    }

    #[test]
    fn a_refusal_says_why() {
        let fail = |words: &str| {
            let mut command = Command::new("/bin/sh");
            command.args(["-c", "printf '%s' \"$1\" >&2; exit 4", "nmcli", words]);
            ask(&mut command, None, LIMIT).unwrap_err()
        };
        let secrets = "Error: Connection activation failed: Secrets were required, but not provided.";
        assert_eq!(fail(secrets), JoinError::WrongPassword);
        let missing = "Error: No network with SSID 'Nowhere' found.";
        assert_eq!(fail(missing), JoinError::Refused(missing.to_owned()));
        assert_eq!(fail(""), JoinError::Refused("Connection failed".to_owned()));
    }
}
