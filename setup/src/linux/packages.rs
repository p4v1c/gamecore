//! The packages GameCore needs from the system. What was there before is never noted, so never removed.

use std::{collections::BTreeSet, fs, time::Duration};

use anyhow::{Result, bail};

use super::{former, pc::Pc};
use crate::{
    record::Record,
    settings::{Mode, Settings},
    system::{Also, Said, Say, Step},
};

/// On both modes. The five last ones are what the interface, which is Electron, is linked to.
const ALWAYS: [&str; 20] = [
    "mesa",
    "flatpak",
    "ffmpeg",
    "xorg-xrandr",
    "xorg-xset",
    "unclutter",
    "bluez",
    "bluez-utils",
    "caddy",
    "sdl3",
    "sdl2-compat",
    "sudo",
    "pciutils",
    "xdg-user-dirs",
    "udisks2",
    "nss",
    "gtk3",
    "alsa-lib",
    "libxss",
    "libnotify",
];
const CONSOLE: [&str; 8] =
    ["plasma-desktop", "sddm", "xorg-server", "xorg-xauth", "openbox", "picom", "avahi", "nss-mdns"];

/// A whole system to bring up to date, on a slow line.
const LIMIT: Duration = Duration::from_secs(2 * 3600);
/// Written by `gamecore-helper`: what the emulators brought.
const HELPER_LIST: &str = "/var/lib/gamecore/helper-packages";
const INSTALLED: &str = "installed";

/// Those of `names` that nothing on this PC provides.
pub fn missing(pc: &Pc, names: &[String]) -> Result<Vec<String>> {
    if names.is_empty() {
        return Ok(vec![]);
    }
    let mut words = vec!["-T", "--"];
    words.extend(names.iter().map(String::as_str));
    let answer = pc.ask("pacman", &words)?;
    // 127: some are missing.
    if !matches!(answer.code, Some(0 | 127)) {
        bail!("pacman: {}", answer.complaint());
    }
    Ok(answer.stdout.lines().map(|line| line.trim().to_owned()).filter(|line| !line.is_empty()).collect())
}

/// Noted first: a cut in the middle must not make them somebody else's.
pub fn bring(pc: &Pc, step: &str, record: &mut Record, names: &[String], say: Say) -> Result<()> {
    let mut noted = own(record, step);
    noted.extend(names.iter().cloned());
    record.write(step, INSTALLED, noted.into_iter().collect())?;
    // The whole system with them: a package of today beside libraries of last month does not start.
    let mut words = vec!["-Syu", "--noconfirm", "--needed", "--"];
    words.extend(names.iter().map(String::as_str));
    let brought = pc.must_for("pacman", &words, LIMIT, say);
    if brought.is_err()
        && let Ok(absent) = missing(pc, names)
    {
        // What did not come is not ours: the owner may bring it one day.
        let noted = own(record, step).into_iter().filter(|name| !absent.contains(name)).collect();
        record.write(step, INSTALLED, noted)?;
    }
    brought
}

fn own(record: &Record, step: &str) -> BTreeSet<String> {
    let noted = record.step(step).and_then(|noted| noted.get(INSTALLED)?.as_array());
    noted.into_iter().flatten().filter_map(|name| name.as_str().map(str::to_owned)).collect()
}

pub struct Packages(pub Pc);

impl Packages {
    fn wanted(settings: &Settings) -> Vec<String> {
        let mut names: Vec<_> = ALWAYS.to_vec();
        if settings.mode == Mode::Console {
            names.extend(CONSOLE);
            if settings.ssh {
                names.push("openssh");
            }
        }
        names.into_iter().map(str::to_owned).collect()
    }

    /// Ours, those of the emulators, and those of the edition before.
    fn brought(&self, record: &Record) -> BTreeSet<String> {
        let mut names = own(record, self.name());
        names.extend(own(record, Extras(self.0.clone()).name()));
        names.extend(former::list(record, "pacman-installed"));
        let list = fs::read_to_string(self.0.file(HELPER_LIST)).unwrap_or_default();
        names.extend(list.lines().filter(|line| !line.is_empty()).map(str::to_owned));
        names
    }
}

