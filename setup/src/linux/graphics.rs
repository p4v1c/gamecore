//! The driver of the graphics card. Spec 11 §1.4.

use anyhow::Result;

use super::{
    packages::{bring, is_offered, missing},
    pc::Pc,
};
use crate::{
    record::Record,
    settings::Settings,
    system::{Also, Said, Say, Step},
};

/// What the choice depends on.
struct Machine<'a> {
    /// The lines of `lspci -nn` of the cards.
    cards: Vec<String>,
    /// `uname -r`.
    kernel: &'a str,
    is_manjaro: bool,
    /// The 32 bit libraries, which games of Steam need.
    has_multilib: bool,
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Drivers {
    packages: Vec<String>,
    /// For the player.
    notes: Vec<String>,
}

#[derive(Debug, PartialEq, Eq)]
enum Nvidia {
    /// No driver of today knows it.
    TooOld,
    /// The last branch that does.
    Branch580,
    Current,
}

/// By the number of the card. One nobody can read is a new one.
fn generation(card: &str) -> Nvidia {
    let number = card.to_lowercase().split("[10de:").nth(1).and_then(|rest| rest.get(..4).map(str::to_owned));
    match number.and_then(|number| u32::from_str_radix(&number, 16).ok()) {
        Some(number) if number < 0x1340 => Nvidia::TooOld,
        Some(number) if number < 0x1e00 => Nvidia::Branch580,
        _ => Nvidia::Current,
    }
}

/// `6.12.4-2-MANJARO`: `linux612`; `6.6.65-rt47-1-MANJARO-RT`: `linux66-rt`.
fn manjaro_kernel(kernel: &str) -> Option<String> {
    let mut numbers = kernel.split('.');
    let (major, minor) = (numbers.next()?, numbers.next()?);
    let is_number = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    let kind = if kernel.contains("-rt") { "-rt" } else { "" };
    (is_number(major) && is_number(minor)).then(|| format!("linux{major}{minor}{kind}"))
}

/// The driver for this kernel, from the best on.
fn candidates(generation: &Nvidia, machine: &Machine) -> Vec<String> {
    let kernel = manjaro_kernel(machine.kernel).filter(|_| machine.is_manjaro);
    let of_kernel =
        |suffix: &str| kernel.iter().map(|kernel| format!("{kernel}-{suffix}")).collect::<Vec<_>>();
    let with = |mut first: Vec<String>, rest: &[&str]| {
        first.extend(rest.iter().map(|name| (*name).to_owned()));
        first
    };
    match generation {
        Nvidia::TooOld => vec![],
        Nvidia::Branch580 => with(of_kernel("nvidia-580xx"), &["nvidia-580xx-dkms"]),
        // Never `nvidia` alone here: it brings another kernel with it.
        Nvidia::Current if machine.is_manjaro => {
            let own = [of_kernel("nvidia"), of_kernel("nvidia-open")].concat();
            with(own, &["nvidia-open-dkms", "nvidia-dkms"])
        }
        Nvidia::Current if machine.kernel.contains("-arch") => {
            with(vec![], &["nvidia-open", "nvidia", "nvidia-open-dkms", "nvidia-dkms"])
        }
        Nvidia::Current => with(vec![], &["nvidia-open-dkms", "nvidia-dkms"]),
    }
}

/// The headers a driver is compiled against.
fn headers(machine: &Machine) -> String {
    if machine.is_manjaro {
        return format!("{}-headers", manjaro_kernel(machine.kernel).unwrap_or_else(|| "linux".to_owned()));
    }
    let kind = ["-zen", "-lts", "-hardened"].into_iter().find(|kind| machine.kernel.ends_with(kind));
    format!("linux{}-headers", kind.unwrap_or_default())
}

