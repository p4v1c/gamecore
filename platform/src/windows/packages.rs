//! Windows: no package manager. Only Microsoft's C++ runtime, which some emulators need. Spec 07 §5.

use std::{path::Path, process::Command, time::Duration};

use windows::{
    Win32::{
        Foundation::ERROR_SUCCESS,
        System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RRF_SUBKEY_WOW6464KEY, RegGetValueW},
        UI::Shell::IsUserAnAdmin,
    },
    core::{PCWSTR, w},
};

use crate::{CppRuntime, Error, PackRight, PackageSource, Packages, Result, ask};

/// Microsoft documents the second one, its installer writes both.
const RUNTIME_KEYS: [PCWSTR; 2] = [
    w!(r"SOFTWARE\Microsoft\VisualStudio\14.0\VC\Runtimes\x64"),
    w!(r"SOFTWARE\WOW6432Node\Microsoft\VisualStudio\14.0\VC\Runtimes\x64"),
];
const SETUP_LIMIT: Duration = Duration::from_secs(600);
const DONE: i32 = 0;
/// Another version is already there.
const DONE_BEFORE: i32 = 1638;
const DONE_AFTER_RESTART: [i32; 2] = [3010, 1641];

#[derive(Default)]
pub struct WindowsPackages;

impl Packages for WindowsPackages {
    fn is_installed(&self, _source: &PackageSource) -> Option<bool> {
        None
    }

    fn version(&self, _source: &PackageSource) -> Option<String> {
        None
    }

    fn install(&self, _source: &PackageSource, _line: &mut dyn FnMut(&str)) -> Result<()> {
        Err(Error::Unavailable)
    }

    fn update(&self, _source: &PackageSource, _line: &mut dyn FnMut(&str)) -> Result<()> {
        Err(Error::Unavailable)
    }

    fn remove(&self, _source: &PackageSource, _line: &mut dyn FnMut(&str)) -> Result<()> {
        Err(Error::Unavailable)
    }

    fn set_right(
        &self,
        _pack: &str,
        _right: PackRight,
        _is_given: bool,
        _line: &mut dyn FnMut(&str),
    ) -> Result<()> {
        Ok(())
    }

    fn cpp_runtime(&self) -> Option<CppRuntime> {
        let version = |key| {
            let is_installed = number(key, w!("Installed"))? != 0;
            is_installed.then_some((number(key, w!("Major"))?, number(key, w!("Minor"))?))
        };
        // SAFETY: takes nothing and only reads this process's own token.
        let can_install = unsafe { IsUserAnAdmin() }.as_bool();
        Some(CppRuntime {
            version: RUNTIME_KEYS.into_iter().find_map(version).unwrap_or_default(),
            can_install,
        })
    }

    fn install_cpp_runtime(&self, installer: &Path) -> Result<bool> {
        let answer = ask(Command::new(installer).args(["/install", "/quiet", "/norestart"]), SETUP_LIMIT)?;
        match answer.code {
            Some(DONE | DONE_BEFORE) => Ok(false),
            Some(code) if DONE_AFTER_RESTART.contains(&code) => Ok(true),
            code => Err(Error::other(format!("code {}", code.unwrap_or(-1)))),
        }
    }

    fn allow_running(&self, _file: &Path) -> Result<()> {
        Ok(())
    }
}

fn number(key: PCWSTR, name: PCWSTR) -> Option<u32> {
    let mut value = 0_u32;
    let mut size = size_of::<u32>() as u32;
    // SAFETY: both names are constant and end with a zero; the flags let only a DWORD be written, and `value`
    // and `size` live until the call returns.
    let answer = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key,
            name,
            RRF_RT_REG_DWORD | RRF_SUBKEY_WOW6464KEY,
            None,
            Some((&raw mut value).cast()),
            Some(&raw mut size),
        )
    };
    (answer == ERROR_SUCCESS).then_some(value)
}