impl Step for Packages {
    fn name(&self) -> &'static str {
        "packages"
    }

    fn label(&self) -> &'static str {
        "Programs of the system"
    }

    fn weight(&self) -> u32 {
        20
    }

    fn is_recorded(&self, record: &Record) -> bool {
        !self.brought(record).is_empty()
    }

    fn goes(&self, also: Also) -> bool {
        also.packages
    }

    fn plan(&self, settings: &Settings, _record: &Record) -> Result<Vec<String>> {
        let missing = missing(&self.0, &Self::wanted(settings))?;
        if missing.is_empty() {
            return Ok(vec![]);
        }
        Ok(vec![
            "bring every package of the system up to date, which cannot be undone".to_owned(),
            format!("install {}", missing.join(" ")),
        ])
    }

    fn apply(&self, settings: &Settings, record: &mut Record, say: Say) -> Result<()> {
        let missing = missing(&self.0, &Self::wanted(settings))?;
        bring(&self.0, self.name(), record, &missing, say)
    }

    fn undo(&self, record: &Record, say: Say) -> Result<()> {
        let mut known = Vec::new();
        for name in self.brought(record) {
            // Its own name: what we asked for may since be provided by another one.
            let found = self.0.ask("pacman", &["-Qq", "--", &name])?;
            let Some(present) = found.stdout.lines().next().filter(|_| found.is_success()) else { continue };
            if is_kept(&name) || is_kept(present) {
                say(Said::Line(format!("{present} stays: this PC may not start without it")));
                continue;
            }
            let about = self.0.must("pacman", &["-Qi", "--", present])?.stdout;
            known.push((present.to_owned(), required_by(&about)));
        }
        let going = removable(known);
        if going.is_empty() {
            return Ok(());
        }
        let mut words = vec!["-Rns", "--noconfirm", "--"];
        words.extend(going.iter().map(String::as_str));
        self.0.must_for("pacman", &words, LIMIT, say)
    }
}

fn required_by(about: &str) -> Vec<String> {
    let line = about.lines().find_map(|line| line.strip_prefix("Required By")?.split_once(':'));
    let names = line.map(|(_, names)| names.split_whitespace()).into_iter().flatten();
    names.filter(|name| *name != "None").map(str::to_owned).collect()
}

/// Without those something else needs, and those that only these need.
fn removable(mut packages: Vec<(String, Vec<String>)>) -> Vec<String> {
    loop {
        let names: BTreeSet<String> = packages.iter().map(|(name, _)| name.clone()).collect();
        let before = packages.len();
        packages.retain(|(_, needed_by)| needed_by.iter().all(|other| names.contains(other)));
        if packages.len() == before {
            return packages.into_iter().map(|(name, _)| name).collect();
        }
    }
}

/// The desktop, the drivers and what other programs are built with: never removed, whoever brought them.
fn is_kept(name: &str) -> bool {
    const NAMES: [&str; 17] = [
        "plasma-desktop",
        "plasma-x11-session",
        "sddm",
        "xorg-server",
        "xorg-xauth",
        "sudo",
        "mesa",
        "base-devel",
        "intel-ucode",
        "amd-ucode",
        "firefox",
        "nss",
        "git",
        "python",
        "python-pip",
        "openssh",
        "dkms",
    ];
    NAMES.contains(&name)
        || ["vulkan-", "lib32-", "xf86-video-", "nvidia"].iter().any(|start| name.starts_with(start))
        || name.ends_with("-nvidia")
        || (name.starts_with("linux") && (name.ends_with("-headers") || name.contains("-nvidia")))
}

/// Good to have, and not in every repository.
pub struct Extras(pub Pc);

impl Extras {
    fn wanted(&self, settings: &Settings) -> Result<Vec<String>> {
        let mut names = vec!["wireplumber"];
        // One of the two makes the sound, never both.
        if missing(&self.0, &["pulseaudio".to_owned()])?.is_empty() {
            names.clear();
        } else {
            names.push("pipewire-pulse");
        }
        if settings.mode == Mode::Console {
            // KWin's half for X11, where the system still has one: openbox takes its place otherwise.
            names.extend(["kwin-x11", "plasma-x11-session", "cpupower"]);
            let processor = self.0.text("/proc/cpuinfo")?.unwrap_or_default();
            if processor.contains("GenuineIntel") {
                names.push("intel-ucode");
            } else if processor.contains("AuthenticAMD") {
                names.push("amd-ucode");
            }
        }
        let names: Vec<_> = names.into_iter().map(str::to_owned).collect();
        let missing = missing(&self.0, &names)?;
        Ok(missing.into_iter().filter(|name| is_offered(&self.0, name)).collect())
    }
}

/// Whether the repositories of this PC have it.
pub fn is_offered(pc: &Pc, name: &str) -> bool {
    pc.ask("pacman", &["-Si", "--", name]).is_ok_and(|answer| answer.is_success())
}

