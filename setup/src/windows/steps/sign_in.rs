//! Windows signs the player in by itself, so that the console starts into GameCore.
//!
//! The password is tried before anything is written, then kept where Winlogon reads it: a secret of the system
//! (LSA), never the registry in clear, never `install.conf`, never the record.

use anyhow::{Context, Result, bail};
use serde_json::{Map, Value};

use super::{plan_back, take_back, values::to_note};
use crate::{
    record::Record,
    secret::Secret,
    settings::Settings,
    system::{Said, Say, Step},
    windows::{
        win32::{
            accounts,
            registry::{self, Data},
        },
        windows_account::{computer, qualified},
    },
};

pub const WINLOGON: &str = r"HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Winlogon";
/// "Only allow Windows Hello sign-in" hides the sign-in by password, and the automatic one with it.
const HELLO_ONLY: (&str, &str) = (
    r"HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\PasswordLess\Device",
    "DevicePasswordLessBuildVersion",
);
const NOTICES: [&str; 2] = [WINLOGON, r"HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System"];
const SECRET: &str = "DefaultPassword";

const WRONG_PASSWORD: u32 = 1326;
/// Windows takes an empty password at the PC itself only: that is where it signs in.
const EMPTY_PASSWORD: u32 = 1327;
const EXPIRED: [u32; 2] = [1330, 1907];

pub struct SignIn;

/// The account as Winlogon must be given it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Identity {
    name: String,
    domain: String,
}

impl Identity {
    /// A Microsoft account signs in with its e-mail; the PIN of the PC never does.
    fn of(player: &str) -> Result<Self> {
        if player.contains('\\') {
            bail!(
                "{player} is a work or school account, which Windows does not sign in by itself. A local account can be"
            );
        }
        let sid = accounts::sid_of(&qualified(player))?;
        if accounts::microsoft_address(player).is_none() {
            return Ok(Self { name: player.to_owned(), domain: computer() });
        }
        // The one of the account itself, and not an alias.
        let known =
            registry::keys(&format!(r"HKU\{sid}\Software\Microsoft\IdentityCRL\UserExtendedProperties"));
        let address = known.unwrap_or_default().into_iter().find(|name| name.contains('@'));
        let address = address.with_context(|| {
            format!("{player} is a Microsoft account whose e-mail is not on this PC: sign in to it once, then try again")
        })?;
        Ok(Self { name: address, domain: "MicrosoftAccount".to_owned() })
    }

    fn is_set(&self) -> Result<bool> {
        let is = |name, wanted: &str| -> Result<bool> {
            let present = registry::read(WINLOGON, name)?;
            Ok(present.as_ref().and_then(Data::text).is_some_and(|text| text.eq_ignore_ascii_case(wanted)))
        };
        let domain = registry::read(WINLOGON, "DefaultDomainName")?;
        let domain = domain.as_ref().and_then(Data::text).unwrap_or_default();
        Ok(is("AutoAdminLogon", "1")? && is("DefaultUserName", &self.name)? && self.is_of(domain))
    }

    /// Without a domain Windows takes the account of the PC, and signs it in.
    fn is_of(&self, domain: &str) -> bool {
        domain.eq_ignore_ascii_case(&self.domain) || (domain.is_empty() && self.domain == computer())
    }

    fn write(&self) -> Result<()> {
        // One in clear would win over the secret.
        registry::delete(WINLOGON, SECRET)?;
        for (name, value) in [
            ("DefaultUserName", self.name.as_str()),
            ("DefaultDomainName", &self.domain),
            ("AutoAdminLogon", "1"),
        ] {
            registry::write(WINLOGON, name, &value.into())?;
        }
        registry::write(HELLO_ONLY.0, HELLO_ONLY.1, &0.into())
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Trial {
    Good,
    Wrong(String),
    /// The password may be right, but Windows refuses the account.
    Refused(String),
}

fn judge(name: &str, is_empty: bool, answer: std::result::Result<(), u32>) -> Trial {
    match answer {
        Ok(()) => Trial::Good,
        Err(EMPTY_PASSWORD) if is_empty => Trial::Good,
        Err(WRONG_PASSWORD) => {
            Trial::Wrong(format!("this is not the Windows password of {name} (a PIN does not work here)"))
        }
        Err(code) if EXPIRED.contains(&code) => Trial::Refused(format!(
            "{name} cannot sign in by itself: its password has expired. Change it in Windows (Ctrl+Alt+Del), then try again"
        )),
        Err(code) => Trial::Refused(format!(
            "{name} cannot sign in by itself: {}",
            std::io::Error::from_raw_os_error(code.cast_signed())
        )),
    }
}

fn try_it(identity: &Identity, password: &Secret) -> Trial {
    let answer = accounts::try_sign_in(&identity.domain, &identity.name, password);
    judge(&identity.name, password.is_empty(), answer.map_err(|error| error.0))
}

/// `None`: Windows cannot tell, for this account.
pub fn is_password_of(player: &str, password: &Secret) -> Option<bool> {
    match try_it(&Identity::of(player).ok()?, password) {
        Trial::Good => Some(true),
        Trial::Wrong(_) => Some(false),
        Trial::Refused(_) => None,
    }
}

/// Whether nobody has to type anything at the start: only then may a curtain cover the sign-in screen.
pub fn is_effective(settings: &Settings) -> bool {
    settings.signs_in && Identity::of(&settings.player).and_then(|it| it.is_set()).unwrap_or(false)
}

impl Step for SignIn {
    fn name(&self) -> &'static str {
        "configure-autologon"
    }

    fn label(&self) -> &'static str {
        "Automatic sign-in"
    }

