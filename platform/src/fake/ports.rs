//! A script is a port when its first line holds the word `allowed`.

use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

use sha2::{Digest, Sha256};

use super::controls::Controls;
use crate::{EnvChange, HeldScript, Os, PortCommand, PortPermission, Ports, Result};

pub struct FakePorts {
    controls: Arc<Controls>,
}

impl FakePorts {
    pub fn new(controls: &Arc<Controls>) -> Self {
        Self { controls: controls.clone() }
    }
}

impl Ports for FakePorts {
    fn suffix(&self) -> &'static str {
        match self.controls.system {
            Os::Linux => ".sh",
            Os::Windows => ".cmd",
        }
    }

    fn needs_permission(&self, file: &Path) -> bool {
        self.controls.system == Os::Windows
            && file.extension().is_some_and(|suffix| suffix == "cmd" || suffix == "lnk")
    }

    fn permission(&self, script: &Path) -> Result<PortPermission> {
        let held = self.hold(script)?;
        if self.controls.system == Os::Windows {
            return Ok(PortPermission::IfListed(held.sha256));
        }
        let first_line = held.text.split(|byte| *byte == b'\n').next().unwrap_or_default();
        let is_allowed = String::from_utf8_lossy(first_line).contains("allowed");
        Ok(if is_allowed { PortPermission::Allowed } else { PortPermission::NotAllowed })
    }

    fn hold(&self, script: &Path) -> Result<HeldScript> {
        self.controls.check("ports")?;
        let text = fs::read(script)?;
        let sha256 = Sha256::digest(&text).into();
        Ok(HeldScript { text, sha256, file: None })
    }

    fn comment<'a>(&self, line: &'a str) -> Option<&'a str> {
        line.trim_start().strip_prefix('#').map(str::trim)
    }

    fn expand(&self, written: &str, script: &Path, home: &Path) -> PathBuf {
        match written.strip_prefix("~/") {
            Some(rest) => home.join(rest),
            None => script.parent().unwrap_or(home).join(written),
        }
    }

    fn command(&self, script: &Path, saves: Option<&Path>) -> PortCommand {
        let set = saves.map(|folder| ("GAMECORE_SAVES_DIR".into(), folder.into())).into_iter().collect();
        PortCommand {
            program: script.to_owned(),
            args: Vec::new(),
            env: EnvChange { set, remove: Vec::new() },
        }
    }
}
