//! Names that travel between features. One type each, so that a system is never taken for a profile.

use std::fmt;

use serde::{Deserialize, Serialize};

macro_rules! text_id {
    ($(#[$doc:meta])* $name:ident, $is_valid:expr) => {
        $(#[$doc])*
        #[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        #[serde(try_from = "String", into = "String")]
        pub struct $name(String);

        impl $name {
            /// `None`: not a name of this kind, and nothing may be opened with it.
            pub fn parse(text: &str) -> Option<Self> {
                let is_valid: fn(&str) -> bool = $is_valid;
                is_valid(text).then(|| Self(text.to_owned()))
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }

        impl TryFrom<String> for $name {
            type Error = String;

            fn try_from(text: String) -> Result<Self, String> {
                Self::parse(&text).ok_or_else(|| format!("{text:?} is not a valid id"))
            }
        }

        impl From<$name> for String {
            fn from(id: $name) -> Self {
                id.0
            }
        }
    };
}

/// The first byte is a letter or a digit, every other one of those or one of `marks`.
fn is_name(text: &str, marks: &[u8]) -> bool {
    text.bytes().next().is_some_and(|first| first.is_ascii_alphanumeric())
        && text.bytes().all(|byte| byte.is_ascii_alphanumeric() || marks.contains(&byte))
}

text_id!(
    /// One tile of the grid. It names folders under served roots, hence the closed alphabet.
    SystemId,
    |text| text.len() <= 64 && is_name(text, b"._-")
);

text_id!(
    /// One folder of the catalogue.
    PackId,
    |text| is_name(text, b"_-") && !text.bytes().any(|byte| byte.is_ascii_uppercase())
);

text_id!(
    /// One person who plays here: 16 hex digits, never made from the name.
    ProfileId,
    |text| is_name(text, b"")
);

impl From<&PackId> for SystemId {
    /// A pack's tile has the pack's id.
    fn from(pack: &PackId) -> Self {
        Self(pack.0.clone())
    }
}

/// One start of one game. Counted up for the life of the server.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct RunId(pub u64);

/// A game: the file name the library lists, inside one system. For an application, its own id.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct GameKey {
    pub game_key: String,
    pub system_id: SystemId,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_system_id_can_never_leave_its_folder() {
        for good in ["nes", "Mega-Drive", "ps1.old", "3do"] {
            assert!(SystemId::parse(good).is_some(), "{good}");
        }
        for bad in ["", "..", ".hidden", "a/b", r"a\b", "a:b", "a b", "nes\n", &"x".repeat(65)] {
            assert!(SystemId::parse(bad).is_none(), "{bad:?}");
        }
    }

    #[test]
    fn a_pack_is_in_lower_case_and_a_profile_has_no_mark() {
        assert!(PackId::parse("nes").is_some());
        assert!(PackId::parse("Nes").is_none());
        assert!(ProfileId::parse("0f3a").is_some());
        assert!(ProfileId::parse("../x").is_none());
        assert!(serde_json::from_str::<ProfileId>("\"a.b\"").is_err());
    }
}
