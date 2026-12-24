//! Rules the server and the installer must read alike: two copies would one day disagree.

/// The first three numbers of a tag. One nobody can read is older than all.
pub fn version_key(tag: &str) -> [u64; 3] {
    let mut numbers = tag.split(|letter: char| !letter.is_ascii_digit()).filter(|digits| !digits.is_empty());
    [(); 3].map(|()| numbers.next().and_then(|digits| digits.parse().ok()).unwrap_or(0))
}

/// `[a-z0-9][a-z0-9-]*`: the name of an addon becomes an argument and the name of a folder.
pub fn is_addon_name(name: &str) -> bool {
    let is_plain = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit();
    name.bytes().next().is_some_and(is_plain) && name.bytes().all(|byte| is_plain(byte) || byte == b'-')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tag_is_compared_by_its_numbers() {
        assert!(version_key("v1.10.0") > version_key("v1.9.9"));
        assert_eq!(version_key("v2.1.0-rc1"), [2, 1, 0]);
        assert_eq!(version_key("nightly"), [0, 0, 0]);
        assert_eq!(version_key("v99999999999999999999.1"), [0, 1, 0]);
    }
}