/// `is_there`: installed. `is_offered`: a repository of this PC has it.
fn choose(machine: &Machine, is_there: &dyn Fn(&str) -> bool, is_offered: &dyn Fn(&str) -> bool) -> Drivers {
    let mut drivers = Drivers::default();
    let mut add = |names: &[&str], twins: &[&str]| {
        let twins = twins.iter().filter(|_| machine.has_multilib).map(|name| format!("lib32-{name}"));
        drivers.packages.extend(names.iter().map(|name| (*name).to_owned()).chain(twins));
    };
    let is_made_by = |words: &[&str]| {
        machine.cards.iter().any(|card| words.iter().any(|word| card.to_lowercase().contains(word)))
    };
    let (amd, intel, nvidia) =
        (is_made_by(&["amd", "radeon"]), is_made_by(&["intel"]), is_made_by(&["nvidia"]));
    if amd {
        add(&["xf86-video-amdgpu", "vulkan-radeon"], &["vulkan-radeon"]);
    }
    if intel {
        add(&["vulkan-intel"], &["vulkan-intel"]);
    }
    let mut notes = Vec::new();
    if let Some(card) = machine.cards.iter().find(|card| card.to_lowercase().contains("nvidia")) {
        let generation = generation(card);
        let candidates = candidates(&generation, machine);
        // The one that is there wins: two of them refuse each other.
        let found = candidates
            .iter()
            .find(|name| is_there(name))
            .or_else(|| candidates.iter().find(|name| is_offered(name)));
        match found {
            Some(driver) => {
                let tools =
                    if generation == Nvidia::Branch580 { "nvidia-580xx-utils" } else { "nvidia-utils" };
                add(&[driver, tools], &[tools]);
                if driver.ends_with("-dkms") {
                    add(&["dkms", &headers(machine)], &[]);
                }
            }
            None if generation == Nvidia::TooOld => notes.push(
                "this NVIDIA card is older than every driver there is: the open one runs it, and emulators will be slow",
            ),
            None if generation == Nvidia::Branch580 => notes.push(
                "the driver of this NVIDIA card (580xx) is not in the repositories of this PC. On Arch Linux it is in the AUR: yay -S nvidia-580xx-dkms nvidia-580xx-utils lib32-nvidia-580xx-utils",
            ),
            None => notes.push("no NVIDIA driver was found for this kernel. On Manjaro: sudo mhwd -a pci nonfree 0300"),
        }
    }
    if !amd && !intel && !nvidia {
        if is_made_by(&["vmware", "virtualbox", "virtio", "qxl", "bochs"]) {
            add(&["vulkan-swrast"], &[]);
        } else {
            notes.push("the graphics card was not recognised: its Vulkan driver must be installed by hand");
        }
    } else if !machine.has_multilib {
        notes.push("[multilib] is off in /etc/pacman.conf: games for 32 bits, mostly those of Steam, may show nothing");
    }
    drivers.notes = notes.into_iter().map(str::to_owned).collect();
    drivers
}

pub struct Graphics(pub Pc);

impl Graphics {
    /// The packages that are missing, and what the player should know.
    fn wanted(&self) -> Result<Drivers> {
        let cards = self.0.ask("lspci", &["-nn"])?.stdout;
        let is_card =
            |line: &&str| ["VGA", "3D controller", "Display"].iter().any(|kind| line.contains(kind));
        let kernel = self.0.text("/proc/sys/kernel/osrelease")?.unwrap_or_default();
        let machine = Machine {
            cards: cards.lines().filter(is_card).map(str::to_owned).collect(),
            kernel: kernel.trim(),
            is_manjaro: super::is_manjaro(&self.0)?,
            has_multilib: self
                .0
                .ask("pacman-conf", &["--repo-list"])?
                .stdout
                .lines()
                .any(|it| it == "multilib"),
        };
        let is_there =
            |name: &str| self.0.ask("pacman", &["-Qq", "--", name]).is_ok_and(|answer| answer.is_success());
        let mut drivers = choose(&machine, &is_there, &|name| is_offered(&self.0, name));
        drivers.packages = missing(&self.0, &drivers.packages)?;
        Ok(drivers)
    }
}

