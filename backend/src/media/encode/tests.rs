use std::io::Cursor;

use image::{
    ExtendedColorType, ImageBuffer, ImageEncoder, Rgba, RgbaImage,
    codecs::{png::PngEncoder, webp::WebPDecoder},
};

use super::*;

/// Not flat, so that the WebP is the smaller one, and with a half transparent corner.
fn picture() -> RgbaImage {
    ImageBuffer::from_fn(120, 90, |x, y| {
        let alpha = if x < 20 && y < 20 { (x * 9) as u8 } else { 255 };
        Rgba([(x * 2) as u8, (y * 2) as u8, ((x * y) % 251) as u8, alpha])
    })
}

fn png(dots: &RgbaImage, profile: Option<&[u8]>) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut encoder = PngEncoder::new(&mut bytes);
    if let Some(profile) = profile {
        encoder.set_icc_profile(profile.to_vec()).unwrap();
    }
    encoder.write_image(dots, dots.width(), dots.height(), ExtendedColorType::Rgba8).unwrap();
    bytes
}

fn file(folder: &tempfile::TempDir, name: &str, bytes: &[u8]) -> PathBuf {
    let path = folder.path().join(name);
    fs::write(&path, bytes).unwrap();
    path
}

// spec 03 R12
#[test]
fn a_png_becomes_a_webp_of_the_same_dots_with_its_profile() {
    let folder = tempfile::tempdir().unwrap();
    // An odd length: the container fills it up.
    let profile = b"an invented profile".as_slice();
    for (name, profile) in [("plain.png", None), ("with.png", Some(profile))] {
        let source = png(&picture(), profile);
        let path = file(&folder, name, &source);
        let cover = to_webp(&path);
        assert_eq!(cover, path.with_extension("webp"));
        assert!(!path.exists());
        let webp = fs::read(&cover).unwrap();
        assert!(webp.len() < source.len());
        let mut decoder = WebPDecoder::new(Cursor::new(&webp)).unwrap();
        assert_eq!(decoder.icc_profile().unwrap().as_deref(), profile);
        assert_eq!(DynamicImage::from_decoder(decoder).unwrap().to_rgba8(), picture());
        assert!(webp::Decoder::new(&webp).decode().is_some(), "libwebp reads our container too");
    }
}

// spec 03 R12
#[test]
fn what_gains_nothing_or_cannot_be_read_stays() {
    let folder = tempfile::tempdir().unwrap();
    let one_dot = png(&ImageBuffer::from_pixel(1, 1, Rgba([1, 2, 3, 255])), None);
    let deep: ImageBuffer<image::Rgb<u16>, Vec<u16>> =
        ImageBuffer::from_fn(64, 64, |x, y| image::Rgb([(x * 999) as u16, (y * 999) as u16, 7]));
    let mut sixteen_bits = Vec::new();
    DynamicImage::ImageRgb16(deep).write_to(&mut Cursor::new(&mut sixteen_bits), ImageFormat::Png).unwrap();
    let mut broken = png(&picture(), None);
    broken.truncate(600);
    for (name, bytes) in [
        ("photo.jpg", b"\xff\xd8\xff any".as_slice()),
        ("broken.png", &broken),
        ("text.png", b"no picture"),
        ("deep.png", &sixteen_bits),
    ] {
        let path = file(&folder, name, bytes);
        assert_eq!(to_webp(&path), path, "{name}");
        assert_eq!(fs::read(&path).unwrap(), bytes, "{name}");
        assert!(!path.with_extension("webp").exists(), "{name}");
    }
    let path = file(&folder, "dot.png", &one_dot);
    let cover = to_webp(&path);
    assert!(fs::metadata(&cover).unwrap().len() <= one_dot.len() as u64);
}

// spec 03 R13
#[test]
fn a_huge_picture_is_not_decoded() {
    let folder = tempfile::tempdir().unwrap();
    let mut bytes = png(&picture(), None);
    bytes[16..24].copy_from_slice(&[0, 0, 0x2e, 0xe0, 0, 0, 0x2e, 0xe0]);
    let path = file(&folder, "huge.png", &bytes);
    assert!(encode(&path).unwrap_err().to_string().contains("12000 x 12000"));
    assert_eq!(to_webp(&path), path);
}

// spec 03 R7
#[test]
fn a_disk_that_refuses_the_webp_keeps_the_png() {
    let folder = tempfile::tempdir().unwrap();
    let path = file(&folder, "a.png", &png(&picture(), None));
    // A folder of that name: the rename fails as on a full disk.
    fs::create_dir(folder.path().join("a.webp")).unwrap();
    assert_eq!(to_webp(&path), path);
    assert!(path.exists());
    assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 2, "nothing half written stays");
}

// spec 03 R12
#[test]
fn a_migration_stops_when_asked_and_costs_nothing_the_second_time() {
    let folder = tempfile::tempdir().unwrap();
    for system in ["nes", "psp"] {
        fs::create_dir(folder.path().join(system)).unwrap();
        for name in ["a", "b"] {
            fs::write(folder.path().join(system).join(format!("{name}.png")), png(&picture(), None)).unwrap();
        }
    }
    let mut left = 1;
    let once = || {
        left -= 1;
        left >= 0
    };
    assert_eq!(migrate(folder.path(), once).0, 1);
    let (made, saved) = migrate(folder.path(), || true);
    assert_eq!(made, 3);
    assert!(saved > 0);
    assert_eq!(migrate(folder.path(), || true), (0, 0));
}