impl Step for Extras {
    fn name(&self) -> &'static str {
        "extra-packages"
    }

    fn label(&self) -> &'static str {
        "Sound, processor and window manager"
    }

    fn weight(&self) -> u32 {
        3
    }

    fn is_core(&self) -> bool {
        false
    }

    /// They go with the others.
    fn is_recorded(&self, _record: &Record) -> bool {
        false
    }

    fn plan(&self, settings: &Settings, _record: &Record) -> Result<Vec<String>> {
        let wanted = self.wanted(settings)?;
        Ok(if wanted.is_empty() { vec![] } else { vec![format!("install {}", wanted.join(" "))] })
    }

    fn apply(&self, settings: &Settings, record: &mut Record, say: Say) -> Result<()> {
        bring(&self.0, self.name(), record, &self.wanted(settings)?, say)
    }

    fn undo(&self, _record: &Record, _say: Say) -> Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::linux::testing::{pc, quiet, settings, settings_with};

    #[test]
    fn a_console_needs_a_desktop_behind_it_and_an_application_does_not() {
        let folder = tempfile::tempdir().unwrap();
        let console = Packages::wanted(&settings(folder.path()));
        assert!(console.contains(&"sddm".to_owned()) && console.contains(&"openssh".to_owned()));
        let given = [("CONSOLE_MODE", "0")];
        let application = Packages::wanted(&settings_with(folder.path(), &given));
        assert!(!application.iter().any(|name| ["sddm", "openssh", "avahi"].contains(&name.as_str())));
        assert!(
            !Packages::wanted(&settings_with(folder.path(), &[("SSH", "0")])).contains(&"openssh".into())
        );
    }

    // spec 11 R1, R2
    #[test]
    fn only_what_was_missing_is_noted_and_it_is_noted_first() {
        let (folder, pc, fake) = pc();
        fake.behave(|pc| {
            pc.answers.push(("pacman -T".into(), "caddy\nunclutter\n".into()));
            pc.failing.push("-Syu".into());
        });
        let (step, mut record) = (Packages(pc), Record::open(folder.path()).unwrap());
        let settings = settings(folder.path());
        assert!(step.plan(&settings, &record).unwrap()[1].ends_with("install caddy unclutter"));
        assert!(step.apply(&settings, &mut record, &quiet).is_err());
        // They did not come: one the owner brings later is the owner's.
        assert!(own(&Record::open(folder.path()).unwrap(), "packages").is_empty());
        // Nobody can tell what came: as after a cut in the middle, what was noted first stays.
        fake.behave(|pc| pc.failing.push("pacman -T".into()));
        assert!(bring(&step.0, "packages", &mut record, &["caddy".into()], &quiet).is_err());
        let noted = own(&Record::open(folder.path()).unwrap(), "packages");
        assert_eq!(noted.into_iter().collect::<Vec<_>>(), ["caddy"]);
        assert!(!step.goes(Also::default()) && step.goes(Also { packages: true, ..Also::default() }));
    }

    #[test]
    fn a_package_something_else_needs_stays_with_what_it_needs() {
        let package = |name: &str, by: &[&str]| {
            (name.to_owned(), by.iter().map(|name| (*name).to_owned()).collect::<Vec<_>>())
        };
        let known = vec![
            package("caddy", &[]),
            package("ffmpeg", &["vlc"]),
            package("sdl2-compat", &["sdl3"]),
            package("sdl3", &["ffmpeg"]),
            package("openbox", &["picom"]),
            package("picom", &[]),
        ];
        assert_eq!(removable(known), ["caddy", "openbox", "picom"]);
        assert_eq!(required_by("Name : x\nRequired By     : a  b\n"), ["a", "b"]);
        assert!(required_by("Required By     : None\n").is_empty());
    }

    // spec 11 R102
    #[test]
    fn the_desktop_and_the_drivers_are_never_removed() {
        for name in ["sddm", "linux612-headers", "linux612-nvidia", "nvidia-utils", "vulkan-radeon", "mesa"] {
            assert!(is_kept(name), "{name}");
        }
        for name in ["caddy", "unclutter", "linux-firmware", "retroarch"] {
            assert!(!is_kept(name), "{name}");
        }
    }

    // spec 07 R43
    #[test]
    fn the_uninstaller_also_knows_what_the_emulators_and_the_edition_before_brought() {
        let (folder, pc, fake) = pc();
        fs::write(folder.path().join("manifest.env"), "USER_NAME=player\n").unwrap();
        fs::write(folder.path().join("pacman-installed"), "caddy\nsddm\n").unwrap();
        super::super::written::write(&pc.file(HELPER_LIST), b"retroarch\n", 0o644).unwrap();
        fake.behave(|pc| {
            for name in ["caddy", "sddm", "retroarch"] {
                pc.answers.push((format!("-Qq -- {name}"), name.into()));
            }
            pc.answers.push(("-Qi".into(), "Required By : None\n".into()));
        });
        let step = Packages(pc);
        let record = Record::open(folder.path()).unwrap();
        assert!(step.is_recorded(&record));
        step.undo(&record, &quiet).unwrap();
        assert_eq!(fake.asked().last().unwrap(), "/usr/bin/pacman -Rns --noconfirm -- caddy retroarch");
    }
}
