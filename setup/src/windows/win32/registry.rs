//! Values of the registry, by the paths the install record uses: `HKLM:\SOFTWARE\...`.

use std::path::Path;

use anyhow::{Context, Result, bail};
use serde_json::{Value as Json, json};
use windows::{
    Win32::{
        Foundation::{ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_PATH_NOT_FOUND, WIN32_ERROR},
        System::Registry::{
            HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, HKEY_USERS, KEY_READ, KEY_WOW64_64KEY, KEY_WRITE,
            REG_BINARY, REG_DWORD, REG_EXPAND_SZ, REG_MULTI_SZ, REG_OPTION_NON_VOLATILE, REG_SAM_FLAGS,
            REG_SZ, REG_VALUE_TYPE, RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegDeleteValueW,
            RegEnumKeyExW, RegFlushKey, RegLoadKeyW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
            RegUnLoadKeyW,
        },
    },
    core::{HSTRING, PCWSTR, PWSTR},
};

use super::text::{from_wide, wide};

/// The kinds GameCore writes. Any other one is read as `Raw`, and written only to put it back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Data {
    Number(u32),
    Text(String),
    /// Holds names like `%SystemRoot%`.
    Expand(String),
    List(Vec<String>),
    Raw(u32, Vec<u8>),
}

impl Data {
    /// As the install record keeps it.
    pub fn to_json(&self) -> Json {
        match self {
            Self::Number(number) => (*number).into(),
            Self::Text(text) => text.as_str().into(),
            Self::Expand(text) => json!({ "expand": text }),
            Self::List(texts) => texts.clone().into(),
            Self::Raw(kind, bytes) => json!({ "kind": kind, "bytes": bytes }),
        }
    }

    /// `None`: there was no value. PowerShell wrote a number over 2^31 as a negative one.
    pub fn from_json(noted: &Json) -> Option<Self> {
        match noted {
            Json::Number(number) => number.as_i64().map(|number| Self::Number(number as u32)),
            Json::String(text) => Some(Self::Text(text.clone())),
            // The Python edition noted bytes as a list of numbers.
            Json::Array(numbers) if numbers.iter().any(Json::is_number) => {
                Some(Self::Raw(REG_BINARY.0, serde_json::from_value(noted.clone()).ok()?))
            }
            Json::Array(texts) => {
                Some(Self::List(texts.iter().filter_map(Json::as_str).map(str::to_owned).collect()))
            }
            Json::Object(noted) => match noted.get("expand") {
                Some(text) => text.as_str().map(|text| Self::Expand(text.to_owned())),
                None => {
                    let bytes = serde_json::from_value(noted.get("bytes")?.clone()).ok()?;
                    Some(Self::Raw(u32::try_from(noted.get("kind")?.as_u64()?).ok()?, bytes))
                }
            },
            _ => None,
        }
    }

    pub fn number(&self) -> Option<u32> {
        match self {
            Self::Number(number) => Some(*number),
            // Winlogon keeps its switches as texts.
            Self::Text(text) => text.trim().parse().ok(),
            _ => None,
        }
    }

    pub fn text(&self) -> Option<&str> {
        match self {
            Self::Text(text) | Self::Expand(text) => Some(text),
            _ => None,
        }
    }

    fn parse(kind: REG_VALUE_TYPE, bytes: &[u8]) -> Self {
        let letters: Vec<u16> =
            bytes.as_chunks::<2>().0.iter().map(|pair| u16::from_le_bytes(*pair)).collect();
        match kind {
            REG_DWORD if let Ok(number) = bytes.try_into() => Self::Number(u32::from_le_bytes(number)),
            REG_SZ => Self::Text(from_wide(&letters)),
            REG_EXPAND_SZ => Self::Expand(from_wide(&letters)),
            REG_MULTI_SZ => Self::List(
                letters.split(|letter| *letter == 0).filter(|text| !text.is_empty()).map(from_wide).collect(),
            ),
            _ => Self::Raw(kind.0, bytes.to_owned()),
        }
    }

