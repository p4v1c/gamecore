//! The signed channel, which corrects packs without a release. Off as shipped: no address, no key.
//! Spec 07 §1.14.

use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
    sync::PoisonError,
    time::Duration,
};

use axum::http::StatusCode;
use ed25519_dalek::{Signature, VerifyingKey};
use platform::files;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::loader::drop_privileged;
use crate::{
    App,
    foundation::{
        Error, PackId,
        download::{DownloadError, Fetch},
        errors::Result,
        events::Event,
        paths::Paths,
        url::Url,
    },
};

const KEY_FILE: &str = "catalog-signing.pub";
const APPLIED_FILE: &str = "applied.json";
const FETCH: Duration = Duration::from_secs(30);
/// The whole catalogue is a hundred kilobytes.
const MAX_BYTES: u64 = 2 * 1024 * 1024;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Status {
    url: String,
    configured: bool,
    /// The name of the key's file, or nothing.
    trust_anchor: String,
    shipped_version: u64,
    applied_version: u64,
}

/// What a bundle changed.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Summary {
    version: u64,
    packs: Vec<PackId>,
    /// Fields a pack of the channel may not have.
    dropped_blocks: BTreeMap<PackId, Vec<String>>,
    /// Names that are no pack's.
    rejected: Vec<String>,
}

#[derive(Serialize, Deserialize)]
struct Applied {
    version: u64,
    #[serde(default)]
    packs: Vec<PackId>,
}

fn key_file(paths: &Paths) -> PathBuf {
    paths.shipped_packs().join("_ota").join(KEY_FILE)
}

/// Only a file that is not there means none. Else an older bundle, signed too, would pass for a newer one.
fn applied_version(paths: &Paths) -> io::Result<u64> {
    match files::read_shared(&paths.remote_packs().join(APPLIED_FILE)) {
        Ok(bytes) => Ok(serde_json::from_slice::<Applied>(&bytes)?.version),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(0),
        Err(error) => Err(error),
    }
}

/// Blocks.
pub(super) fn status(app: &App) -> Status {
    let shipped = fs::read_to_string(app.paths.shipped_packs().join("CATALOG_VERSION")).unwrap_or_default();
    let has_key = key_file(&app.paths).is_file();
    Status {
        url: app.config.catalog_url.clone(),
        configured: !app.config.catalog_url.is_empty(),
        trust_anchor: if has_key { KEY_FILE.to_owned() } else { String::new() },
        shipped_version: shipped.trim().parse().unwrap_or(0),
        applied_version: applied_version(&app.paths).unwrap_or_else(|error| {
            log::warn!("{APPLIED_FILE}: {error}");
            0
        }),
    }
}

/// Asks the channel and applies what it answers, if it is signed and newer. Blocks for `FETCH` at most.
///
/// # Errors
/// 501 off, 503 not reached, 413 too big, 403 not signed by the key of the release, 409 nothing usable.
pub(super) fn refresh(app: &App) -> Result<Summary> {
    let off = |detail: String| Error::refused(StatusCode::NOT_IMPLEMENTED, detail);
    if app.config.catalog_url.is_empty() {
        return Err(off("no catalogue endpoint configured (GAMECORE_CATALOG_URL is unset)".to_owned()));
    }
    let key = key_file(&app.paths);
    if !key.is_file() {
        return Err(off(format!(
            "no signing key at {} — an unsigned catalogue decides what this box installs and launches, so \
             the channel stays off",
            key.display()
        )));
    }
    let url = Url::new(&app.config.catalog_url);
    let host = url.host();
    let own = [host.as_str()];
    // With https, never led to another host. An address without it is the owner's choice and may be led
    // anywhere: the signature is what is trusted, never the server.
    let hosts = url.is_https().then_some(own.as_slice());
    let bytes = app.http.bytes(&Fetch { url: &url, headers: &[], limit: FETCH, max_bytes: MAX_BYTES, hosts });
    let bytes = bytes.map_err(|error| match error {
        DownloadError::TooBig => {
            Error::refused(StatusCode::PAYLOAD_TOO_LARGE, format!("the bundle is over the {MAX_BYTES} cap"))
        }
        error => Error::unavailable(format!("catalogue endpoint unreachable: {error}")),
    })?;
    let summary = apply(app, &bytes)?;
    app.events.send(&Event::CatalogUpdated(serde_json::to_value(&summary)?));
    Ok(summary)
}