    fn is_console_only(&self) -> bool {
        true
    }

    fn plan(&self, settings: &Settings, record: &Record) -> Result<Vec<String>> {
        if !settings.signs_in {
            return Ok(plan_back(self, record));
        }
        let identity = Identity::of(&settings.player)?;
        let mut changes = Vec::new();
        if settings.logon_password.is_some() || !identity.is_set()? {
            changes.push(format!("sign {} in by itself at each start", identity.name));
        }
        if !has_text("ForceAutoLogon", "1")? {
            changes.push("come back to GameCore after a sign-out too".to_owned());
        }
        if registry::read(WINLOGON, "AutoLogonCount")?.is_some() {
            changes.push("drop the limit on the number of automatic sign-ins".to_owned());
        }
        if accounts::password_expires(&settings.player) == Some(true) {
            changes.push(format!(
                "keep the password of {} from expiring, or the sign-in would stop working",
                settings.player
            ));
        }
        Ok(changes)
    }

    fn apply(&self, settings: &Settings, record: &mut Record, say: Say) -> Result<()> {
        if !settings.signs_in {
            return take_back(self, record, say);
        }
        let identity = Identity::of(&settings.player)?;
        if settings.logon_password.is_some() || !identity.is_set()? {
            // Nobody typed one: right for an account that has none.
            let none = Secret::new("");
            let password = settings.logon_password.as_ref().unwrap_or(&none);
            match (try_it(&identity, password), &settings.logon_password) {
                (Trial::Good, _) => self.set(&identity, password, record)?,
                (Trial::Wrong(why) | Trial::Refused(why), Some(_)) => bail!("{why}. Nothing was changed"),
                (_, None) => {
                    say(Said::Warning(format!(
                        "Windows will ask for the password of {} at each start, before GameCore. Install again and type it to change that",
                        settings.player
                    )));
                    return Ok(());
                }
            }
        }
        self.make_it_last(&settings.player, record, say)
    }

    fn undo(&self, record: &Record, _say: Say) -> Result<()> {
        let Some(noted) = super::noted(record, self.name()) else { return Ok(()) };
        if let Some(user) = noted.get("PasswordExpires").and_then(|name| name.as_str())
            && accounts::sid_of(&qualified(user)).is_ok()
        {
            accounts::set_password_expires(user, true)?;
        }
        for name in ["AutoLogonCount", "ForceAutoLogon"] {
            if let Some(before) = noted.get(name) {
                registry::put_back(WINLOGON, name, before)?;
            }
        }
        if !noted.contains_key("AutoAdminLogon") {
            return Ok(());
        }
        let present = registry::read(WINLOGON, "DefaultUserName")?;
        if !was_theirs(noted, present.as_ref().and_then(Data::text)) {
            accounts::store_secret(SECRET, None)?;
        }
        for name in ["AutoAdminLogon", "DefaultUserName", "DefaultDomainName"] {
            registry::put_back(WINLOGON, name, noted.get(name).unwrap_or(&Value::Null))?;
        }
        registry::put_back(HELLO_ONLY.0, HELLO_ONLY.1, noted.get(HELLO_ONLY.1).unwrap_or(&Value::Null))
    }
}

/// An automatic sign-in of the same account, from before GameCore, still needs its password.
fn was_theirs(noted: &Map<String, Value>, present: Option<&str>) -> bool {
    let before = |name| Data::from_json(noted.get(name)?)?.text().map(str::to_owned);
    before("AutoAdminLogon").as_deref() == Some("1")
        && before("DefaultUserName")
            .zip(present)
            .is_some_and(|(before, present)| before.eq_ignore_ascii_case(present))
}

