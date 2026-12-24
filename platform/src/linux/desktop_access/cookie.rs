//! The secret of a display, read from an `.Xauthority` file: the X library would only look where the server's
//! own environment says.

use std::{fs, path::Path};

pub const KIND: &[u8] = b"MIT-MAGIC-COOKIE-1";
/// `FamilyLocal` and `FamilyWild`: this PC, and anywhere.
const HERE: [u16; 2] = [256, 65535];

/// `number`: `0` for the display `:0`.
pub fn read(file: &Path, number: &str) -> Option<Vec<u8>> {
    find(&fs::read(file).ok()?, number)
}

/// Each entry: the family, then the address, the display, the kind and the secret, each after its length.
/// The numbers are big-endian on every PC.
fn find(mut bytes: &[u8], number: &str) -> Option<Vec<u8>> {
    fn take_number(bytes: &mut &[u8]) -> Option<u16> {
        let (head, rest) = bytes.split_first_chunk()?;
        *bytes = rest;
        Some(u16::from_be_bytes(*head))
    }
    fn take_text<'a>(bytes: &mut &'a [u8]) -> Option<&'a [u8]> {
        let length = take_number(bytes)?;
        let (text, rest) = bytes.split_at_checked(length.into())?;
        *bytes = rest;
        Some(text)
    }
    loop {
        let family = take_number(&mut bytes)?;
        let _address = take_text(&mut bytes)?;
        let display = take_text(&mut bytes)?;
        let kind = take_text(&mut bytes)?;
        let secret = take_text(&mut bytes)?;
        let is_display = display.is_empty() || display == number.as_bytes();
        if HERE.contains(&family) && is_display && kind == KIND {
            return Some(secret.to_vec());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(family: u16, display: &str, kind: &[u8], secret: &[u8]) -> Vec<u8> {
        let mut bytes = family.to_be_bytes().to_vec();
        for text in [b"tv".as_slice(), display.as_bytes(), kind, secret] {
            bytes.extend(u16::try_from(text.len()).unwrap().to_be_bytes());
            bytes.extend(text);
        }
        bytes
    }

    #[test]
    fn the_secret_of_the_display_is_found() {
        let file = [
            entry(0, "1", KIND, b"network"),
            entry(256, "0", KIND, b"other"),
            entry(256, "1", b"XDM-1", b"other kind"),
            entry(256, "1", KIND, b"right"),
        ]
        .concat();
        assert_eq!(find(&file, "1").unwrap(), b"right");
        assert_eq!(find(&file, "2"), None);
        assert_eq!(find(&entry(65535, "", KIND, b"any"), "4").unwrap(), b"any");
    }

    #[test]
    fn a_torn_file_holds_no_secret() {
        let whole = entry(256, "0", KIND, b"secret");
        for cut in 0..whole.len() {
            assert_eq!(find(&whole[..cut], "0"), None);
        }
    }
}
