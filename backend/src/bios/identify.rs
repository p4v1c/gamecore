//! What a dropped file is, and for which system. Writes nothing.
//!
//! The order matters. A known hash is a proof, so it comes first. Files without a fixed one (keys of one
//! console, firmwares of one console, dumps the table lacks) are recognised by their content, then by name
//! **and** size. An arcade set is its name: its bytes change with every version of MAME.

use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    io::{self, Read},
    path::Path,
};

use serde::Deserialize;

use super::{check::md5_of, zip_file};
use crate::foundation::text::base_name;

const KIB: u64 = 1024;
/// Key files have a few KB.
const TEXT_MAX: u64 = 1 << 20;
const PS1_SIZE: u64 = 512 * KIB;
const PS2_SIZE: u64 = 4096 * KIB;
const IPL_SIZE: u64 = 2048 * KIB;
const DSI_NAND_MIN: u64 = 200 * KIB * KIB;
const DSI_FIRMWARE_SIZE: u64 = 128 * KIB;
/// DS and DS Lite; iQue DS.
const DS_FIRMWARE_SIZES: [u64; 2] = [256 * KIB, 512 * KIB];
/// GBATEK, header of the firmware: "MAC" at 08h, the kind of console at 1Dh.
const DSI_CONSOLE: u8 = 0x57;

const JUNK_SUFFIXES: [&str; 25] = [
    "txt", "nfo", "diz", "md", "url", "htm", "html", "pdf", "jpg", "jpeg", "png", "gif", "bmp", "webp",
    "sfv", "md5", "sha1", "log", "xml", "json", "ini", "lnk", "db", "torrent", "ds_store",
];

const NO_3DS_FILE: &str = "Nintendo 3DS games need no key or system file here. They must be decrypted dumps.";
const NO_PS4_FILE: &str = "PlayStation 4 games need no system file here: the ones that run are recompiled.";
const PS3_PIECE: &str =
    "A piece of an installed PS3 firmware. The whole update file (PS3UPDAT.PUP) is what installs.";
const NO_DS_MENU: &str =
    "It has no DS menu: for DS local multiplayer, add the firmware of a DS or DS Lite (256 KB).";

