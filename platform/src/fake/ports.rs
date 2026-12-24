//! Scripts read as the pretended system reads them. A `.sh` is allowed when its first line holds the word
//! `allowed`, or once `gamecore port` allowed it: a test on Windows has no executable bit.

use std::{
    collections::HashMap,
    fs::{self, File},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
};

use serde_json::Value;

use super::controls::Controls;
use crate::{
    Error, Os, PortCommand, PortDesk, PortPermission, PortProgram, Ports, Result, linux_script, roots::Roots,
    windows_script,
};

pub struct FakePorts {
    controls: Arc<Controls>,
    given: Mutex<HashMap<PathBuf, bool>>,
    /// The games are on exFAT, where every file has the executable bit.
    is_without_permissions: Arc<AtomicBool>,
}

impl FakePorts {
    pub fn new(controls: &Arc<Controls>) -> Self {
        let is_without_permissions = Arc::<AtomicBool>::default();
        let of_event = is_without_permissions.clone();
        controls.on("disk-without-permissions", Value::Null, move |_| {
            of_event.store(true, Ordering::SeqCst);
            Ok(())
        });
        Self { controls: controls.clone(), given: Mutex::default(), is_without_permissions }
    }

    fn is_windows(&self) -> bool {
        self.controls.system == Os::Windows
    }
}

impl Ports for FakePorts {
    fn suffix(&self) -> &'static str {
        if self.is_windows() { ".cmd" } else { ".sh" }
    }

    fn needs_permission(&self, file: &Path) -> bool {
        let is_command = |suffix: &std::ffi::OsStr| {
            suffix.eq_ignore_ascii_case("cmd") || suffix.eq_ignore_ascii_case("lnk")
        };
        self.is_windows() && file.extension().is_some_and(is_command)
    }

    fn permission(&self, script: &Path) -> Result<PortPermission> {
        self.controls.check("ports")?;
        if self.is_windows() || self.is_without_permissions.load(Ordering::SeqCst) {
            return Ok(PortPermission::IfListed);
        }
        let given = self.given.lock().unwrap_or_else(PoisonError::into_inner).get(script).copied();
        let is_marked = || -> Result<bool> {
            let text = fs::read(script)?;
            let first_line = text.split(|byte| *byte == b'\n').next().unwrap_or_default();
            Ok(String::from_utf8_lossy(first_line).contains("allowed"))
        };
        Ok(if given.map_or_else(is_marked, Ok)? {
            PortPermission::Allowed
        } else {
            PortPermission::NotAllowed
        })
    }

    fn give_permission(&self, script: &Path, _held: &File, is_given: bool) -> Result<()> {
        self.controls.act("ports", format!("permission {is_given}"))?;
        self.given.lock().unwrap_or_else(PoisonError::into_inner).insert(script.to_owned(), is_given);
        Ok(())
    }

    fn hold(&self, script: &Path) -> Result<File> {
        self.controls.act("ports", "hold")?;
        Ok(File::open(script)?)
    }

    /// Its text stands for what it opens.
    fn shortcut(&self, file: &Path) -> Result<Vec<String>> {
        match fs::read_to_string(file)?.strip_prefix("opens ") {
            Some(program) => Ok(vec![format!("program:   {program}")]),
            None => Err(Error::other("not a shortcut")),
        }
    }

    fn comment<'a>(&self, line: &'a str) -> Option<&'a str> {
        if self.is_windows() { windows_script::comment(line) } else { linux_script::comment(line) }
    }

    fn expand(&self, written: &str, script: &Path, home: &Path) -> PathBuf {
        let expand = if self.is_windows() { windows_script::expand } else { linux_script::expand };
        expand(written, script, home)
    }

    fn command(&self, script: &Path) -> PortCommand {
        match self.is_windows() {
            true => PortCommand { program: script.to_owned(), args: Vec::new() },
            false => PortCommand { program: "/usr/bin/env".into(), args: vec![script.into()] },
        }
    }

    fn script(&self, program: &PortProgram<'_>) -> String {
        if self.is_windows() { windows_script::text(program) } else { linux_script::text(program) }
    }

    fn is_program(&self, file: &Path) -> bool {
        file.is_file() && file.extension().is_some_and(|suffix| suffix.eq_ignore_ascii_case("exe"))
    }

    fn name_fault(&self, name: &str) -> Option<&'static str> {
        windows_script::name_fault(name).filter(|_| self.is_windows())
    }

    fn command_desk(&self, found: Roots, _args: &[String]) -> Result<PortDesk> {
        Ok(PortDesk::Here { roots: found, is_own_window: false })
    }
}
