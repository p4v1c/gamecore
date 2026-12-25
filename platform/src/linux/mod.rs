//! Linux's side of every trait of `interface/`, one file per concern.

mod audio;
mod bezel_window;
mod bluetooth;
mod desktop_access;
mod disks;
mod display_modes;
pub mod files;
mod game_windows;
mod installers;
mod packages;
mod pads;
mod ports;
mod power;
mod processes;
mod programs;
mod screen;
mod session;
mod session_tools;
mod sleep;
mod sound_capture;
mod stylus;
pub mod terminal;
mod usb;
mod wifi;
mod window_driver;

use std::sync::Arc;

use crate::{Capabilities, Machine, Os, sdl::SdlPads};

pub fn machine() -> Machine {
    Machine {
        audio: Arc::<audio::LinuxAudio>::default(),
        bezel_window: Some(Arc::<bezel_window::LinuxBezelWindow>::default()),
        bluetooth: Arc::<bluetooth::LinuxBluetooth>::default(),
        desktop_access: Arc::<desktop_access::LinuxDesktopAccess>::default(),
        disks: Arc::<disks::LinuxDisks>::default(),
        display_modes: Arc::<display_modes::LinuxDisplayModes>::default(),
        game_windows: Arc::<game_windows::LinuxGameWindows>::default(),
        installers: Arc::<installers::LinuxInstallers>::default(),
        packages: Arc::<packages::LinuxPackages>::default(),
        pad_facts: Arc::<pads::LinuxPadFacts>::default(),
        ports: Arc::<ports::LinuxPorts>::default(),
        power: Arc::<power::LinuxPower>::default(),
        processes: Arc::<processes::LinuxProcesses>::default(),
        programs: Arc::<programs::LinuxPrograms>::default(),
        screen: Arc::<screen::LinuxScreen>::default(),
        session_tools: Arc::<session_tools::LinuxSessionTools>::default(),
        sleep: Arc::<sleep::LinuxSleep>::default(),
        sound_capture: Arc::<sound_capture::LinuxSoundCapture>::default(),
        stylus: Arc::<stylus::LinuxStylus>::default(),
        usb: Arc::<usb::LinuxUsb>::default(),
        wifi: Arc::<wifi::LinuxWifi>::default(),
        window_driver: Arc::<window_driver::LinuxWindowDriver>::default(),
        pad_reader: Arc::<SdlPads>::default(),
        computer_name: std::fs::read_to_string("/proc/sys/kernel/hostname")
            .map(|name| name.trim().to_owned())
            .unwrap_or_default(),
        capabilities: Capabilities {
            system: Os::Linux,
            bezels: true,
            rest_mode: true,
            wifi: true,
            desktop: true,
        },
        #[cfg(feature = "fake")]
        fake: None,
    }
}