/// What GameCore knows before it opens a file.
pub struct Table {
    known: HashMap<String, KnownFile>,
    sizes: HashSet<u64>,
    /// Arcade sets the packs ask for: file name, pack, name in its folder.
    pub sets: HashMap<String, (String, String)>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct KnownFile {
    pub system: String,
    pub size: u64,
    /// In the BIOS folder of that system.
    pub names: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    /// The id of a pack.
    pub system: String,
    /// In the BIOS folder of that system. Empty: the emulator looks at every file, this one keeps its name.
    pub names: Vec<String>,
    pub label: String,
    pub kind: Kind,
    /// For the player, wherever it goes.
    pub note: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    File,
    /// The update file of a PlayStation 3.
    Pup,
    /// One of the pieces of a Switch firmware.
    Nca,
    /// Recognised, and no console here uses it: why.
    Unneeded(&'static str),
}

impl Hit {
    fn new(system: &str, names: &[&str], label: impl Into<String>) -> Self {
        Self {
            system: system.into(),
            names: names.iter().map(|name| (*name).to_owned()).collect(),
            label: label.into(),
            kind: Kind::File,
            note: "",
        }
    }

    fn of_kind(system: &str, label: &str, kind: Kind) -> Self {
        Self { kind, ..Self::new(system, &[], label) }
    }
}

impl Table {
    /// The hashes GameCore comes with.
    pub fn shipped() -> Self {
        #[derive(Deserialize)]
        struct Shipped {
            files: HashMap<String, KnownFile>,
        }
        let shipped: serde_json::Result<Shipped> =
            serde_json::from_str(include_str!("../../data/known_bios.json"));
        let files = shipped.map(|it| it.files).unwrap_or_else(|error| {
            log::error!("bios: known_bios.json: {error}");
            HashMap::new()
        });
        let mut table = Self { known: HashMap::new(), sizes: HashSet::new(), sets: HashMap::new() };
        files.into_iter().for_each(|(md5, file)| table.add(md5, file));
        table
    }

    pub fn add(&mut self, md5: String, file: KnownFile) {
        self.sizes.insert(file.size);
        self.known.insert(md5, file);
    }

    /// Whether this is a verified dump of this system.
    pub fn is_known(&self, md5: &str, system: &str) -> bool {
        self.known.get(md5).is_some_and(|file| file.system == system)
    }

    /// `name`: its path in the folder or the archive, with `/`.
    pub fn identify(&self, name: &str, path: &Path) -> io::Result<Option<Hit>> {
        let size = fs::metadata(path)?.len();
        // Hashed only when a known file has that size: a PS3 update has 200 MB.
        if self.sizes.contains(&size)
            && let Some(file) = self.known.get(&md5_of(path)?)
        {
            let names: Vec<&str> = file.names.iter().map(String::as_str).collect();
            let label = names.first().map_or("", |name| base_name(name));
            return Ok(Some(Hit::new(&file.system, &names, label)));
        }
        let mut head = Vec::new();
        File::open(path)?.take(4096).read_to_end(&mut head)?;
        if head.starts_with(b"SCEUF") {
            return Ok(Some(Hit::of_kind("rpcs3", "PlayStation 3 firmware", Kind::Pup)));
        }
        if head.starts_with(b"\x4f\x15\x3d\x1d") {
            return Ok(Some(Hit::of_kind("shadps4", "PlayStation 4 module", Kind::Unneeded(NO_PS4_FILE))));
        }
        if head.starts_with(b"SCE\0") {
            return Ok(Some(Hit::of_kind("rpcs3", "PlayStation 3 module", Kind::Unneeded(PS3_PIECE))));
        }
        if nca_id(name).is_some() {
            return Ok(Some(Hit::of_kind("switch", "Switch firmware", Kind::Nca)));
        }
        let own_name = base_name(name).to_lowercase();
        // It looks for the end of the archive: half a copy has none.
        if let Some((pack, target)) = self.sets.get(&own_name)
            && zip_file::members_size(path)?.is_some()
        {
            let label = format!("Arcade BIOS set {}", base_name(target));
            return Ok(Some(Hit::new(pack, &[target], label)));
        }
        let content = if size <= PS2_SIZE { fs::read(path)? } else { Vec::new() };
        if size <= TEXT_MAX
            && !head.contains(&0)
            && let Ok(text) = std::str::from_utf8(&content)
            && let Some(hit) = by_text(&own_name, text.trim_start_matches('\u{feff}'))
        {
            return Ok(Some(hit));
        }
        Ok(by_content_or_name(name, &own_name, size, &head, &content))
    }
}

/// A readme, a picture, what a system leaves behind: not worth a line on the TV.
pub fn is_junk(name: &str) -> bool {
    let own = base_name(name).to_lowercase();
    let suffix = own.rsplit_once('.').map_or("", |(_, suffix)| suffix);
    own.starts_with("._")
        || own == "thumbs.db"
        || name.split('/').any(|part| part == "__MACOSX")
        || JUNK_SUFFIXES.contains(&suffix)
}

/// The content id a piece of a Switch firmware is named by. Dumps come as `<id>.nca`, as `<id>.cnmt.nca`, or
/// as a folder of that name that holds `00`.
pub fn nca_id(name: &str) -> Option<String> {
    let name = name.to_lowercase();
    let name = name.strip_suffix("/00").unwrap_or(&name);
    let id = base_name(name.strip_suffix(".nca")?);
    let id = id.strip_suffix(".cnmt").unwrap_or(id);
    is_hex(id, 32).then(|| id.to_owned())
}

fn is_hex(text: &str, length: usize) -> bool {
    text.len() == length && text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn by_text(name: &str, text: &str) -> Option<Hit> {
    // Line by line, never by a pattern over them all: a file of empty lines then took hours.
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|line| !line.is_empty()).collect();
    let pairs = || {
        let pair = |line: &&str| {
            line.split_once('=').map(|(key, value)| (key.trim().to_lowercase(), value.trim().to_owned()))
        };
        lines.iter().map(pair)
    };
    let is_console_key = |(key, value): (String, String)| {
        let is_named = key == "header_key"
            || key == "aes_kek_generation_source"
            || key.strip_prefix("master_key_").is_some_and(|number| is_hex(number, 2));
        is_named && (32..=64).contains(&value.len()) && is_hex(&value, value.len())
    };
    if pairs().flatten().any(is_console_key) {
        return Some(Hit::new("switch", &["prod.keys"], "Switch console keys"));
    }
    let is_title_key =
        |pair: Option<(String, String)>| pair.is_some_and(|(id, key)| is_hex(&id, 32) && is_hex(&key, 32));
    if !lines.is_empty() && pairs().all(is_title_key) {
        return Some(Hit::new("switch", &["title.keys"], "Switch title keys"));
    }
    let is_3ds_key = |(key, _): (String, String)| {
        key == "generatorconstant"
            || key.strip_prefix("slot0x").is_some_and(|slot| {
                slot.len() == 6
                    && slot.get(..2).is_some_and(|number| is_hex(number, 2))
                    && matches!(slot.get(2..), Some("keyx" | "keyy" | "keyn"))
            })
    };
    if pairs().flatten().any(is_3ds_key) {
        return Some(Hit::of_kind("azahar", "3DS keys", Kind::Unneeded(NO_3DS_FILE)));
    }
    // Any hash and the key of a PS3 disc look like one: the name has to say it.
    let is_wiiu_key = |line: &&str| is_hex(line.split('#').next().unwrap_or_default().trim(), 32);
    let mut keys = lines.iter().filter(|line| !line.starts_with('#')).peekable();
    if name.contains("keys") && keys.peek().is_some() && keys.all(is_wiiu_key) {
        return Some(Hit::new("cemu", &["keys.txt"], "Wii U title keys"));
    }
    None
}

fn by_content_or_name(name: &str, own: &str, size: u64, head: &[u8], content: &[u8]) -> Option<Hit> {
    let stem = own.rsplit_once('.').map_or(own, |(stem, _)| stem);
    let has = |needle: &[u8]| content.windows(needle.len()).any(|bytes| bytes == needle);
    if size == PS1_SIZE && has(b"Sony Computer Entertainment Inc") {
        return Some(Hit::new("duckstation", &[], "PlayStation BIOS"));
    }
    if size == PS2_SIZE && has(b"ROMVER") && has(b"RESET") {
        return Some(Hit::new("pcsx2", &[], "PlayStation 2 BIOS"));
    }
    if let Some(hit) = gamecube_ipl(name, stem, size, head).or_else(|| ds_file(stem, size, head)) {
        return Some(hit);
    }
    match own {
        "dsp_rom.bin" | "dsp_coef.bin" => {
            return Some(Hit::new("gamecube", &[&format!("GC/{own}")], "GameCube DSP ROM"));
        }
        "boot9.bin" | "boot9_prot.bin" | "boot11.bin" => {
            return Some(Hit::of_kind("azahar", "3DS boot ROM", Kind::Unneeded(NO_3DS_FILE)));
        }
        _ => {}
    }
    if stem.contains("gba") && size == 16 * KIB {
        return Some(Hit::new("gba", &["gba_bios.bin"], "Game Boy Advance BIOS"));
    }
    if size == 256 && (stem.contains("sgb") || stem.contains("dmg") || stem.starts_with("gb")) {
        let target = if stem.contains("sgb") { "sgb_bios.bin" } else { "gb_bios.bin" };
        return Some(Hit::new("gb", &[target], "Game Boy boot ROM"));
    }
    if size == 2304 && (stem.contains("cgb") || stem.contains("gbc")) {
        return Some(Hit::new("gbc", &["gbc_bios.bin"], "Game Boy Color boot ROM"));
    }
    None
}

fn gamecube_ipl(name: &str, stem: &str, size: u64, head: &[u8]) -> Option<Hit> {
    let has = |needle: &[u8]| head.windows(needle.len()).any(|bytes| bytes == needle);
    if size != IPL_SIZE || !(stem == "ipl" || has(b"ArtX Inc")) {
        return None;
    }
    let region = |folder: &str| match folder.to_lowercase().as_str() {
        "eur" | "pal" => Some("EUR"),
        "usa" | "us" | "ntsc-u" => Some("USA"),
        "jap" | "jpn" | "jp" | "ntsc-j" => Some("JAP"),
        _ => None,
    };
    let folders = name.rsplit_once('/').map_or("", |(folders, _)| folders);
    let regions = if has(b"PAL ") && !has(b"MPAL") {
        vec!["EUR"]
    } else {
        // An American and a Japanese one do not say which they are.
        folders.split('/').find_map(region).map_or(vec!["USA", "JAP"], |region| vec![region])
    };
    let names: Vec<String> = regions.iter().map(|region| format!("GC/{region}/IPL.bin")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    Some(Hit::new("gamecube", &names, format!("GameCube IPL ({})", regions.join(", "))))
}

fn ds_file(stem: &str, size: u64, head: &[u8]) -> Option<Hit> {
    let is_firmware_size = size == DSI_FIRMWARE_SIZE || DS_FIRMWARE_SIZES.contains(&size);
    if head.get(8..11) == Some(b"MAC") && is_firmware_size {
        return Some(ds_firmware(head.get(0x1D) == Some(&DSI_CONSOLE), size));
    }
    let is_dsi = stem.contains("dsi");
    if stem.contains("firm") && is_firmware_size {
        return Some(ds_firmware(is_dsi, size));
    }
    if stem.contains("nand") && size >= DSI_NAND_MIN {
        return Some(Hit::new("melonds", &["dsi_nand.bin"], "Nintendo DSi NAND"));
    }
    let arm = ["7", "9"].into_iter().find(|arm| stem.contains(arm))?;
    if !stem.contains("bios") && !stem.contains("nds") {
        return None;
    }
    if is_dsi && size == 64 * KIB {
        let label = format!("Nintendo DSi ARM{arm} BIOS");
        return Some(Hit::new("melonds", &[&format!("dsi_bios{arm}.bin")], label));
    }
    if !is_dsi && size == if arm == "7" { 16 * KIB } else { 4 * KIB } {
        let label = format!("Nintendo DS ARM{arm} BIOS");
        return Some(Hit::new("melonds", &[&format!("bios{arm}.bin")], label));
    }
    None
}

fn ds_firmware(is_dsi: bool, size: u64) -> Hit {
    if is_dsi || size == DSI_FIRMWARE_SIZE {
        let hit = Hit::new("melonds", &["dsi_firmware.bin"], "Nintendo DSi or 3DS firmware");
        return Hit { note: NO_DS_MENU, ..hit };
    }
    Hit::new("melonds", &["firmware.bin"], "Nintendo DS firmware")
}

#[cfg(test)]
mod tests;
