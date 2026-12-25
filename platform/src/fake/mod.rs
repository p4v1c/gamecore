//! A PC that answers like a real one and touches nothing: for `npm run dev` and for the tests.
//!
//! Each file keeps its own small state. `Controls` is what they share: the list of what was asked, the
//! concerns a test wants to fail, and the events of `/api/dev/<event>`.

mod audio;
mod bezel_window;
mod bluetooth;
mod controls;
mod desktop_access;
mod disks;
mod display_modes;
mod game_windows;
mod installers;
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
mod usb;
mod wifi;
mod window_driver;

use std::{path::Path, sync::Arc};

use crate::{BezelWindow, Capabilities, Machine, Os};

pub use controls::Controls;

pub fn machine(sandbox: &Path, system: Os) -> Machine {
    let controls = Arc::new(Controls::new(sandbox, system));
    let is_linux = system == Os::Linux;
    let bezel: Arc<dyn BezelWindow> = Arc::new(bezel_window::FakeBezelWindow::new(&controls));
    Machine {
        audio: Arc::new(audio::FakeAudio::new(&controls)),
        bezel_window: is_linux.then_some(bezel),
        bluetooth: Arc::new(bluetooth::FakeBluetooth::new(&controls)),
        desktop_access: Arc::new(desktop_access::FakeDesktopAccess::new(&controls)),
        disks: Arc::new(disks::FakeDisks::new(&controls)),
        display_modes: Arc::new(display_modes::FakeDisplayModes::new(&controls)),
        game_windows: Arc::new(game_windows::FakeGameWindows::new(&controls)),
        installers: Arc::new(installers::FakeInstallers::new(&controls)),
        packages: Arc::new(packages::FakePackages::new(&controls)),
        pad_facts: Arc::new(pads::FakePadFacts::new(&controls)),
        pad_reader: Arc::new(pads::FakePads::new(&controls)),
        ports: Arc::new(ports::FakePorts::new(&controls)),
        power: Arc::new(power::FakePower::new(&controls)),
        processes: Arc::new(processes::FakeProcesses::new(&controls)),
        programs: Arc::new(programs::FakePrograms::new(&controls)),
        screen: Arc::new(screen::FakeScreen::new(&controls)),
        session_tools: Arc::new(session_tools::FakeSessionTools::new(&controls)),
        sleep: Arc::new(sleep::FakeSleep::new(&controls)),
        sound_capture: Arc::new(sound_capture::FakeSoundCapture::new(&controls)),
        stylus: Arc::new(stylus::FakeStylus::new(&controls)),
        usb: Arc::new(usb::FakeUsb::new(&controls)),
        wifi: Arc::new(wifi::FakeWifi::new(&controls)),
        window_driver: Arc::new(window_driver::FakeWindowDriver::new(&controls)),
        computer_name: "gamecore".to_owned(),
        capabilities: Capabilities { system, bezels: is_linux, rest_mode: true, wifi: true, desktop: true },
        fake: Some(controls),
    }
}
