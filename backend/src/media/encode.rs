//! A PNG cover becomes a lossless WebP: the same dots, a third fewer bytes, read faster by the page.
//! Spec 03 §2.2.
//!
//! JPEG is left alone: lossless WebP keeps its noise and makes it twice as large.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use anyhow::{Context, bail, ensure};
use image::{
    ColorType::{L8, La8, Rgb8, Rgba8},
    DynamicImage, ImageDecoder, ImageFormat, codecs::png::PngDecoder};
use platform::files;

use super::content;

/// Above this it is no cover: the icon of one game, 12000 x 12000 in 546 KB, took 4.4 GB of memory.
const MAX_DOTS: u64 = 16_000_000;
/// Method 6 takes sixteen times as long for 2 % less.
const METHOD: i32 = 4;

/// Gives the file to serve: the new one, or `path` when anything at all is not as it should be. The PNG goes
/// only once the other is whole on the disk, and reads as the same picture.
pub fn to_webp(path: &Path) -> PathBuf {
    if path.extension().is_none_or(|suffix| !suffix.eq_ignore_ascii_case("png")) {
        return path.to_owned();
    }
    let target = path.with_extension("webp");
    let replaced = encode(path).and_then(|webp| match webp {
        None => Ok(false),
        Some(webp) => {
            files::write_atomically(&target, &webp)?;
            fs::remove_file(path)?;
            Ok(true)
        }
    });
    match replaced {
        Ok(true) => target,
        Ok(false) => path.to_owned(),
        Err(error) => {
            log::debug!("{} stays a PNG: {error:#}", path.display());
            // Still there when only its removal failed; both are the same picture.
            path.to_owned()
        }
    }
}

/// `None`: the PNG is the smaller one.
fn encode(path: &Path) -> anyhow::Result<Option<Vec<u8>>> {
    let (width, height) = content::png_size(&content::head_of(path)?).context("not a PNG")?;
    ensure!(u64::from(width) * u64::from(height) <= MAX_DOTS, "{width} x {height} dots");
    let png = files::read_shared(path)?;
    let mut decoder = PngDecoder::new(io::Cursor::new(&png))?;
    ensure!(!decoder.is_apng()?, "it moves");
    let profile = decoder.icc_profile()?;
    let picture = DynamicImage::from_decoder(decoder)?;
    ensure!(matches!(picture.color(), L8 | La8 | Rgb8 | Rgba8), "sixteen bits a colour would lose half of them");
    let dots = picture.to_rgba8();
    drop(picture);

    let Ok(mut config) = webp::WebPConfig::new() else { bail!("libwebp has no settings") };
    config.lossless = 1;
    config.quality = 100.0;
    config.method = METHOD;
    // The colours under transparent dots too: the comparison below is then an equality.
    config.exact = 1;
    let encoded = webp::Encoder::from_rgba(&dots, width, height).encode_advanced(&config);
    let Ok(encoded) = encoded else { bail!("libwebp refused it") };
    let has_alpha = dots.pixels().any(|dot| dot.0[3] != 255);
    let webp = match profile {
        Some(profile) => with_profile(&encoded, &profile, (width, height), has_alpha)?,
        None => encoded.to_vec(),
    };
    if webp.len() >= png.len() {
        return Ok(None);
    }
    let again = image::load_from_memory_with_format(&webp, ImageFormat::WebP)?.to_rgba8();
    ensure!(again == dots, "it did not come back the same");
    Ok(Some(webp))
}

/// The same picture in the longer form of the container, which has room for a colour profile. Without it the
/// colours of one cover in seven would move.
fn with_profile(webp: &[u8], profile: &[u8], size: (u32, u32), has_alpha: bool) -> anyhow::Result<Vec<u8>> {
    const PROFILE: u8 = 0x20;
    const ALPHA: u8 = 0x10;
    let picture = webp.get(12..).filter(|rest| rest.starts_with(b"VP8L")).context("not the short form")?;
    let mut body = b"WEBP".to_vec();
    let flags = PROFILE | if has_alpha { ALPHA } else { 0 };
    let mut sizes = vec![flags, 0, 0, 0];
    for side in [size.0, size.1] {
        sizes.extend(side.saturating_sub(1).to_le_bytes().into_iter().take(3));
    }
    add_chunk(&mut body, b"VP8X", &sizes)?;
    add_chunk(&mut body, b"ICCP", profile)?;
    body.extend(picture);
    let mut file = b"RIFF".to_vec();
    file.extend(u32::try_from(body.len())?.to_le_bytes());
    file.extend(body);
    Ok(file)
}

fn add_chunk(body: &mut Vec<u8>, name: &[u8; 4], content: &[u8]) -> anyhow::Result<()> {
    body.extend(name);
    body.extend(u32::try_from(content.len())?.to_le_bytes());
    body.extend(content);
    if content.len() % 2 == 1 {
        body.push(0);
    }
    Ok(())
}

/// Every PNG under the covers, for the libraries made before. Stops between two files when `goes_on` says
/// no: a game has the processor. Gives how many were made, and the bytes saved.
pub fn migrate(covers: &Path, mut goes_on: impl FnMut() -> bool) -> (usize, u64) {
    let folders = |folder: &Path| -> Vec<PathBuf> {
        let mut paths: Vec<PathBuf> =
            fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path()).collect();
        paths.sort();
        paths
    };
    let (mut made, mut saved) = (0, 0);
    let length = |path: &Path| path.metadata().map_or(0, |found| found.len());
    for entry in folders(covers) {
        let pictures = if entry.is_dir() { folders(&entry) } else { vec![entry] };
        for picture in pictures.iter().filter(|path| path.extension().is_some_and(|suffix| suffix == "png")) {
            if !goes_on() {
                return (made, saved);
            }
            let before = length(picture);
            let cover = to_webp(picture);
            if cover != *picture {
                made += 1;
                saved += before.saturating_sub(length(&cover));
            }
        }
    }
    (made, saved)
}

#[cfg(test)]
mod tests;
