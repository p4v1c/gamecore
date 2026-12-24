//! What a profile is, and the rules of its name and its look. Spec 04 §1.1, §3.

use jiff::Timestamp;
use serde::{Deserialize, Deserializer, Serialize, de::DeserializeOwned};
use serde_json::{Map, Value};
use unicode_properties::{GeneralCategory, UnicodeGeneralCategory};

use crate::foundation::{Error, ProfileId, errors::Result, text};

const LONGEST_NAME: usize = 20;
/// What the first profile was called before it started without a name. Nobody chose it.
const FORMER_DEFAULT_NAME: &str = "Player 1";
/// White initials read well on every one. The order is the one of the page.
pub const PALETTE: [(&str, &str); 8] = [
    (FIRST_COLOR, "Ember"),
    ("#127a6d", "Teal"),
    ("#2563a8", "Blue"),
    ("#3f7d20", "Green"),
    ("#b3261e", "Red"),
    ("#4b5563", "Slate"),
    ("#a3245c", "Rose"),
    ("#8a6a00", "Ochre"),
];
const FIRST_COLOR: &str = "#b8501b";
/// Drawn by the interface: `frontend/src/settings/avatars.js`.
const AVATARS: [&str; 11] =
    ["cat", "dog", "fox", "bear", "panda", "rabbit", "owl", "frog", "penguin", "lion", "koala"];

/// One person, as `config/profiles/profiles.json` and the routes write them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Profile {
    pub id: ProfileId,
    /// Empty: a box where nobody made profiles.
    pub name: String,
    /// `#rrggbb`.
    #[serde(default, deserialize_with = "or_default")]
    pub color: String,
    #[serde(default, deserialize_with = "or_default")]
    pub avatar: Option<String>,
    #[serde(default, deserialize_with = "or_default")]
    pub created: String,
    /// The first one, whose saves and hours stay where they were before profiles.
    #[serde(default, deserialize_with = "or_default")]
    pub primary: bool,
    /// Outer `None`: never chosen. Inner `None`: the built-in look, chosen.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "text_or_null")]
    pub theme: Option<Option<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "or_default")]
    pub controllers: Option<Vec<ProfilePad>>,
    /// What this version does not know, kept as it is.
    #[serde(flatten)]
    pub others: Map<String, Value>,
}

/// A pad shown on a profile. Nothing follows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfilePad {
    pub id: String,
    pub name: String,
}

/// The whole file. An empty list or an entry without an id is a broken file, which the store puts aside.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Book {
    #[serde(default, deserialize_with = "or_default")]
    pub active: String,
    #[serde(default, deserialize_with = "or_default")]
    pub auto_login: bool,
    #[serde(deserialize_with = "at_least_one")]
    pub profiles: Vec<Profile>,
    #[serde(flatten)]
    pub others: Map<String, Value>,
}

/// A key that is there with `null` is a choice, unlike an absent one.
pub fn even_null<'de, D: Deserializer<'de>>(
    from: D,
) -> std::result::Result<Option<Option<String>>, D::Error> {
    Option::deserialize(from).map(Some)
}

/// A value of another kind counts as absent: it must not cost everybody his profile.
fn or_default<'de, D: Deserializer<'de>, T: DeserializeOwned + Default>(
    from: D,
) -> std::result::Result<T, D::Error> {
    Ok(serde_json::from_value(Value::deserialize(from)?).unwrap_or_default())
}

fn text_or_null<'de, D: Deserializer<'de>>(from: D) -> std::result::Result<Option<Option<String>>, D::Error> {
    Ok(serde_json::from_value(Value::deserialize(from)?).ok())
}

fn at_least_one<'de, D: Deserializer<'de>>(from: D) -> std::result::Result<Vec<Profile>, D::Error> {
    let profiles = Vec::deserialize(from)?;
    if profiles.is_empty() {
        return Err(serde::de::Error::custom("no profile in the list"));
    }
    Ok(profiles)
}

