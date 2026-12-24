//! One line of an SDL mapping file: `<GUID>,<name>,a:b0,leftx:a0,platform:Linux,`. Spec 06 §1.8, §1.9.

use platform::Os;

/// 32 hex digits.
const GUID_LENGTH: usize = 32;

/// The fields of a line GameCore has read, borrowed from it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MappingLine<'a> {
    pub guid: &'a str,
    pub name: &'a str,
    /// `a:b0,b:b1,platform:Linux,`
    pub bindings: &'a str,
}

impl<'a> MappingLine<'a> {
    /// `None`: a comment, or half a line, which must not hide a good one.
    pub fn read(line: &'a str) -> Option<Self> {
        let mut parts = line.trim().splitn(3, ',');
        let (guid, name, bindings) = (parts.next()?, parts.next()?.trim(), parts.next()?);
        let is_guid = guid.len() == GUID_LENGTH && guid.bytes().all(|byte| byte.is_ascii_hexdigit());
        (is_guid && !name.is_empty() && !bindings.is_empty()).then_some(Self { guid, name, bindings })
    }

    /// `("leftx", "a0")`, each one.
    pub fn fields(&self) -> impl Iterator<Item = (&'a str, &'a str)> {
        self.bindings
            .split(',')
            .filter_map(|field| field.split_once(':'))
            .map(|(name, token)| (name.trim(), token.trim()))
    }

    pub fn token(&self, wanted: &str) -> Option<&'a str> {
        self.fields().find(|(name, _)| *name == wanted).map(|(_, token)| token)
    }
}

/// The name of a system in a line. SDL ignores the lines of another one.
pub fn platform_name(system: Os) -> &'static str {
    match system {
        Os::Linux => "Linux",
        Os::Windows => "Windows",
    }
}

/// A GUID, or a line that begins with one, without the checksum of the pad's name in bytes 2 and 3.
///
/// SDL2 puts it there; the SDL of RetroArch has none and SDL3 gives some pads another name. Both ignore a
/// line that carries it, and every SDL takes one that does not.
pub fn without_checksum(guid: &str) -> String {
    match (guid.get(..4), guid.get(8..)) {
        (Some(bus), Some(rest)) => format!("{bus}0000{rest}"),
        _ => guid.to_owned(),
    }
}

/// Whether SDL reads this pad by the system's plain driver, as the mapping wizard does. A Sony, Microsoft or
/// Nintendo pad has a driver of SDL's own instead, which numbers the buttons otherwise and needs no mapping.
pub fn is_plain_driver(guid: &str) -> bool {
    let guid = guid.trim();
    guid.len() == GUID_LENGTH && guid.is_ascii() && guid.get(28..30) == Some("00")
}

/// `("054c", "09cc")` of a GUID.
pub fn model_of(guid: &str) -> Option<(String, String)> {
    let swapped =
        |at: usize| Some(format!("{}{}", guid.get(at + 2..at + 4)?, guid.get(at..at + 2)?).to_lowercase());
    Some((swapped(8)?, swapped(16)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    const DS4: &str = "05008fe54c050000cc09000000006800";

    // spec 06 R48
    #[test]
    fn half_a_line_is_no_line() {
        let line = "030000000df000000100000000000000,My Pad,a:b0,leftx:a0,platform:Linux,";
        let read = MappingLine::read(line).unwrap();
        assert_eq!(
            (read.name, read.token("leftx"), read.token("platform")),
            ("My Pad", Some("a0"), Some("Linux"))
        );
        for bad in [
            "# a comment",
            "",
            "030000000df0",
            "030000000df000000100000000000000,,a:b0,",
            "030000000df000000100000000000000,Pad,",
            "zz0000000df000000100000000000000,Pad,a:b0,",
        ] {
            assert_eq!(MappingLine::read(bad), None, "{bad}");
        }
    }

    // spec 06 R52, R59
    #[test]
    fn a_guid_says_its_driver_and_its_model() {
        assert_eq!(without_checksum(DS4), "050000004c050000cc09000000006800");
        assert!(!is_plain_driver(DS4), "a driver of SDL's own");
        assert!(!is_plain_driver("0300000000000000000000000000780"));
        assert!(is_plain_driver("050000004c050000cc09000000810000"));
        assert_eq!(model_of(DS4), Some(("054c".into(), "09cc".into())));
        assert_eq!(model_of("0500"), None);
    }
}
