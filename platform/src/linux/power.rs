//! Linux: what only root may do, asked by command lines that sudo knows word for word.

use std::{path::Path, process::Command, time::Duration};

use super::session;
use crate::{Error, Power, Result, ask};

/// Root's copy of our own program, with a closed list of verbs. A PC installed by the edition before this one
/// has only the `systemctl` lines in its sudoers.
const HELPER: &str = "/usr/lib/gamecore/gamecore-helper";
/// `systemctl` ends once the PC goes down, or after the wake. The clock stops while the PC sleeps.
const LIMIT: Duration = Duration::from_secs(60);

#[derive(Default)]
pub struct LinuxPower;

impl Power for LinuxPower {
    /// `force` is for Windows: root is refused by no program here.
    fn shut_down(&self, _force: bool) -> Result<()> {
        as_root("poweroff")
    }

    fn restart(&self, _force: bool) -> Result<()> {
        as_root("reboot")
    }

    fn is_desktop_apart(&self) -> bool {
        true
    }

    fn leave_desktop(&self) -> Result<()> {
        Err(Error::Unavailable)
    }
}

/// `verb`: `suspend`, `poweroff` or `reboot`, the same word for both programs.
pub fn as_root(verb: &str) -> Result<()> {
    let answer = ask(&mut command(verb, Path::new(HELPER).exists()), LIMIT)?;
    if answer.is_success() { Ok(()) } else { Err(Error::other(answer.complaint())) }
}

fn command(verb: &str, has_helper: bool) -> Command {
    let mut command = session::command("sudo");
    // -n: a password asked where nobody can type one would hang.
    command.args(["-n", if has_helper { HELPER } else { "systemctl" }, verb]);
    command
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec 08 R32
    #[test]
    fn root_is_asked_with_the_words_of_the_sudoers_lines() {
        let words = |has_helper| {
            let command = command("suspend", has_helper);
            let args = command.get_args().map(|arg| arg.to_str().unwrap().to_owned());
            [command.get_program().to_str().unwrap().to_owned()].into_iter().chain(args).collect::<Vec<_>>()
        };
        assert_eq!(words(false), ["sudo", "-n", "systemctl", "suspend"]);
        assert_eq!(words(true), ["sudo", "-n", "/usr/lib/gamecore/gamecore-helper", "suspend"]);
    }
}
