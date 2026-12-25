//! The files of a real DS or DSi that GameCore has put in melonDS's folder: melonDS uses the ones it names.

use std::path::Path;

use crate::packs::ini;

/// The file, and the option that names it.
const FILES: [(&str, &str, &str); 7] = [
    ("bios9.bin", "DS", "BIOS9Path"),
    ("bios7.bin", "DS", "BIOS7Path"),
    ("firmware.bin", "DS", "FirmwarePath"),
    ("dsi_bios9.bin", "DSi", "BIOS9Path"),
    ("dsi_bios7.bin", "DSi", "BIOS7Path"),
    ("dsi_firmware.bin", "DSi", "FirmwarePath"),
    ("dsi_nand.bin", "DSi", "NANDPath"),
];

/// A string of TOML, as melonDS writes one. `None`: something else.
pub fn text_of(value: &str) -> Option<String> {
    let plain = value.strip_prefix('\'').and_then(|text| text.strip_suffix('\''));
    plain.map(str::to_owned).or_else(|| serde_json::from_str(value).ok())
}

/// Names the files that are in `folder`. An option that leads to a file is the owner's choice and stays.
/// `config`: melonDS's own folder, from which a short path starts.
pub fn name_them(text: &str, config: &Path, folder: &Path) -> String {
    let is_named = |text: &str, header: &str, key: &str| {
        let value = ini::value(text, header, key).unwrap_or("\"\"");
        // One that cannot be read is not ours to replace.
        text_of(value).is_none_or(|path| !path.is_empty() && config.join(path).is_file())
    };
    let mut new = text.to_owned();
    let mut has_changed_ds = false;
    for (name, header, key) in FILES {
        let file = folder.join(name);
        if !file.is_file() || is_named(&new, header, key) {
            continue;
        }
        let value = serde_json::Value::from(file.to_string_lossy()).to_string();
        new = ini::set_keys(&new, header, &[(key, &value)])
            .unwrap_or_else(|| ini::set_body(&new, header, &format!("{key} = {value}\n")));
        has_changed_ds |= header == "DS";
    }
    // With the third file, and once: before, melonDS would start nothing; after, to switch it off is the
    // owner's choice.
    let is_whole = FILES.iter().filter(|(_, header, _)| *header == "DS").all(|(_, header, key)| {
        let named = ini::value(&new, header, key).and_then(text_of);
        named.is_some_and(|path| !path.is_empty() && config.join(path).is_file())
    });
    if has_changed_ds && is_whole {
        let on = ini::set_keys(&new, "Emu", &[("ExternalBIOSEnable", "true")]);
        return on.unwrap_or_else(|| ini::set_body(&new, "Emu", "ExternalBIOSEnable = true\n"));
    }
    new
}