    fn bytes(&self) -> (REG_VALUE_TYPE, Vec<u8>) {
        let bytes = |text: &str| wide(text).into_iter().flat_map(u16::to_le_bytes).collect::<Vec<u8>>();
        match self {
            Self::Number(number) => (REG_DWORD, number.to_le_bytes().to_vec()),
            Self::Text(text) => (REG_SZ, bytes(text)),
            Self::Expand(text) => (REG_EXPAND_SZ, bytes(text)),
            // Each ends with a zero, and the list with one more.
            Self::List(texts) => {
                (REG_MULTI_SZ, texts.iter().flat_map(|text| bytes(text)).chain([0, 0]).collect())
            }
            Self::Raw(kind, bytes) => (REG_VALUE_TYPE(*kind), bytes.clone()),
        }
    }
}

impl From<u32> for Data {
    fn from(number: u32) -> Self {
        Self::Number(number)
    }
}

impl From<&str> for Data {
    fn from(text: &str) -> Self {
        Self::Text(text.to_owned())
    }
}

struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: opened by us, and closed once.
        let _ = unsafe { RegCloseKey(self.0) };
    }
}

fn split(path: &str) -> Result<(HKEY, HSTRING)> {
    let (hive, rest) = path.split_once('\\').unwrap_or((path, ""));
    let hive = match hive.trim_end_matches(':') {
        "HKLM" => HKEY_LOCAL_MACHINE,
        "HKCU" => HKEY_CURRENT_USER,
        "HKU" => HKEY_USERS,
        other => bail!("{other} is not a part of the registry"),
    };
    Ok((hive, HSTRING::from(rest)))
}

fn is_missing(error: WIN32_ERROR) -> bool {
    error == ERROR_FILE_NOT_FOUND || error == ERROR_PATH_NOT_FOUND
}

fn open(path: &str, rights: REG_SAM_FLAGS) -> Result<Option<Key>> {
    let (hive, name) = split(path)?;
    let mut key = HKEY::default();
    // SAFETY: the name ends with a zero, and `key` receives what `Key` closes.
    match unsafe { RegOpenKeyExW(hive, &name, None, rights | KEY_WOW64_64KEY, &raw mut key) } {
        error if is_missing(error) => Ok(None),
        answer => {
            answer.ok().with_context(|| path.to_owned())?;
            Ok(Some(Key(key)))
        }
    }
}

fn create(path: &str) -> Result<Key> {
    let (hive, name) = split(path)?;
    let mut key = HKEY::default();
    // SAFETY: the name ends with a zero, and `key` receives what `Key` closes.
    unsafe {
        RegCreateKeyExW(
            hive,
            &name,
            None,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_READ | KEY_WRITE | KEY_WOW64_64KEY,
            None,
            &raw mut key,
            None,
        )
    }
    .ok()
    .with_context(|| path.to_owned())?;
    Ok(Key(key))
}

/// `None`: no such key, or no such value in it.
pub fn read(path: &str, name: &str) -> Result<Option<Data>> {
    let Some(key) = open(path, KEY_READ)? else { return Ok(None) };
    let text = HSTRING::from(name);
    let mut room = vec![0_u8; 256];
    loop {
        let (mut kind, mut size) = (REG_VALUE_TYPE::default(), u32::try_from(room.len())?);
        // SAFETY: the key is open; `room` has the size that is given.
        let answer = unsafe {
            RegQueryValueExW(
                key.0,
                &text,
                None,
                Some(&raw mut kind),
                Some(room.as_mut_ptr()),
                Some(&raw mut size),
            )
        };
        match answer {
            ERROR_MORE_DATA => room.resize(size as usize, 0),
            error if is_missing(error) => return Ok(None),
            answer => {
                answer.ok().with_context(|| format!(r"{path}\{name}"))?;
                return Ok(Some(Data::parse(kind, room.get(..size as usize).unwrap_or_default())));
            }
        }
    }
}

