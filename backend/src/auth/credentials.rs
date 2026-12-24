//! `config/auth.json` and `config/auth_secret`: the password and the key of the cookies. Spec 01 §2.11, §3.3.
//!
//! Both are read at each question: `gamecore auth-reset` is another program, and must act at once.
//! Everything here blocks.

use std::{
    io,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

use anyhow::anyhow;
use argon2::{
    Algorithm, Argon2, Params, PasswordHasher, PasswordVerifier, Version, password_hash::phc::PasswordHash,
};
use hmac::{Hmac, KeyInit, Mac};
use platform::files;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha2::Sha256;
use subtle::ConstantTimeEq;

use crate::foundation::{
    errors::Result,
    json_store::{JsonStore, Loaded},
    paths::Paths,
};

/// How long a phone stays signed in.
pub const SESSION_SECONDS: u64 = 30 * 24 * 3600;
const SECRET_BYTES: usize = 32;
/// A shorter file is one that was cut.
const LEAST_SECRET_BYTES: usize = 16;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct Password {
    /// Argon2id, with its parameters: `$argon2id$v=19$m=65536,t=3,p=4$...`.
    hash: String,
    /// Written in every cookie: one more, and all of them are void. Absent is 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    generation: Option<u64>,
    #[serde(flatten)]
    others: Map<String, Value>,
}

impl Password {
    fn generation(&self) -> u64 {
        self.generation.unwrap_or(1)
    }
}

pub struct Credentials {
    password: JsonStore<Password>,
    secret: PathBuf,
}

impl Credentials {
    pub fn new(paths: &Paths) -> Self {
        Self {
            password: JsonStore::new_private(paths.config_file("auth.json"), |_| {}),
            secret: paths.config_file("auth_secret"),
        }
    }

    /// `None`: no password was set. A broken file says the same: it must not cost the sign-in page.
    fn read(&self) -> Option<(std::sync::Arc<Password>, Vec<u8>)> {
        let Loaded::Good(password) = self.password.load() else { return None };
        let secret = self.read_secret().ok()??;
        (!password.hash.is_empty()).then_some((password, secret))
    }

    /// `Ok(None)`: absent, or cut. An error is a file that may be good.
    fn read_secret(&self) -> io::Result<Option<Vec<u8>>> {
        match files::read_shared(&self.secret) {
            Ok(secret) => Ok(Some(secret).filter(|secret| secret.len() >= LEAST_SECRET_BYTES)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub fn is_set(&self) -> bool {
        self.read().is_some()
    }

    /// Takes 64 MB and a good part of a second: one at a time.
    pub fn is_right(&self, password: &str) -> bool {
        let Some((stored, _)) = self.read() else { return false };
        // The parameters are those of the stored text: a hash made with others stays good.
        PasswordHash::new(&stored.hash)
            .is_ok_and(|hash| Argon2::default().verify_password(password.as_bytes(), &hash).is_ok())
    }

    /// Ends every session. `with_new_secret`: also those nobody can count, made with a stolen key.
    pub fn set(&self, password: &str, with_new_secret: bool) -> Result<()> {
        if password.is_empty() {
            return Err(anyhow!("an empty password would open the box to everybody").into());
        }
        let hash = hash(password)?;
        if with_new_secret || self.read_secret()?.is_none() {
            let mut secret = [0; SECRET_BYTES];
            getrandom::fill(&mut secret).map_err(|error| anyhow!("no random bytes: {error}"))?;
            files::write_private_atomically(&self.secret, &secret)?;
        }
        self.password.change(|stored| {
            // From the defaults, a first password has the generation 1.
            stored.generation =
                Some(if stored.hash.is_empty() { 1 } else { stored.generation().saturating_add(1) });
            stored.hash = hash;
            Ok(())
        })
    }

    /// `<expiry>.<generation>.<mac>`. `None`: no password was set.
    pub fn new_cookie(&self) -> Option<String> {
        let (password, secret) = self.read()?;
        let signed = format!("{}.{}", now() + SESSION_SECONDS, password.generation());
        let mac = mac(&secret, &signed)?;
        Some(format!("{signed}.{mac}"))
    }

    pub fn is_cookie_good(&self, cookie: &str) -> bool {
        self.read().is_some_and(|(password, secret)| {
            is_cookie_good(cookie, &secret, password.generation(), now()).unwrap_or(false)
        })
    }
}

fn is_cookie_good(cookie: &str, secret: &[u8], generation: u64, now: u64) -> Option<bool> {
    let (signed, given) = cookie.rsplit_once('.')?;
    let (expiry, of_cookie) = signed.split_once('.')?;
    let number = |text: &str| {
        text.bytes().all(|byte| byte.is_ascii_digit()).then(|| text.parse::<u64>().ok()).flatten()
    };
    let is_ours = bool::from(mac(secret, signed)?.as_bytes().ct_eq(given.as_bytes()));
    Some(is_ours && number(expiry)? >= now && number(of_cookie)? == generation)
}

/// In hexadecimal, as the present edition writes it.
fn mac(secret: &[u8], text: &str) -> Option<String> {
    let mut mac = Hmac::<Sha256>::new_from_slice(secret).ok()?;
    mac.update(text.as_bytes());
    Some(mac.finalize().into_bytes().iter().map(|byte| format!("{byte:02x}")).collect())
}

/// With the parameters of the present edition, which can then still read the file.
fn hash(password: &str) -> Result<String> {
    let made = Params::new(65536, 3, 4, None).map(|params| {
        Argon2::new(Algorithm::Argon2id, Version::V0x13, params).hash_password(password.as_bytes())
    });
    match made {
        Ok(Ok(hash)) => Ok(hash.to_string()),
        Ok(Err(error)) => Err(anyhow!("the password was not hashed: {error}").into()),
        Err(error) => Err(anyhow!("the password was not hashed: {error}").into()),
    }
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

#[cfg(test)]
mod tests {
    use std::fs;

    use platform::roots::Roots;

    use super::*;
    use crate::auth::tests::HEAVY;

    const PRESENT_FILE: &str = include_str!("../../../contract/sandbox/present/auth.json");
    const PRESENT_SECRET: &[u8] = include_bytes!("../../../contract/sandbox/present/auth_secret");

    fn credentials(data: &std::path::Path) -> Credentials {
        fs::create_dir_all(data.join("config")).unwrap();
        let place = |name: &str| data.join(name);
        let roots = Roots {
            root: place("program"),
            data: data.to_owned(),
            state: place("state"),
            home: place("home"),
        };
        Credentials::new(&Paths::new(roots))
    }

    // spec 01 §2.11: files made by the present edition
    #[test]
    fn a_password_of_the_present_edition_still_opens() {
        let _heavy = HEAVY.blocking_lock();
        let folder = tempfile::tempdir().unwrap();
        let credentials = credentials(folder.path());
        fs::write(folder.path().join("config/auth.json"), PRESENT_FILE).unwrap();
        assert!(!credentials.is_set(), "without the key there is no session to give");
        fs::write(folder.path().join("config/auth_secret"), PRESENT_SECRET).unwrap();
        assert!(credentials.is_right("sandbox-password"));
        assert!(!credentials.is_right("Sandbox-password") && !credentials.is_right(""));
        let cookie = credentials.new_cookie().unwrap();
        assert!(cookie.split('.').nth(1) == Some("3") && credentials.is_cookie_good(&cookie));
        // The key stays, or every phone of the house would be signed out by the move.
        credentials.set("another", false).unwrap();
        assert_eq!(fs::read(folder.path().join("config/auth_secret")).unwrap(), PRESENT_SECRET);
        assert!(!credentials.is_cookie_good(&cookie), "but a new password ends the sessions");
    }

    #[test]
    fn a_cookie_of_the_present_edition_is_good_until_its_date() {
        let cookie = include_str!("../../tests/present_cookie.txt").trim();
        let secret: Vec<u8> = (0..32).collect();
        let is_good =
            |cookie: &str, generation, now| is_cookie_good(cookie, &secret, generation, now).unwrap_or(false);
        assert!(is_good(cookie, 3, 1_800_000_000));
        assert!(!is_good(cookie, 3, 1_800_000_001), "its month is over");
        assert!(!is_good(cookie, 4, 0), "the password was changed");
        for forged in [
            cookie.replacen("18", "19", 1),
            cookie.to_uppercase(),
            cookie.trim_end_matches('b').to_owned(),
            "1800000000.3.".to_owned(),
            "1800000000.3".to_owned(),
            "..".to_owned(),
            String::new(),
        ] {
            assert!(!is_good(&forged, 3, 0), "{forged}");
        }
        // Signed, and still no numbers.
        let odd = format!("+9.3.{}", mac(&secret, "+9.3").unwrap());
        assert!(!is_good(&odd, 3, 0));
    }

    // spec 01 R16
    #[test]
    fn a_broken_file_is_no_password_and_no_fault() {
        let folder = tempfile::tempdir().unwrap();
        let credentials = credentials(folder.path());
        fs::write(folder.path().join("config/auth_secret"), PRESENT_SECRET).unwrap();
        for broken in [&b"\xff\xfe\x00not utf-8"[..], b"{ torn", b"[]", b"{}", b"null", b""] {
            fs::write(folder.path().join("config/auth.json"), broken).unwrap();
            assert!(!credentials.is_set() && !credentials.is_right("right"), "{broken:?}");
            assert_eq!(credentials.new_cookie(), None);
            assert!(!credentials.is_cookie_good("1.1.deadbeef"));
        }
    }

    #[test]
    fn a_file_without_a_generation_still_ends_its_sessions() {
        let _heavy = HEAVY.blocking_lock();
        let folder = tempfile::tempdir().unwrap();
        let credentials = credentials(folder.path());
        credentials.set("first", false).unwrap();
        let text = fs::read_to_string(folder.path().join("config/auth.json")).unwrap();
        fs::write(folder.path().join("config/auth.json"), text.replace("generation", "was")).unwrap();
        let cookie = credentials.new_cookie().unwrap();
        assert!(credentials.is_cookie_good(&cookie));
        credentials.set("second", false).unwrap();
        assert!(!credentials.is_cookie_good(&cookie));
    }

    #[test]
    fn a_reset_changes_the_key_and_an_empty_password_changes_nothing() {
        let _heavy = HEAVY.blocking_lock();
        let folder = tempfile::tempdir().unwrap();
        let credentials = credentials(folder.path());
        assert!(credentials.set("", true).is_err());
        assert!(!folder.path().join("config/auth_secret").exists());
        credentials.set("first", false).unwrap();
        let read = || fs::read(folder.path().join("config/auth_secret")).unwrap();
        let before = read();
        credentials.set("second", true).unwrap();
        assert!(read() != before && read().len() == SECRET_BYTES);
        assert!(credentials.is_right("second") && !credentials.is_right("first"));
    }
}
