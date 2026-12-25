//! What the server may ask of root on Linux: a closed list of words, through sudo.
//!
//! Whoever calls it is taken for an enemy. An argument is one of the words below or the id of a pack, never a
//! path; what a pack may install is read in root's own copy of the catalogue; the environment is not read.

#[cfg(target_os = "linux")]
mod access;
#[cfg(target_os = "linux")]
mod packs;
#[cfg(target_os = "linux")]
mod root;

use std::process::ExitCode;

#[cfg(target_os = "linux")]
fn main() -> ExitCode {
    let arguments: Vec<_> = std::env::args_os().skip(1).collect();
    let words: Option<Vec<&str>> = arguments.iter().map(|word| word.to_str()).collect();
    let done = match request(words.as_deref().unwrap_or_default()) {
        None => Err(USAGE.to_owned()),
        Some(_) if !rustix::process::geteuid().is_root() => Err("this program is run by sudo".to_owned()),
        Some(request) => obey(&request),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            // The server shows the last line.
            eprintln!("{why}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(not(target_os = "linux"))]
fn main() -> ExitCode {
    ExitCode::FAILURE
}

#[cfg(target_os = "linux")]
use linux::{USAGE, obey, request};

#[cfg(target_os = "linux")]
mod linux {
    use std::time::Duration;

    use crate::{access, packs::Packs, root::Root};

    pub const USAGE: &str = "usage: gamecore-helper suspend | poweroff | reboot | <install-packages | remove-packages | udev | remove-udev | host-access | remove-host-access> <pack>";

    #[derive(Debug, PartialEq, Eq)]
    pub enum Request<'a> {
        /// `suspend`, `poweroff` or `reboot`: the same word for `systemctl`.
        Power(&'static str),
        InstallPackages(&'a str),
        RemovePackages(&'a str),
        Udev(&'a str),
        RemoveUdev(&'a str),
        HostAccess(&'a str),
        RemoveHostAccess(&'a str),
    }

    /// `None`: not one of our words, one too many, or something that is not an id.
    pub fn request<'a>(words: &[&'a str]) -> Option<Request<'a>> {
        match *words {
            ["suspend"] => Some(Request::Power("suspend")),
            ["poweroff"] => Some(Request::Power("poweroff")),
            ["reboot"] => Some(Request::Power("reboot")),
            [verb, pack] if is_id(pack) => match verb {
                "install-packages" => Some(Request::InstallPackages(pack)),
                "remove-packages" => Some(Request::RemovePackages(pack)),
                "udev" => Some(Request::Udev(pack)),
                "remove-udev" => Some(Request::RemoveUdev(pack)),
                "host-access" => Some(Request::HostAccess(pack)),
                "remove-host-access" => Some(Request::RemoveHostAccess(pack)),
                _ => None,
            },
            _ => None,
        }
    }

    /// `[a-z0-9][a-z0-9._-]*`: it becomes the name of a folder and of a file.
    fn is_id(text: &str) -> bool {
        let is_plain = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit();
        text.len() <= 64
            && text.bytes().next().is_some_and(is_plain)
            && text.bytes().all(|byte| is_plain(byte) || b"._-".contains(&byte))
    }

    pub fn obey(request: &Request) -> Result<(), String> {
        let packs = Packs::new(Root::of_this_pc());
        match request {
            // It ends once the PC goes down, or after the wake.
            Request::Power(verb) => {
                Root::of_this_pc().run("/usr/bin/systemctl", &[verb], Duration::from_secs(90))
            }
            Request::InstallPackages(pack) => packs.install(pack),
            Request::RemovePackages(pack) => packs.remove(pack),
            Request::Udev(pack) => packs.write_rules(pack),
            Request::RemoveUdev(pack) => packs.remove_rules(pack),
            Request::HostAccess(pack) => access::give(&packs, pack),
            Request::RemoveHostAccess(pack) => access::take_back(&packs, pack),
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn each_word_is_understood() {
            assert_eq!(request(&["suspend"]), Some(Request::Power("suspend")));
            assert_eq!(request(&["poweroff"]), Some(Request::Power("poweroff")));
            assert_eq!(request(&["reboot"]), Some(Request::Power("reboot")));
            assert_eq!(request(&["install-packages", "nes"]), Some(Request::InstallPackages("nes")));
            assert_eq!(request(&["remove-packages", "nes"]), Some(Request::RemovePackages("nes")));
            assert_eq!(request(&["udev", "sega32x"]), Some(Request::Udev("sega32x")));
            assert_eq!(request(&["remove-udev", "nes"]), Some(Request::RemoveUdev("nes")));
            assert_eq!(request(&["host-access", "nes"]), Some(Request::HostAccess("nes")));
            assert_eq!(request(&["remove-host-access", "nes"]), Some(Request::RemoveHostAccess("nes")));
        }

        // spec 07 R47
        #[test]
        fn everything_else_is_refused() {
            let refused: [&[&str]; 17] = [
                &[],
                &[""],
                &["halt"],
                &["Suspend"],
                &["suspend", "now"],
                &["poweroff", "--force"],
                &["udev"],
                &["udev", ""],
                &["host-access"],
                &["udev", "nes", "snes"],
                &["udev", "../nes"],
                &["udev", ".."],
                &["udev", "/etc"],
                &["udev", "nes/../../x"],
                &["install-packages", "--root=/tmp"],
                &["install-packages", "nes\nsuspend"],
                &["run", "nes"],
            ];
            for words in refused {
                assert_eq!(request(words), None, "{words:?}");
            }
            assert_eq!(request(&["udev", &"a".repeat(65)]), None);
        }
    }
}
