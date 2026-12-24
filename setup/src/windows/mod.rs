//! Installing on Windows. Written by the package `setup-windows`; until then every call says so.

use std::{
    path::{Path, PathBuf},
    process::{Command, ExitCode},
};

use anyhow::{Result, bail};
use platform::Os;

use crate::{
    secret::Secret,
    settings::{Facts, Settings},
    steps::Common,
    system::{Step, SystemSetup},
};

pub struct Windows;

pub fn session(_arguments: &[String]) -> ExitCode {
    eprintln!("gamecore-session: not written yet");
    ExitCode::FAILURE
}

fn not_ready<T>() -> Result<T> {
    bail!("this part of the installer is not written yet")
}

impl SystemSetup for Windows {
    fn facts(&self) -> Facts {
        Facts {
            os: Os::Windows,
            player: None,
            root: PathBuf::from(r"C:\Program Files\GameCore"),
            data: PathBuf::from(r"C:\GameCore"),
        }
    }

    fn check_system(&self) -> Result<()> {
        not_ready()
    }

    fn state_dir(&self) -> PathBuf {
        platform::roots::Roots::find().state
    }

    fn prepare_state_dir(&self) -> Result<()> {
        not_ready()
    }

    fn protect(&self, _folder: &Path) -> Result<()> {
        not_ready()
    }

    fn steps(&self, _common: Common) -> Vec<Box<dyn Step>> {
        vec![]
    }

    fn is_open(&self) -> bool {
        false
    }

    fn stop_all(&self, _root: &Path) -> Result<()> {
        not_ready()
    }

    fn start_all(&self, _root: &Path) -> Result<()> {
        not_ready()
    }

    fn interface_is_shown(&self) -> Option<bool> {
        None
    }

    fn refresh(&self, _root: &Path) -> Result<()> {
        not_ready()
    }

    fn guard(&self, _is_on: bool) -> Result<()> {
        not_ready()
    }

    fn hand_over(&self, _archive: &Path) -> Result<()> {
        not_ready()
    }

    fn download_dir(&self) -> PathBuf {
        std::env::temp_dir().join("gamecore-update")
    }

    fn as_player(&self, _settings: &Settings, command: Command) -> Command {
        command
    }

    /// The record holds a bare name for an account of this PC.
    fn account(&self, player: &str) -> String {
        match std::env::var("COMPUTERNAME") {
            Ok(pc) if !player.contains('\\') => format!("{pc}\\{player}"),
            _ => player.to_owned(),
        }
    }

    fn give_to_player(&self, _settings: &Settings, _folder: &Path) -> Result<()> {
        not_ready()
    }

    fn addon_python(&self, _data: &Path, _refresh: bool) -> Result<Option<PathBuf>> {
        not_ready()
    }

    fn addon_was_installed(&self, _data: &Path) -> Result<()> {
        Ok(())
    }

    fn is_administrator(&self) -> bool {
        false
    }

    fn open_wizard(&self, _release: &Path, _address: &str) -> Result<()> {
        not_ready()
    }

    fn check_logon_password(&self, _player: &str, _password: &Secret) -> Option<bool> {
        None
    }

    fn defender_lock(&self) -> Option<&'static str> {
        None // not written yet
    }

    fn open_defender(&self, _page: &str) -> Result<()> {
        not_ready()
    }

    fn restart_pc(&self) -> Result<()> {
        not_ready()
    }
}
