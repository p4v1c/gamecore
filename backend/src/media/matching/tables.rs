//! What tags, extensions and short names of consoles mean. Data: copied as it was.

/// Short key -> the name LaunchBox gives the console.
const PLATFORMS: [(&str, &str); 30] = [
    ("nds", "Nintendo DS"),
    ("3ds", "Nintendo 3DS"),
    ("gba", "Nintendo Game Boy Advance"),
    ("gbc", "Nintendo Game Boy Color"),
    ("gb", "Nintendo Game Boy"),
    ("nes", "Nintendo Entertainment System"),
    ("snes", "Super Nintendo Entertainment System"),
    ("n64", "Nintendo 64"),
    ("gamecube", "Nintendo GameCube"),
    ("wii", "Nintendo Wii"),
    ("wiiu", "Nintendo Wii U"),
    ("switch", "Nintendo Switch"),
    ("switch2", "Nintendo Switch 2"),
    ("virtualboy", "Nintendo Virtual Boy"),
    ("psx", "Sony Playstation"),
    ("ps2", "Sony Playstation 2"),
    ("ps3", "Sony Playstation 3"),
    ("ps4", "Sony Playstation 4"),
    ("psp", "Sony PSP"),
    ("vita", "Sony Playstation Vita"),
    ("megadrive", "Sega Genesis"),
    ("mastersys", "Sega Master System"),
    ("gamegear", "Sega Game Gear"),
    ("saturn", "Sega Saturn"),
    ("dreamcast", "Sega Dreamcast"),
    ("segacd", "Sega CD"),
    ("xbox", "Microsoft Xbox"),
    ("x360", "Microsoft Xbox 360"),
    ("xone", "Microsoft Xbox One"),
    ("arcade", "Arcade"),
];

/// The name LaunchBox gives a short key. A name that is none is given back.
pub fn platform_name(key: &str) -> &str {
    PLATFORMS.iter().find(|(known, _)| *known == key).map_or(key, |(_, name)| name)
}

/// The longest first, so that "Nintendo Switch 2" is not cut after "Switch".
pub fn platform_names() -> Vec<&'static str> {
    let mut names: Vec<&str> = PLATFORMS.iter().map(|(_, name)| *name).collect();
    names.sort_by_key(|name| std::cmp::Reverse(name.len()));
    names
}

/// The consoles an extension may belong to, the likeliest first.
pub fn consoles_of(extension: &str) -> &'static [&'static str] {
    match extension {
        "nds" | "ds" | "dsi" => &["nds"],
        "3ds" | "cia" | "cci" => &["3ds"],
        "gba" | "agb" => &["gba"],
        "gbc" => &["gbc"],
        "gb" => &["gb"],
        "nes" | "fds" | "unf" => &["nes"],
        "sfc" | "smc" | "snes" => &["snes"],
        "n64" | "z64" | "v64" => &["n64"],
        "gcm" | "gcz" => &["gamecube"],
        "rvz" | "wia" => &["wii", "gamecube"],
        "wbfs" => &["wii"],
        "wud" | "wux" | "rpx" => &["wiiu"],
        "xci" | "nsp" => &["switch"],
        "cue" | "pbp" | "ecm" => &["psx"],
        "chd" => &["psx", "ps2", "saturn", "dreamcast"],
        "iso" => &["ps2", "psp", "gamecube", "wii", "psx"],
        "bin" => &["psx", "megadrive"],
        "cso" => &["psp"],
        "pkg" => &["ps3"],
        "vpk" => &["vita"],
        "md" | "gen" | "smd" => &["megadrive"],
        "sms" => &["mastersys"],
        "gg" => &["gamegear"],
        "gdi" | "cdi" => &["dreamcast"],
        "zip" | "7z" => &["arcade"],
        _ => &[],
    }
}

pub fn region_of(tag: &str) -> Option<&'static str> {
    Some(match tag {
        "europe" | "eur" | "e" | "pal" | "france" | "fr" | "germany" | "spain" | "italy" | "uk"
        | "australia" => "eu",
        "usa" | "us" | "ntsc" | "canada" | "brazil" => "us",
        "japan" | "jpn" | "j" => "jp",
        "world" | "w" => "wor",
        "korea" => "kr",
        "china" => "cn",
        _ => return None,
    })
}

const LANGUAGES: [&str; 17] = [
    "en", "fr", "de", "es", "it", "ja", "jp", "nl", "pt", "sv", "no", "da", "fi", "zh", "ko", "ru", "pl",
];

pub fn is_language(tag: &str) -> bool {
    LANGUAGES.contains(&tag)
}
