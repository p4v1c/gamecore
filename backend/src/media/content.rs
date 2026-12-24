//! What a downloaded file really is. ScreenScraper answers 200 with a sentence, and every address of its
//! pictures ends in `.php`. Spec 03 §2.6.

use std::{fs::File, io::Read, path::Path};

/// Enough for every signature, and for the size of a PNG.
const HEAD: usize = 24;
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";
/// Measured: a flat plate has 0.009 byte for a dot at most, a real scan 1.3 at least.
const FLAT_BYTES_PER_DOT: f64 = 0.05;
/// The plates seen are 2 to 3 KB, the smallest real scan 100 KB: only smaller files are opened.
pub const SUSPECT_BYTES: u64 = 8192;

/// The suffix of a picture, a clip or a paper; `None` for anything else, a sentence above all.
pub fn media_suffix(head: &[u8]) -> Option<&'static str> {
    if head.len() < 16 {
        return None;
    }
    let at = |from: usize, sign: &[u8]| head.get(from..).is_some_and(|rest| rest.starts_with(sign));
    if at(0, b"RIFF") {
        return if at(8, b"WEBP") {
            Some(".webp")
        } else {
            at(8, b"AVI ").then_some(".bin")
        };
    }
    [
        (0, PNG, ".png"),
        (0, b"\xff\xd8\xff", ".jpg"),
        (0, b"GIF8", ".gif"),
        (0, b"%PDF", ".pdf"),
        (4, b"ftyp", ".mp4"),
        (0, b"\x1aE\xdf\xa3", ".webm"),
        (0, b"BM", ".bmp"),
        (0, b"\0\0\0", ".bin"),
    ]
    .into_iter()
    .find_map(|(from, sign, suffix)| at(from, sign).then_some(suffix))
}

/// The suffix of a cover, for one that a grid can draw.
pub fn picture_suffix(bytes: &[u8]) -> Option<&'static str> {
    media_suffix(bytes).filter(|suffix| [".png", ".jpg", ".webp", ".gif", ".bmp"].contains(suffix))
}

/// The first bytes of a file.
pub fn head_of(path: &Path) -> std::io::Result<Vec<u8>> {
    let mut head = Vec::new();
    File::open(path)?.take(HEAD as u64).read_to_end(&mut head)?;
    Ok(head)
}

/// Width and height, from the first bytes of a PNG.
pub fn png_size(head: &[u8]) -> Option<(u32, u32)> {
    let sizes = head.strip_prefix(PNG)?.get(4..)?.strip_prefix(b"IHDR")?;
    let (width, rest) = sizes.split_first_chunk::<4>()?;
    let (height, _) = rest.split_first_chunk::<4>()?;
    let size = (u32::from_be_bytes(*width), u32::from_be_bytes(*height));
    (size.0 > 0 && size.1 > 0).then_some(size)
}

/// ScreenScraper has no "no such picture" for the back of a box: it sends a PNG of flat green. A flat fill
/// is what PNG compresses to nothing, so no decoder is needed.
pub fn is_flat_plate(path: &Path) -> bool {
    let Ok(length) = path.metadata().map(|found| found.len()) else { return false };
    let size = head_of(path).ok().and_then(|head| png_size(&head));
    size.is_some_and(|(width, height)| {
        length as f64 / (f64::from(width) * f64::from(height)) < FLAT_BYTES_PER_DOT
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_content_names_the_file() {
        for (head, suffix) in [
            (&b"\x89PNG\r\n\x1a\n--------"[..], Some(".png")),
            (b"\xff\xd8\xff-------------", Some(".jpg")),
            (b"RIFF----WEBP----", Some(".webp")),
            (b"RIFF----WAVE----", None),
            (b"\0\0\0\x18ftypmp42----", Some(".mp4")),
            (b"\x1aE\xdf\xa3------------", Some(".webm")),
            (b"%PDF-1.4--------", Some(".pdf")),
            (b"\x89PNG", None),
            (b"NOMEDIA", None),
            (b"Erreur : quota de scrape depasse", None),
            (b"../Sonic The Hedgehog (USA).png", None),
        ] {
            assert_eq!(media_suffix(head), suffix, "{}", String::from_utf8_lossy(head));
        }
        assert_eq!(picture_suffix(b"%PDF-1.4--------"), None);
    }

    #[test]
    fn a_flat_plate_is_told_from_a_small_icon() {
        let folder = tempfile::tempdir().unwrap();
        let file = |name: &str, side: u32, length: usize| {
            let mut bytes = [PNG, b"\0\0\0\x0dIHDR", &side.to_be_bytes(), &side.to_be_bytes()].concat();
            bytes.resize(length, 1);
            let path = folder.path().join(name);
            std::fs::write(&path, bytes).unwrap();
            path
        };
        assert!(is_flat_plate(&file("plate", 500, 2000)));
        assert!(!is_flat_plate(&file("icon", 32, 900)));
        assert!(!is_flat_plate(&folder.path().join("missing")));
    }
}
