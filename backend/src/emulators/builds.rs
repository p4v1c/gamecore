//! Which file an `install` block means today.
//!
//! GitHub's API allows 60 questions an hour per address, shared by the whole home. When it refuses, the
//! pages of the release say the same things.

use std::sync::LazyLock;

use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};
use regex::Regex;
use serde::Deserialize;

use super::{
    archive::safe_path,
    glob::{Glob, is_plain},
    web,
};
use crate::{
    App,
    foundation::{Error, errors::Result, text::base_name},
};

const CORES: &str = "https://buildbot.libretro.com/nightly/windows/x86_64/latest/";
/// One part of an address.
const PART: AsciiSet = NON_ALPHANUMERIC.remove(b'-').remove(b'_').remove(b'.').remove(b'~');

/// Folders GameCore never uses: 12 000 of its 14 800 files. The last eight are icon themes of another menu
/// than its own; RetroArch makes the first three again, empty.
pub const RETROARCH_UNUSED: &[&str] = &[
    "database",
    "shaders",
    "overlays",
    "systematic",
    "dot-art",
    "automatic",
    "flatux",
    "retrosystem",
    "daite",
    "flatui",
    "pixel",
];

/// RetroArch deletes this one itself at its first start: it is no loss, and 200 MB came again for it.
pub const RETROARCH_DELETES: &str = "info/core_info.refresh";

/// One exact file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Build {
    pub url: String,
    pub name: String,
    /// Empty when neither the file nor the release says.
    pub version: String,
    /// Changes when upstream publishes another file.
    pub source_id: String,
    pub sha256: Option<String>,
    /// 0: not known before the download.
    pub size: u64,
}

impl Build {
    pub fn pinned(url: &str, version: &str, sha256: &str, size: u64) -> Self {
        let name = percent_decode_str(base_name(url)).decode_utf8_lossy();
        Self {
            url: url.into(),
            name: file_name(&name),
            version: version.into(),
            source_id: format!("sha256:{}", sha256.to_lowercase()),
            sha256: Some(sha256.to_lowercase()),
            size,
        }
    }

    /// The CRC of what is in the archive, for the cores of RetroArch.
    pub fn crc(&self) -> Option<u32> {
        u32::from_str_radix(self.source_id.strip_prefix("crc32:")?, 16).ok()
    }

    /// DuckStation and Xenia number nothing: their build is told by its hash.
    pub fn shown(&self) -> String {
        shown(&self.version, &self.source_id)
    }
}

pub fn shown(version: &str, source_id: &str) -> String {
    let id = source_id.rsplit(':').next().unwrap_or_default();
    let short: String = id.chars().take(8).collect();
    [version, &short, "?"].into_iter().find(|text| !text.is_empty()).unwrap_or_default().to_owned()
}

/// Where a part of a program comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// The one asset of a release that matches. `tag` may be `latest`.
    Github {
        repo: String,
        asset: String,
        tag: String,
        sha256: Option<String>,
    },
    Pinned(Build),
    /// A core of RetroArch, rebuilt every day.
    Core(String),
}

impl Source {
    pub fn resolve(&self, app: &App) -> Result<Build> {
        match self {
            Self::Github { repo, asset, tag, sha256 } => github(app, repo, asset, tag, sha256.as_deref()),
            Self::Pinned(build) => Ok(build.clone()),
            Self::Core(core) => libretro_core(app, core),
        }
    }
}

/// RetroArch for Windows. To renew it: the address, the version, the hash of the file and its size.
pub fn retroarch() -> Source {
    Source::Pinned(Build::pinned(
        "https://buildbot.libretro.com/stable/1.22.2/windows/x86_64/RetroArch.7z",
        "1.22.2",
        "b2139b1d0f9d4526dc6b5ce23cbb3efdc766096fa6f2c3df016818b486ac6372",
        202_509_078,
    ))
}

#[derive(Debug, Default)]
struct Asset {
    name: String,
    url: String,
    sha256: Option<String>,
    date: String,
    size: u64,
}

fn github(app: &App, repo: &str, wanted: &str, tag: &str, pin: Option<&str>) -> Result<Build> {
    if let Some(pin) = pin
        && is_plain(wanted)
        && tag != "latest"
    {
        // One exact file with our hash: nothing to ask.
        let url = format!("https://github.com/{repo}/releases/download/{}/{}", encoded(tag), encoded(wanted));
        return Ok(Build { version: version(wanted, tag), ..Build::pinned(&url, "", pin, 0) });
    }
    let (tag, assets) = from_api(app, repo, tag).or_else(|_| from_pages(app, repo, tag))?;
    let pattern = Glob::new(wanted);
    let mut matching: Vec<Asset> = assets.into_iter().filter(|asset| pattern.matches(&asset.name)).collect();
    let count = matching.len();
    let (Some(asset), 1) = (matching.pop(), count) else {
        let count = if count == 0 { "no file".to_owned() } else { format!("{count} files") };
        return Err(Error::conflict(format!("release {tag} has {count} matching {wanted}")));
    };
    let sha256 = pin.map(str::to_lowercase).or(asset.sha256);
    Ok(Build {
        version: version(&asset.name, &tag),
        source_id: match &sha256 {
            Some(sha256) => format!("sha256:{sha256}"),
            None => format!("{tag}/{}@{}", asset.name, asset.date),
        },
        name: file_name(&asset.name),
        url: asset.url,
        sha256,
        size: asset.size,
    })
}