impl Step for Graphics {
    fn name(&self) -> &'static str {
        "graphics"
    }

    fn label(&self) -> &'static str {
        "Driver of the graphics card"
    }

    fn weight(&self) -> u32 {
        5
    }

    fn is_core(&self) -> bool {
        false
    }

    /// Without its driver the desktop would not start.
    fn goes(&self, _also: Also) -> bool {
        false
    }

    fn plan(&self, _settings: &Settings, record: &Record) -> Result<Vec<String>> {
        let wanted = self.wanted()?;
        let mut plan = Vec::new();
        if !wanted.packages.is_empty() {
            plan.push(format!("install {}", wanted.packages.join(" ")));
        }
        // Told once, also when there is nothing to install.
        if !self.is_recorded(record) {
            plan.extend(wanted.notes.iter().map(|note| format!("say: {note}")));
        }
        Ok(plan)
    }

    fn apply(&self, _settings: &Settings, record: &mut Record, say: Say) -> Result<()> {
        let drivers = self.wanted()?;
        for note in drivers.notes {
            say(Said::Warning(note));
        }
        if drivers.packages.is_empty() {
            return Ok(());
        }
        bring(&self.0, self.name(), record, &drivers.packages, say)?;
        if drivers.packages.iter().any(|name| name.contains("nvidia")) {
            say(Said::Warning("the new graphics driver works after a restart of the PC".to_owned()));
        }
        Ok(())
    }

    fn undo(&self, _record: &Record, _say: Say) -> Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RADEON: &str = "03:00.0 VGA compatible controller [0300]: Advanced Micro Devices, Inc. [AMD/ATI] Navi 23 [1002:73ff]";
    const INTEL: &str = "00:02.0 VGA compatible controller [0300]: Intel Corporation UHD [8086:9bc5]";

    fn nvidia(number: &str) -> String {
        format!("01:00.0 VGA compatible controller [0300]: NVIDIA Corporation GPU [10de:{number}] (rev a1)")
    }

    fn machine<'a>(cards: &[&str], kernel: &'a str) -> Machine<'a> {
        Machine {
            cards: cards.iter().map(|card| (*card).to_owned()).collect(),
            kernel,
            is_manjaro: kernel.contains("MANJARO"),
            has_multilib: true,
        }
    }

    fn chosen(machine: &Machine, offered: &[&str]) -> Vec<String> {
        choose(machine, &|_| false, &|name| offered.contains(&name)).packages
    }

    #[test]
    fn every_card_counts_and_not_the_first_alone() {
        let both = machine(&[INTEL, RADEON], "6.12.4-arch1-1");
        assert_eq!(
            chosen(&both, &[]),
            [
                "xf86-video-amdgpu",
                "vulkan-radeon",
                "lib32-vulkan-radeon",
                "vulkan-intel",
                "lib32-vulkan-intel"
            ]
        );
        let without = Machine { has_multilib: false, ..machine(&[INTEL], "6.12.4-arch1-1") };
        assert_eq!(chosen(&without, &[]), ["vulkan-intel"]);
    }

    // spec 11 R25
    #[test]
    fn manjaro_is_never_asked_for_the_bare_name_of_the_driver() {
        let card = nvidia("2684");
        let pc = machine(&[&card], "6.12.4-2-MANJARO");
        let every = ["nvidia", "nvidia-open", "nvidia-dkms", "linux612-nvidia"];
        assert_eq!(chosen(&pc, &every), ["linux612-nvidia", "nvidia-utils", "lib32-nvidia-utils"]);
        assert!(!candidates(&Nvidia::Current, &pc).contains(&"nvidia".to_owned()));
        assert_eq!(
            chosen(&pc, &["nvidia", "nvidia-dkms"]),
            ["nvidia-dkms", "nvidia-utils", "lib32-nvidia-utils", "dkms", "linux612-headers"]
        );
        let real_time = machine(&[&card], "6.6.65-rt47-1-MANJARO");
        assert_eq!(candidates(&Nvidia::Current, &real_time)[0], "linux66-rt-nvidia");
    }

    #[test]
    fn the_branch_follows_the_number_of_the_card() {
        assert_eq!(generation(&nvidia("1187")), Nvidia::TooOld);
        assert_eq!(generation(&nvidia("1340")), Nvidia::Branch580);
        assert_eq!(generation(&nvidia("1C82")), Nvidia::Branch580);
        assert_eq!(generation(&nvidia("1e07")), Nvidia::Current);
        assert_eq!(generation("NVIDIA without a number"), Nvidia::Current);
        let old = nvidia("1187");
        let drivers = choose(&machine(&[&old], "6.12.4-arch1-1"), &|_| true, &|_| true);
        assert!(drivers.packages.is_empty() && drivers.notes.len() == 1);
    }

    #[test]
    fn arch_has_its_driver_for_its_own_kernel_and_compiles_it_for_the_others() {
        let card = nvidia("2684");
        let every = ["nvidia", "nvidia-open", "nvidia-open-dkms", "nvidia-dkms"];
        assert_eq!(chosen(&machine(&[&card], "6.12.4-arch1-1"), &every)[0], "nvidia-open");
        let zen = chosen(&machine(&[&card], "6.12.4-zen1-1-zen"), &every);
        assert_eq!(zen[0], "nvidia-open-dkms");
        assert_eq!(zen.last().unwrap(), "linux-zen-headers");
    }

    #[test]
    fn the_driver_that_is_there_is_kept() {
        let card = nvidia("2684");
        let pc = machine(&[&card], "6.12.4-2-MANJARO");
        let drivers = choose(&pc, &|name| name == "linux612-nvidia-open", &|_| true);
        assert_eq!(drivers.packages[0], "linux612-nvidia-open");
    }

    #[test]
    fn a_virtual_machine_draws_with_its_processor() {
        let card = "00:02.0 VGA compatible controller [0300]: VMware SVGA II Adapter [15ad:0405]";
        assert_eq!(chosen(&machine(&[card], "6.12.4-2-MANJARO"), &[]), ["vulkan-swrast"]);
        assert_eq!(choose(&machine(&[], "6.12"), &|_| true, &|_| true).notes.len(), 1);
    }
}
