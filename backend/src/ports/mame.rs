//! MAME's command files (`.cmd`): MAME's own command line, in the ROM folder.
//!
//! `-autoboot_script` there runs a Lua script, whatever its file is called, and Lua starts programs. The text
//! of `-autoboot_command` can leave its quotes and do the same. So only a game and its media pass.

use crate::foundation::text;

pub const SUFFIX: &str = ".cmd";
/// The size of MAME's own buffer for the line.
const LONGEST: usize = 4096;
/// Where the ROMs are, and the settings of the machine.
const PLAIN: [&str; 4] = ["rp", "rompath", "bios", "ramsize"];
/// The game's media, with the number of the drive.
const MEDIA: [&str; 18] = [
    "cart",
    "cartridge",
    "card",
    "memc",
    "memcard",
    "cass",
    "cassette",
    "cdrm",
    "cdrom",
    "disc",
    "flop",
    "floppydisk",
    "hard",
    "harddisk",
    "quik",
    "quickload",
    "rom",
    "romimage",
];

/// Whether the line names a game and starts nothing else.
pub fn names_a_game(line: &[u8]) -> bool {
    // Byte for byte. MAME splits on spaces and quotes; every quote counts as one here, so that no option hides.
    let text: String = line.iter().map(|byte| char::from(*byte)).collect();
    let mut words = text.split(is_blank).filter(|word| !word.is_empty());
    line.len() <= LONGEST && words.all(is_harmless)
}

/// Those of Python's `str.split`, which the Python edition uses, and the quote.
fn is_blank(letter: char) -> bool {
    letter.is_whitespace() || matches!(letter, '"' | '\x1c'..='\x1f')
}

fn is_harmless(word: &str) -> bool {
    match word.strip_prefix('-') {
        // `-rp` takes several folders.
        None => !word.split(';').any(text::is_network_path),
        Some("") => true,
        Some(option) => {
            let option = option.to_ascii_lowercase();
            let medium = option.trim_end_matches(|digit: char| digit.is_ascii_digit());
            PLAIN.contains(&option.as_str()) || MEDIA.contains(&medium)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec 02 R59
    #[test]
    fn a_command_file_names_a_game_and_starts_nothing_else() {
        let fine = [
            "kof98",
            r#"mame genesis -cart "D:\Games\Sonic - The Game.zip" -rp "/userdata/roms""#,
            "cdi -cdrom game.chd -bios cdi910\n",
            "x68000 -FLOP1 a.dim -flop2 b.dim -ramsize 4M",
            "",
        ];
        for line in fine {
            assert!(names_a_game(line.as_bytes()), "{line}");
        }
        let long = format!("pong {}", "x".repeat(5000));
        let refused = [
            "pong -autoboot_script notes.zip",
            "pong -SCRIPT notes.zip",
            r#"pong "-script" notes.zip"#,
            "pong\x0b-script notes.zip",
            "pong\x1c-script notes.zip",
            "pong --script notes.zip",
            "pong -autoboot_command x",
            "pong -readconfig -inipath .",
            "pong -plugins -pluginspath .",
            "pong -cart1 -console",
            "pong -rp1 x",
            "pong -aviwrite C:/x",
            r"pong -rp \\evil.example\roms",
            "pong -rp //evil.example/roms",
            r"pong -rp x;\\evil.example\roms",
            "pong -rp x;//evil.example/roms",
            r"pong -rp \/evil.example/roms",
            r"pong -cart1 /\evil.example\a.zip",
            r"pong -rp \??\UNC\evil.example\roms",
            &long,
        ];
        for line in refused {
            assert!(!names_a_game(line.as_bytes()), "{line:?}");
        }
        assert!(!names_a_game(b"pong\xa0-script notes.zip"));
        assert!(!names_a_game(b"pong\x85-script notes.zip"));
    }
}