fn from_api(app: &App, repo: &str, tag: &str) -> Result<(String, Vec<Asset>)> {
    #[derive(Deserialize)]
    struct Release {
        tag_name: String,
        assets: Vec<Row>,
    }
    #[derive(Deserialize)]
    struct Row {
        name: String,
        browser_download_url: String,
        size: u64,
        digest: Option<String>,
        created_at: String,
    }

    let which = if tag == "latest" { "latest".to_owned() } else { format!("tags/{}", encoded(tag)) };
    let body = web::page(app, &format!("https://api.github.com/repos/{repo}/releases/{which}"))?;
    let release: Release = serde_json::from_slice(&body)?;
    let assets = release.assets.into_iter().map(|row| Asset {
        sha256: row.digest.and_then(|digest| digest.strip_prefix("sha256:").map(str::to_lowercase)),
        name: row.name,
        url: row.browser_download_url,
        date: row.created_at,
        size: row.size,
    });
    Ok((release.tag_name, assets.collect()))
}

/// The same from github.com, which counts nobody's questions.
fn from_pages(app: &App, repo: &str, tag: &str) -> Result<(String, Vec<Asset>)> {
    static LIST: LazyLock<Option<Regex>> = LazyLock::new(|| {
        Regex::new(r#"https://github\.com/[^"/\s]+/[^"/\s]+/releases/expanded_assets/([^"/\s]+)"#).ok()
    });
    static LINK: LazyLock<Option<Regex>> =
        LazyLock::new(|| Regex::new(r#"href="(/[^"]+/releases/download/[^"]+)""#).ok());
    static DIGEST: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new("sha256:([0-9a-f]{64})").ok());
    static DATE: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r#"datetime="([^"]+)""#).ok());

    let (address, tag) = if tag == "latest" {
        // The page of the newest release names its list. A renamed repository answers under its new name.
        let page = web::page(app, &format!("https://github.com/{repo}/releases/latest"))?;
        let page = String::from_utf8_lossy(&page);
        let found = LIST.as_ref().and_then(|rule| rule.captures(&page));
        let found = found.and_then(|found| Some((found.get(0)?.as_str(), found.get(1)?.as_str())));
        let Some((address, tag)) = found else {
            return Err(Error::conflict(format!("{repo} has published no release")));
        };
        (plain(address), percent_decode_str(&plain(tag)).decode_utf8_lossy().into_owned())
    } else {
        (format!("https://github.com/{repo}/releases/expanded_assets/{}", encoded(tag)), tag.to_owned())
    };
    let list = web::page(app, &address)?;
    let list = String::from_utf8_lossy(&list);
    let find = |rule: &LazyLock<Option<Regex>>, text: &str| {
        Some(rule.as_ref()?.captures(text)?.get(1)?.as_str().to_owned())
    };
    let assets = list.split("<li").skip(1).filter_map(|item| {
        let path = plain(&find(&LINK, item)?);
        Some(Asset {
            name: percent_decode_str(base_name(&path)).decode_utf8_lossy().into_owned(),
            url: format!("https://github.com{path}"),
            sha256: find(&DIGEST, item),
            date: find(&DATE, item).unwrap_or_default(),
            size: 0,
        })
    });
    Ok((tag, assets.collect()))
}

/// libretro publishes the CRC of the program in each archive, and no hash.
fn libretro_core(app: &App, core: &str) -> Result<Build> {
    let name = format!("{core}_libretro.dll.zip");
    let index = web::page(app, &format!("{CORES}.index-extended"))?;
    let index = String::from_utf8_lossy(&index);
    let row = index.lines().find_map(|line| {
        let mut words = line.split_whitespace();
        let (date, crc, file) = (words.next()?, words.next()?, words.next()?);
        (file == name && u32::from_str_radix(crc, 16).is_ok()).then_some((date, crc))
    });
    let Some((date, crc)) = row else {
        return Err(Error::conflict(format!("buildbot.libretro.com has no {name}")));
    };
    Ok(Build {
        url: format!("{CORES}{name}"),
        version: date.into(),
        source_id: format!("crc32:{}", crc.to_lowercase()),
        name,
        ..Build::default()
    })
}

/// RPCS3's tag is a commit and its file says 0.0.44: the file is asked first.
fn version(name: &str, tag: &str) -> String {
    static NUMBER: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"\d+(?:\.\d+)+").ok());
    let found = [name, tag].iter().find_map(|text| NUMBER.as_ref()?.find(text));
    found.map(|number| number.as_str().to_owned()).unwrap_or_default()
}

fn encoded(text: &str) -> String {
    utf8_percent_encode(text, &PART).to_string()
}

/// An attribute of a page, without its entities.
fn plain(text: &str) -> String {
    text.replace("&#39;", "'").replace("&quot;", "\"").replace("&amp;", "&")
}

/// The name a download gets in our own folder.
fn file_name(name: &str) -> String {
    safe_path(name).ok().filter(|path| !path.contains('/')).unwrap_or_else(|| "download".into())
}

#[cfg(test)]
mod tests;