impl Profile {
    pub fn new(name: String, color: String, avatar: Option<String>) -> Result<Self> {
        Ok(Self {
            id: new_id()?,
            name,
            color,
            avatar,
            created: text::utc_text(Timestamp::from_second(Timestamp::now().as_second())?),
            primary: false,
            theme: None,
            controllers: None,
            others: Map::new(),
        })
    }

    /// The one a box starts with: it owns the saves and the hours made before profiles.
    pub fn first() -> Result<Self> {
        Ok(Self { primary: true, ..Self::new(String::new(), FIRST_COLOR.to_owned(), None)? })
    }
}

/// Never made from the name: a rename must move no save.
fn new_id() -> Result<ProfileId> {
    let mut bytes = [0; 8];
    getrandom::fill(&mut bytes).map_err(|error| anyhow::anyhow!("no random number: {error}"))?;
    let digits: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    Ok(ProfileId::try_from(digits).map_err(anyhow::Error::msg)?)
}

impl Book {
    /// After a read and before a write: what a hand or an older version left.
    pub fn repair(&mut self) {
        let is_alone = self.profiles.len() == 1;
        let has_primary = self.profiles.iter().any(|profile| profile.primary);
        let Some(first) = self.profiles.first_mut() else { return };
        first.primary |= !has_primary;
        if is_alone && first.name == FORMER_DEFAULT_NAME {
            first.name.clear();
        }
        let first = first.id.to_string();
        for profile in &mut self.profiles {
            profile.avatar.take_if(|avatar| !AVATARS.contains(&avatar.as_str()));
            if profile.color.is_empty() {
                FIRST_COLOR.clone_into(&mut profile.color);
            }
        }
        if self.find(&self.active).is_err() {
            self.active = first;
        }
    }

    pub fn find(&self, id: &str) -> Result<&Profile> {
        self.profiles.iter().find(|profile| profile.id.as_str() == id).ok_or_else(unknown_profile)
    }

    pub fn find_mut(&mut self, id: &str) -> Result<&mut Profile> {
        self.profiles.iter_mut().find(|profile| profile.id.as_str() == id).ok_or_else(unknown_profile)
    }

    pub fn primary(&self) -> Result<&Profile> {
        self.profiles.iter().find(|profile| profile.primary).ok_or_else(unknown_profile)
    }

    /// Who leaves keeps what he wore, and who arrives for the first time gets the look of a new box: never the
    /// last pick of somebody else. Both were chosen by nobody until themes followed the profiles.
    pub fn switch(&mut self, id: &str, worn: Option<String>, shipped: Option<String>) -> Result<Profile> {
        let leaving = self.active.clone();
        self.find_mut(&leaving)?.theme.get_or_insert(worn);
        let arriving = self.find_mut(id)?;
        arriving.theme.get_or_insert(shipped);
        let arrived = arriving.clone();
        id.clone_into(&mut self.active);
        Ok(arrived)
    }

    /// The name as it is kept. `own`: the profile that bears it already.
    pub fn clean_name(&self, written: &str, own: Option<&str>) -> Result<String> {
        // Python also splits at these four, which Unicode does not call spaces.
        let is_space = |sign: char| sign.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&sign);
        let words: Vec<_> = written.split(is_space).filter(|word| !word.is_empty()).collect();
        let name = words.join(" ");
        if name.is_empty() {
            return Err(Error::bad_request("Enter a name."));
        }
        if name.chars().count() > LONGEST_NAME || !name.chars().all(is_printable) {
            return Err(Error::bad_request(format!("Use up to {LONGEST_NAME} letters, numbers or symbols.")));
        }
        let is_taken = |other: &&Profile| fold(&other.name) == fold(&name) && Some(other.id.as_str()) != own;
        match self.profiles.iter().find(is_taken) {
            Some(other) => Err(Error::conflict(format!("{} is already a profile.", other.name))),
            None => Ok(name),
        }
    }

    /// The first colour nobody has.
    pub fn free_color(&self) -> &'static str {
        let is_free = |color: &&str| self.profiles.iter().all(|profile| profile.color != *color);
        PALETTE.iter().map(|(color, _)| *color).find(is_free).unwrap_or(FIRST_COLOR)
    }
}