pub fn write(path: &str, name: &str, data: &Data) -> Result<()> {
    let key = create(path)?;
    let (kind, bytes) = data.bytes();
    // SAFETY: the key is open; the name and the bytes outlive the call.
    unsafe { RegSetValueExW(key.0, &HSTRING::from(name), None, kind, Some(&bytes)) }
        .ok()
        .with_context(|| format!(r"{path}\{name}"))
}

pub fn delete(path: &str, name: &str) -> Result<()> {
    let Some(key) = open(path, KEY_WRITE)? else { return Ok(()) };
    // SAFETY: the key is open and the name ends with a zero.
    match unsafe { RegDeleteValueW(key.0, &HSTRING::from(name)) } {
        error if is_missing(error) => Ok(()),
        answer => answer.ok().with_context(|| format!(r"{path}\{name}")),
    }
}

/// What the record noted takes its place again. `null`: there was nothing.
pub fn put_back(path: &str, name: &str, noted: &Json) -> Result<()> {
    match Data::from_json(noted) {
        Some(data) => write(path, name, &data),
        None => delete(path, name),
    }
}

pub fn has_key(path: &str) -> Result<bool> {
    Ok(open(path, KEY_READ)?.is_some())
}

/// The key and all that is under it.
pub fn delete_key(path: &str) -> Result<()> {
    let (hive, name) = split(path)?;
    if name.is_empty() {
        bail!("{path} is a whole part of the registry");
    }
    // SAFETY: the name ends with a zero, and is not empty: that would empty the hive.
    match unsafe { RegDeleteTreeW(hive, &name) } {
        error if is_missing(error) => Ok(()),
        answer => answer.ok().with_context(|| path.to_owned()),
    }
}

pub fn keys(path: &str) -> Result<Vec<String>> {
    let Some(key) = open(path, KEY_READ)? else { return Ok(vec![]) };
    let mut names = Vec::new();
    // 255 letters is the longest name of a key.
    let mut room = [0_u16; 256];
    for at in 0.. {
        let mut size = room.len() as u32;
        let name = Some(PWSTR(room.as_mut_ptr()));
        // SAFETY: the key is open; `room` has the size that is given.
        if unsafe { RegEnumKeyExW(key.0, at, name, &raw mut size, None, None, None, None) }.is_err() {
            break;
        }
        names.push(from_wide(room.get(..size as usize).unwrap_or_default()));
    }
    Ok(names)
}

/// On the disk now, and not in the half minute Windows gives itself: the power may go before.
pub fn flush(path: &str) -> Result<()> {
    let Some(key) = open(path, KEY_READ)? else { return Ok(()) };
    // SAFETY: the key is open.
    unsafe { RegFlushKey(key.0) }.ok().with_context(|| path.to_owned())
}

/// The settings of an account that is not signed in, from its `NTUSER.DAT`. Taken out when it is dropped.
pub struct Hive {
    name: HSTRING,
}

impl Hive {
    /// Under `HKU\<name>`.
    pub fn load(file: &Path, name: &str) -> Result<Self> {
        super::token::enable_privilege("SeRestorePrivilege")?;
        super::token::enable_privilege("SeBackupPrivilege")?;
        let name = HSTRING::from(name);
        // SAFETY: both texts end with a zero and outlive the call.
        unsafe { RegLoadKeyW(HKEY_USERS, &name, &HSTRING::from(file)) }
            .ok()
            .with_context(|| file.display().to_string())?;
        Ok(Self { name })
    }
}

impl Drop for Hive {
    fn drop(&mut self) {
        // SAFETY: the name is the one that was loaded.
        let answer = unsafe { RegUnLoadKeyW(HKEY_USERS, &self.name) };
        if let Err(error) = answer.ok() {
            log::warn!("the settings of the account stay open until the next start: {error}");
        }
    }
}