fn has_text(name: &str, wanted: &str) -> Result<bool> {
    Ok(registry::read(WINLOGON, name)?.as_ref().and_then(Data::text) == Some(wanted))
}

impl SignIn {
    fn set(&self, identity: &Identity, password: &Secret, record: &mut Record) -> Result<()> {
        for name in ["AutoAdminLogon", "DefaultUserName", "DefaultDomainName"] {
            record.note(self.name(), name, to_note(registry::read(WINLOGON, name)?))?;
        }
        record.note(self.name(), HELLO_ONLY.1, to_note(registry::read(HELLO_ONLY.0, HELLO_ONLY.1)?))?;
        accounts::store_secret(SECRET, Some(password))?;
        identity.write()
    }

    /// What ends an automatic sign-in after some weeks, or some starts, without a word.
    fn make_it_last(&self, player: &str, record: &mut Record, say: Say) -> Result<()> {
        if !has_text("ForceAutoLogon", "1")? {
            record.note(
                self.name(),
                "ForceAutoLogon",
                to_note(registry::read(WINLOGON, "ForceAutoLogon")?),
            )?;
            registry::write(WINLOGON, "ForceAutoLogon", &"1".into())?;
        }
        if let Some(count) = registry::read(WINLOGON, "AutoLogonCount")? {
            record.note(self.name(), "AutoLogonCount", count.to_json())?;
            registry::delete(WINLOGON, "AutoLogonCount")?;
        }
        if accounts::password_expires(player) == Some(true) {
            record.note(self.name(), "PasswordExpires", player)?;
            accounts::set_password_expires(player, false)?;
        }
        for key in NOTICES {
            for name in ["LegalNoticeCaption", "LegalNoticeText"] {
                let notice = registry::read(key, name)?;
                if notice.as_ref().and_then(Data::text).is_some_and(is_a_notice) {
                    say(Said::Warning(format!(
                        "a notice is set for the sign-in on this PC ({key}, {name}): each start waits until somebody closes it"
                    )));
                }
            }
        }
        Ok(())
    }
}

/// Windows 11 has one of its own, which is a zero.
fn is_a_notice(text: &str) -> bool {
    text.chars().any(|letter| letter != '\0' && !letter.is_whitespace())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    // spec 11 R65
    #[test]
    fn an_account_without_a_password_signs_in_and_a_pin_does_not() {
        assert_eq!(judge("player", true, Err(EMPTY_PASSWORD)), Trial::Good);
        assert!(matches!(judge("player", false, Err(EMPTY_PASSWORD)), Trial::Refused(_)));
        assert!(
            matches!(judge("player", false, Err(WRONG_PASSWORD)), Trial::Wrong(why) if why.contains("PIN"))
        );
        assert!(matches!(judge("player", false, Err(1907)), Trial::Refused(why) if why.contains("expired")));
    }

    // spec 11 R65
    #[test]
    fn the_secret_of_a_sign_in_from_before_gamecore_stays() {
        let noted = |auto: Value, name: Value| {
            Map::from_iter([("AutoAdminLogon".to_owned(), auto), ("DefaultUserName".to_owned(), name)])
        };
        assert!(was_theirs(&noted(json!("1"), json!("Player")), Some("player")));
        assert!(!was_theirs(&noted(json!("1"), json!("other")), Some("player")));
        assert!(!was_theirs(&noted(json!("0"), json!("player")), Some("player")));
        assert!(!was_theirs(&noted(Value::Null, Value::Null), None));
    }

    // Found in a VM: the installer said that Windows would ask for the password, and it did not.
    #[test]
    fn a_sign_in_without_a_domain_is_the_one_of_this_pc() {
        let here = Identity { name: "player".to_owned(), domain: computer() };
        assert!(here.is_of("") && here.is_of(&computer().to_lowercase()) && !here.is_of("OFFICE"));
        let mail = Identity { name: "a@b.c".to_owned(), domain: "MicrosoftAccount".to_owned() };
        assert!(mail.is_of("microsoftaccount") && !mail.is_of(""));
    }

    #[test]
    fn a_work_account_is_refused_in_words() {
        let error = Identity::of(r"OFFICE\player").unwrap_err().to_string();
        assert!(error.contains("work or school"), "{error}");
    }

    #[test]
    fn the_empty_notice_of_windows_11_is_none() {
        assert!(!is_a_notice("\0") && !is_a_notice("  ") && is_a_notice("Private PC"));
    }
}
