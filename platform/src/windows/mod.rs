//! Windows's side of every trait of `interface/`, one file per concern.

mod audio;
mod bluetooth;
mod com;
mod desktop_access;
mod disks;
mod display_modes;
pub mod files;
mod game_windows;
mod installers;
pub mod joysticks;
mod packages;
mod pads;
mod ports;
mod power;
mod processes;
mod programs;
mod screen;
mod session_tools;
mod sleep;
mod sound_capture;
mod stylus;
pub mod terminal;
mod usb;
mod wifi;
mod window_driver;
mod wmi;

use std::sync::Arc;

use crate::{Capabilities, Machine, Os, sdl::SdlPads};

pub fn machine() -> Machine {
    Machine {
        audio: Arc::<audio::WindowsAudio>::default(),
        bluetooth: Arc::<bluetooth::WindowsBluetooth>::default(),
        desktop_access: Arc::<desktop_access::WindowsDesktopAccess>::default(),
        disks: Arc::<disks::WindowsDisks>::default(),
        display_modes: Arc::<display_modes::WindowsDisplayModes>::default(),
        game_windows: Arc::<game_windows::WindowsGameWindows>::default(),
        installers: Arc::<installers::WindowsInstallers>::default(),
        packages: Arc::<packages::WindowsPackages>::default(),
        pad_facts: Arc::<pads::WindowsPadFacts>::default(),
        ports: Arc::<ports::WindowsPorts>::default(),
        power: Arc::<power::WindowsPower>::default(),
        processes: Arc::<processes::WindowsProcesses>::default(),
        programs: Arc::<programs::WindowsPrograms>::default(),
        screen: Arc::<screen::WindowsScreen>::default(),
        session_tools: Arc::<session_tools::WindowsSessionTools>::default(),
        sleep: Arc::<sleep::WindowsSleep>::default(),
        sound_capture: Arc::<sound_capture::WindowsSoundCapture>::default(),
        stylus: Arc::<stylus::WindowsStylus>::default(),
        usb: Arc::<usb::WindowsUsb>::default(),
        wifi: Arc::<wifi::WindowsWifi>::default(),
        window_driver: Arc::<window_driver::WindowsWindowDriver>::default(),
        bezel_window: None,
        pad_reader: Arc::<SdlPads>::default(),
        computer_name: std::env::var("COMPUTERNAME").unwrap_or_default(),
        capabilities: Capabilities {
            system: Os::Windows,
            bezels: false,
            rest_mode: true,
            wifi: true,
            desktop: true,
        },
        #[cfg(feature = "fake")]
        fake: None,
    }
}
