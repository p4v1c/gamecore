//! Covers named by the serial of a disc: no search, no likeness. Spec 03 §3.5.

use super::super::{
    content::picture_suffix,
    web::{self, Answer, Caller},
};
use crate::{App, foundation::url::Url};

const GAMETDB: &str = "https://art.gametdb.com";
const XLENORE: &str = "https://raw.githubusercontent.com/xlenore";

/// `kind` is the pack's `discTag`. `None` for a kind or an id nobody has pictures for.
pub fn cover(app: &App, kind: &str, id: &str) -> Answer<Vec<u8>> {
    let mut fault = None;
    for address in addresses(kind, id) {
        match web::page(app, &Url::new(address), Caller::GameCore) {
            Ok(Some(bytes)) if picture_suffix(&bytes).is_some() => return Ok(Some(bytes)),
            Ok(_) => {}
            Err(unreachable) => fault = Some(unreachable),
        }
    }
    fault.map_or(Ok(None), Err)
}

fn addresses(kind: &str, id: &str) -> Vec<String> {
    if id.is_empty() || !id.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-') {
        return Vec::new();
    }
    let by_region = |letter: usize, folder: &str, suffix: &str| {
        let regions = regions_of(id.chars().nth(letter));
        regions.into_iter().map(|region| format!("{GAMETDB}/{folder}/cover/{region}/{id}.{suffix}")).collect()
    };
    match kind {
        "wii" => by_region(3, "wii", "png"),
        "ps3" => by_region(2, "ps3", "jpg"),
        "psx" | "ps2" => vec![format!("{XLENORE}/{kind}-covers/main/covers/default/{id}.jpg")],
        _ => Vec::new(),
    }
}

/// The region of the disc, then the ones that have the most.
fn regions_of(letter: Option<char>) -> Vec<&'static str> {
    let own = match letter {
        Some('E') => "US",
        Some('J') => "JA",
        Some('K') => "KO",
        Some('W' | 'T') => "ZH",
        Some('D') => "DE",
        Some('F') => "FR",
        Some('I') => "IT",
        Some('S') => "ES",
        Some('H') => "NL",
        Some('U') => "AU",
        Some('R') => "RU",
        _ => "EN",
    };
    let mut regions = vec![own];
    regions.extend(["US", "EN", "JA"].into_iter().filter(|region| *region != own));
    regions
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_letter_of_the_region_comes_first() {
        assert_eq!(
            addresses("wii", "RMCP01"),
            [
                "https://art.gametdb.com/wii/cover/EN/RMCP01.png",
                "https://art.gametdb.com/wii/cover/US/RMCP01.png",
                "https://art.gametdb.com/wii/cover/JA/RMCP01.png",
            ]
        );
        assert_eq!(addresses("ps3", "BLUS12345")[0], "https://art.gametdb.com/ps3/cover/AU/BLUS12345.jpg");
        assert_eq!(
            addresses("ps2", "SLUS-20946"),
            ["https://raw.githubusercontent.com/xlenore/ps2-covers/main/covers/default/SLUS-20946.jpg"]
        );
        assert!(addresses("ps4", "CUSA00001").is_empty());
        assert!(addresses("psx", "../../x").is_empty());
    }
}