fn unknown_profile() -> Error {
    Error::not_found("No such profile.")
}

pub fn check_look(color: Option<&str>, avatar: Option<&str>) -> Result<()> {
    if color.is_some_and(|color| PALETTE.iter().all(|(known, _)| *known != color)) {
        return Err(Error::bad_request("Pick a colour from the list."));
    }
    if avatar.is_some_and(|avatar| !AVATARS.contains(&avatar)) {
        return Err(Error::bad_request("Unknown avatar."));
    }
    Ok(())
}

/// Python's `str.isprintable`, for one character.
fn is_printable(sign: char) -> bool {
    use GeneralCategory::*;
    sign == ' '
        || !matches!(
            sign.general_category(),
            Control
                | Format
                | Surrogate
                | PrivateUse
                | Unassigned
                | LineSeparator
                | ParagraphSeparator
                | SpaceSeparator
        )
}

/// Python's `str.casefold` for the letters of names. Signs that stand for two letters, such as `ﬁ`, are kept.
fn fold(name: &str) -> String {
    let lower: String = name.chars().flat_map(char::to_lowercase).collect();
    lower.replace('ß', "ss").replace('ς', "σ")
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn book(profiles: Value) -> std::result::Result<Book, serde_json::Error> {
        let mut book: Book = serde_json::from_value(profiles)?;
        book.repair();
        Ok(book)
    }

    fn two() -> Book {
        book(json!({"active": "a1", "profiles": [
            {"id": "a1", "name": "Maple", "color": "#b8501b", "primary": true},
            {"id": "b2", "name": "Straße", "color": "#127a6d"}]}))
        .unwrap()
    }

    fn is_same(one: &str, other: &str) -> bool {
        fold(one) == fold(other)
    }

    // spec 04 R2, X9
    #[test]
    fn a_name_is_trimmed_checked_and_unique_whatever_its_case() {
        let book = two();
        assert_eq!(book.clean_name("  Ana \t  Lou ", None).unwrap(), "Ana Lou");
        assert_eq!(book.clean_name("Zoé ☂ 9", None).unwrap(), "Zoé ☂ 9");
        assert_eq!(book.clean_name(&"é".repeat(20), None).unwrap().chars().count(), 20);
        let long = "x".repeat(21);
        for bad in ["", "   ", long.as_str(), "a\u{7}b", "a\u{200d}b", "a\u{e000}b", "a\u{378}b"] {
            assert!(book.clean_name(bad, None).is_err(), "{bad:?}");
        }
        for taken in ["maple", "MAPLE", "STRASSE", "strasse"] {
            assert!(matches!(book.clean_name(taken, None), Err(Error::Refused { status, .. })
                if status.as_u16() == 409));
        }
        assert_eq!(book.clean_name("MAPLE", Some("a1")).unwrap(), "MAPLE", "his own name");
        // Where a detour through capitals and Python's casefold part.
        assert!(is_same("ΟΔΟΣ", "οδος") && is_same("ẞ", "ss") && is_same("İ", "i\u{307}"));
        assert!(!is_same("Isıl", "Isil"), "without a dot it is another letter");
    }

    // spec 04 R9
    #[test]
    fn what_a_hand_or_an_older_version_left_is_repaired() {
        let alone = json!({"active": 7, "profiles": [{"id": "a1", "name": "Player 1", "avatar": "rocket"}]});
        let alone = book(alone).unwrap();
        assert_eq!((alone.active.as_str(), alone.profiles[0].name.as_str()), ("a1", ""));
        assert_eq!(alone.profiles[0].avatar, None);
        assert!(alone.primary().unwrap().primary);

        let chosen = json!({"active": "gone", "profiles": [
            {"id": "a1", "name": "Player 1"}, {"id": "b2", "name": "Ana", "avatar": "owl"}]});
        let chosen = book(chosen).unwrap();
        assert_eq!(chosen.active, "a1");
        assert_eq!(chosen.profiles[0].name, "Player 1", "somebody else is there: it is a name");
        assert_eq!(chosen.profiles[1].avatar.as_deref(), Some("owl"));
    }

    // spec 04 R7, R31
    #[test]
    fn a_file_of_another_shape_is_refused() {
        for bad in [
            json!({}),
            json!({"profiles": []}),
            json!({"profiles": [{"name": "x"}]}),
            json!({"profiles": [{"id": "a1"}]}),
            json!({"profiles": [{"id": "../../x", "name": "x"}]}),
        ] {
            assert!(book(bad.clone()).is_err(), "{bad}");
        }
    }

    // spec 04 §3: only a missing id or name makes a broken file
    #[test]
    fn one_odd_field_does_not_cost_everybody_his_profile() {
        for odd in [
            json!({"color": null}),
            json!({"avatar": 5}),
            json!({"created": null}),
            json!({"primary": null}),
            json!({"theme": 3}),
            json!({"controllers": null}),
            json!({"controllers": [{"id": "054c:0ce6", "name": null}]}),
        ] {
            let mut second = json!({"id": "b2", "name": "Robin", "color": "#127a6d"});
            second.as_object_mut().unwrap().extend(odd.as_object().unwrap().clone());
            let first = json!({"id": "a1", "name": "Maple", "primary": true});
            let read =
                book(json!({"active": "b2", "auto_login": "yes", "profiles": [first, second]})).unwrap();
            assert_eq!((read.active.as_str(), read.profiles.len()), ("b2", 2), "{odd}");
            assert_eq!(read.profiles[1].theme, None);
        }
    }

    // spec 04 R11
    #[test]
    fn the_pictures_are_those_the_interface_draws() {
        let drawn = concat!(env!("CARGO_MANIFEST_DIR"), "/../frontend/src/settings/avatars.js");
        let drawn = std::fs::read_to_string(drawn).unwrap();
        let names = regex::Regex::new(r"(?m)^  \['(\w+)', '").unwrap();
        let mut found: Vec<_> = names.captures_iter(&drawn).map(|name| name[1].to_owned()).collect();
        let mut known = AVATARS.map(str::to_owned).to_vec();
        found.sort();
        known.sort();
        assert_eq!(found, known);
    }

    #[test]
    fn an_absent_theme_is_not_the_built_in_one() {
        let read = |text: &str| serde_json::from_str::<Profile>(text).unwrap();
        assert_eq!(read(r#"{"id":"a1","name":"x"}"#).theme, None);
        let chosen = read(r#"{"id":"a1","name":"x","theme":null,"note":1}"#);
        assert_eq!(chosen.theme, Some(None));
        let written = serde_json::to_value(&chosen).unwrap();
        assert_eq!((&written["theme"], &written["note"]), (&Value::Null, &json!(1)));
        assert!(written.as_object().unwrap().contains_key("theme"));
    }

    // spec 04 R12
    #[test]
    fn a_theme_never_passes_from_one_profile_to_another() {
        let mut book = two();
        let (neon, shipped) = (Some("neon".to_owned()), Some("plain".to_owned()));
        let arrived = book.switch("b2", neon.clone(), shipped.clone()).unwrap();
        assert_eq!(arrived.theme, Some(shipped.clone()), "the look of a new box");
        assert_eq!(book.find("a1").unwrap().theme, Some(neon.clone()));
        book.find_mut("b2").unwrap().theme = Some(None);
        assert_eq!(book.switch("a1", None, shipped.clone()).unwrap().theme, Some(neon));
        assert_eq!(book.switch("b2", None, shipped).unwrap().theme, Some(None), "the built-in look, chosen");
        assert_eq!(book.active, "b2");
    }

    #[test]
    fn a_new_colour_is_one_nobody_has() {
        assert_eq!(two().free_color(), "#2563a8");
    }
}