fn apply(app: &App, bundle: &[u8]) -> Result<Summary> {
    let payload = verified(bundle, &key_file(&app.paths)).map_err(|reason| {
        log::error!("the catalogue was refused: {reason}");
        Error::refused(StatusCode::FORBIDDEN, format!("the catalogue was refused: {reason}"))
    })?;
    // Two at once: the older one must not be written over the newer.
    let _one = app.packs.grid.lock().unwrap_or_else(PoisonError::into_inner);
    let version = payload.get("version").and_then(Value::as_u64).filter(|version| *version > 0);
    let version = version.ok_or_else(|| Error::conflict("the catalogue declares no usable version"))?;
    let have = applied_version(&app.paths).map_err(|error| {
        Error::conflict(format!("the version this box applied last cannot be read ({APPLIED_FILE}: {error})"))
    })?;
    if version <= have {
        // Signed too: the signature says nothing of its age.
        return Err(Error::conflict(format!(
            "catalogue version {version} is not newer than the {have} this box already applied"
        )));
    }
    let packs = payload.get("packs").and_then(Value::as_object).filter(|packs| !packs.is_empty());
    let packs = packs.ok_or_else(|| Error::conflict("the catalogue carries no packs"))?;

    let mut summary =
        Summary { version, packs: Vec::new(), dropped_blocks: BTreeMap::new(), rejected: Vec::new() };
    let mut usable = BTreeMap::new();
    for (name, pack) in packs {
        // The name is a folder's.
        let (Some(id), true) = (PackId::parse(name), pack.is_object()) else {
            summary.rejected.push(name.clone());
            continue;
        };
        let mut pack = pack.clone();
        let dropped = drop_privileged(&mut pack);
        if !dropped.is_empty() {
            summary.dropped_blocks.insert(id.clone(), dropped);
        }
        if let Some(fields) = pack.as_object_mut() {
            fields.insert("id".to_owned(), id.as_str().into());
        }
        usable.insert(id, pack);
    }
    summary.rejected.sort();
    if usable.is_empty() {
        return Err(Error::conflict("the catalogue carried no pack this box would accept"));
    }
    for (id, pack) in usable {
        let folder = app.paths.remote_packs().join(id.as_str());
        write(&folder.join("pack.json"), &pack)?;
        summary.packs.push(id);
    }
    // Last: after a power cut the same bundle is applied again.
    let applied = Applied { version, packs: summary.packs.clone() };
    write(&app.paths.remote_packs().join(APPLIED_FILE), &applied)?;
    log::info!("catalogue version {version} applied: {} packs", summary.packs.len());
    Ok(summary)
}

fn write(path: &Path, json: &impl Serialize) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    let mut text = serde_json::to_vec_pretty(json)?;
    text.push(b'\n');
    files::write_atomically(path, &text)
}

/// The payload of a bundle the holder of the key made. It is read only once the signature is good.
fn verified(bundle: &[u8], key_file: &Path) -> std::result::Result<Map<String, Value>, String> {
    #[derive(Deserialize)]
    struct Envelope {
        payload: String,
        sig: String,
    }

    let key = fs::read_to_string(key_file).map_err(|error| format!("unreadable public key: {error}"))?;
    let key = from_base64(key.trim()).and_then(|bytes| <[u8; 32]>::try_from(bytes).ok());
    let key = key.and_then(|bytes| VerifyingKey::from_bytes(&bytes).ok());
    let key = key.ok_or("the public key is not the base64 of an Ed25519 key")?;
    let envelope: Envelope =
        serde_json::from_slice(bundle).map_err(|error| format!("the bundle is not a signed one: {error}"))?;
    let payload = from_base64(&envelope.payload).ok_or("the payload is not base64")?;
    let signature = from_base64(&envelope.sig).and_then(|bytes| Signature::from_slice(&bytes).ok());
    let signature = signature.ok_or("the signature is not one")?;
    key.verify_strict(&payload, &signature).map_err(|_| {
        "the signature does not match the payload: this bundle was not made by the holder of the \
         catalogue's key, or it was changed on its way"
    })?;
    serde_json::from_slice(&payload).map_err(|error| format!("the signed payload is not an object: {error}"))
}

/// `None`: another letter, a wrong length or a wrong padding.
fn from_base64(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(4) {
        return None;
    }
    let letters = text.strip_suffix("==").or_else(|| text.strip_suffix('=')).unwrap_or(text);
    let mut bytes = Vec::with_capacity(letters.len() * 3 / 4);
    let (mut held, mut bits) = (0u32, 0u32);
    for letter in letters.bytes() {
        let value = match letter {
            b'A'..=b'Z' => letter - b'A',
            b'a'..=b'z' => letter - b'a' + 26,
            b'0'..=b'9' => letter - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        held = (held << 6) | u32::from(value);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            bytes.push(u8::try_from(held >> bits).ok()?);
            held &= (1 << bits) - 1;
        }
    }
    // What is left over is zero, else two texts would give the same bytes.
    (held == 0).then_some(bytes)
}

#[cfg(test)]
mod tests;
