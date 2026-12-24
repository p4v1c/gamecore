//! One option of an emulator's settings file, read and changed in place: every other byte stays as the
//! emulator, or the player, wrote it. Spec 04 §1.4, §1.5.

use std::{fs, io, ops::Range, path::Path};

use platform::files;

use crate::{foundation::errors::Result, packs::SettingsFormat};

/// Where an option is written.
#[derive(Debug, Clone, Copy)]
pub struct Entry<'a> {
    pub format: SettingsFormat,
    /// `None`: the file has no sections.
    pub section: Option<&'a str>,
    pub key: &'a str,
}

/// `None`: no such file. Text that is not UTF-8 is an error: written back, it would be damaged.
pub fn read_file(path: &Path) -> Result<Option<String>> {
    match files::read_shared(path) {
        Ok(bytes) => {
            let text = String::from_utf8(bytes)
                .map_err(|error| anyhow::anyhow!("{}: not UTF-8 text: {error}", path.display()))?;
            Ok(Some(text))
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(anyhow::anyhow!("{}: {error}", path.display()).into()),
    }
}

/// The folder too: an emulator that never ran has none.
pub fn write_file(path: &Path, text: &str) -> Result<()> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    Ok(files::write_atomically(path, text.as_bytes())?)
}

impl Entry<'_> {
    /// The text after the sign, as it is written. `None`: no such option.
    pub fn read(&self, text: &str) -> Option<String> {
        let lines: Vec<_> = text.split_inclusive('\n').collect();
        let (_, line) = self.find(&lines)?;
        Some(line.value.to_owned())
    }

    /// The text with this option set, added when it is missing; `None` removes it. A line that is there
    /// keeps its indentation and its spaces.
    pub fn write(&self, text: &str, value: Option<&str>) -> String {
        let lines: Vec<_> = text.split_inclusive('\n').collect();
        let end = if text.contains("\r\n") { "\r\n" } else { "\n" };
        let (at, removed, added) = match (self.find(&lines), value) {
            (None, None) => return text.to_owned(),
            (Some((_, line)), Some(value)) if line.value == value => return text.to_owned(),
            (Some((at, _)), None) => (at, 1, String::new()),
            (Some((at, line)), Some(value)) => {
                let before = match self.format {
                    SettingsFormat::Ini => line.before.to_owned(),
                    // YAML needs a space before a value, and an empty option has none.
                    SettingsFormat::Yaml if value.is_empty() => line.before.trim_end().to_owned(),
                    SettingsFormat::Yaml if line.before.ends_with(':') => format!("{} ", line.before),
                    SettingsFormat::Yaml => line.before.to_owned(),
                };
                (at, 1, format!("{before}{value}{}", line.end))
            }
            (None, Some(value)) => {
                let (at, header) = self.place(&lines, end);
                let option = match self.format {
                    SettingsFormat::Ini => format!("{} = {value}{end}", self.key),
                    SettingsFormat::Yaml => format!("  {}: {value}{end}", self.key),
                };
                (at, 0, header + &option)
            }
        };
        let mut text: String = lines.iter().take(at).copied().collect();
        // The last line of a file may have no end.
        if !added.is_empty() && !text.is_empty() && !text.ends_with('\n') {
            text.push_str(end);
        }
        text.push_str(&added);
        text.extend(lines.iter().skip(at + removed).copied());
        text
    }

    /// Where a missing option goes, and the header it needs first.
    fn place(&self, lines: &[&str], end: &str) -> (usize, String) {
        let Some(section) = self.section else {
            // RetroArch reads an `#include` last: an option after it could lose to it.
            let include = lines.iter().position(|line| line.starts_with("#include"));
            return (include.unwrap_or(lines.len()), String::new());
        };
        if let Some(span) = self.span(lines) {
            let body = lines.get(span.clone()).unwrap_or_default();
            let filled = body.iter().rposition(|line| !line.trim().is_empty()).map_or(0, |last| last + 1);
            return (span.start + filled, String::new());
        }
        let header = match self.format {
            SettingsFormat::Ini if lines.is_empty() => format!("[{section}]{end}"),
            SettingsFormat::Ini => format!("{end}[{section}]{end}"),
            SettingsFormat::Yaml => format!("{section}:{end}"),
        };
        (lines.len(), header)
    }

    /// The lines of the section, without its header.
    fn span(&self, lines: &[&str]) -> Option<Range<usize>> {
        let Some(section) = self.section else { return Some(0..lines.len()) };
        let is_header = |line: &&str| match self.format {
            SettingsFormat::Ini => line.trim() == format!("[{section}]"),
            SettingsFormat::Yaml => line.trim_end() == format!("{section}:"),
        };
        let is_next = |line: &&str| match self.format {
            SettingsFormat::Ini => line.trim_start().starts_with('['),
            SettingsFormat::Yaml => !line.trim().is_empty() && !line.starts_with([' ', '\t']),
        };
        let start = lines.iter().position(is_header)? + 1;
        let length = lines.iter().skip(start).position(is_next).unwrap_or(lines.len() - start);
        Some(start..start + length)
    }

    fn find<'t>(&self, lines: &[&'t str]) -> Option<(usize, Line<'t>)> {
        let span = self.span(lines)?;
        let start = span.start;
        let mut body = lines.get(span)?.iter().enumerate();
        body.find_map(|(at, line)| Some((start + at, self.split(line)?)))
    }

    fn split<'t>(&self, line: &'t str) -> Option<Line<'t>> {
        let text = line.trim_end_matches(['\r', '\n']);
        let end = line.get(text.len()..)?;
        let after_key = text.trim_start().strip_prefix(self.key)?;
        let after_sign = match self.format {
            SettingsFormat::Ini => after_key.trim_start().strip_prefix('=')?,
            // Without an indentation it is another section.
            SettingsFormat::Yaml if text.starts_with([' ', '\t']) => after_key.strip_prefix(':')?,
            SettingsFormat::Yaml => return None,
        };
        let value = after_sign.trim_start();
        Some(Line { before: text.strip_suffix(value)?, value, end })
    }
}

struct Line<'t> {
    /// Up to the value: indentation, key, sign, spaces.
    before: &'t str,
    value: &'t str,
    /// `\n`, `\r\n`, or nothing at the end of a file.
    end: &'t str,
}

#[cfg(test)]
mod tests {
    use super::*;

    const INI: SettingsFormat = SettingsFormat::Ini;
    const YAML: SettingsFormat = SettingsFormat::Yaml;

    fn entry<'a>(format: SettingsFormat, section: Option<&'a str>, key: &'a str) -> Entry<'a> {
        Entry { format, section, key }
    }

    // spec 04 R21; the option written without spaces was written twice (§1.4, X7)
    #[test]
    fn an_option_is_replaced_where_it_is_and_nothing_else_moves() {
        let text = "; mine\r\n[Core]\r\nCPU=1\r\n\r\n[Video]\r\n  Sky   =  off \r\nSkyline = 3\r\n";
        let sky = entry(INI, Some("Video"), "Sky");
        assert_eq!(sky.read(text).as_deref(), Some("off "));
        assert_eq!(sky.write(text, Some("on")), text.replace("off ", "on"));
        assert_eq!(entry(INI, Some("Core"), "CPU").write(text, Some("2")), text.replace("CPU=1", "CPU=2"));
        assert_eq!(sky.write(text, None), text.replace("  Sky   =  off \r\n", ""));
        assert_eq!(sky.write(text, Some("off ")), text);
        assert_eq!(entry(INI, Some("Core"), "Sky").read(text), None, "of another section");
    }

    #[test]
    fn a_missing_option_goes_at_the_end_of_its_section() {
        let text = "[Core]\nCPU = 1\n\n[Video]";
        assert_eq!(
            entry(INI, Some("Core"), "GPU").write(text, Some("2")),
            "[Core]\nCPU = 1\nGPU = 2\n\n[Video]"
        );
        assert_eq!(entry(INI, Some("Video"), "Sky").write(text, Some("1")), format!("{text}\nSky = 1\n"));
        assert_eq!(entry(INI, Some("New"), "a").write(text, Some("1")), format!("{text}\n\n[New]\na = 1\n"));
        assert_eq!(entry(INI, Some("New"), "a").write("", Some("1")), "[New]\na = 1\n");
        assert_eq!(entry(INI, Some("New"), "a").write(text, None), text);
    }

    // spec 04 R35
    #[test]
    fn without_a_section_an_option_goes_before_an_include() {
        let text = "video = \"x\"\n\n#include \"mine.cfg\"\n";
        let added = entry(INI, None, "savefile_directory").write(text, Some("\"/s\""));
        assert_eq!(added, "video = \"x\"\n\nsavefile_directory = \"/s\"\n#include \"mine.cfg\"\n");
        assert_eq!(entry(INI, None, "savefile_directory").write(&added, None), text);
    }

    // spec 04 R35
    #[test]
    fn a_key_with_a_backslash_is_not_the_one_without() {
        let text = "[Data%20Storage]\nnand=\nnand\\default=true\n";
        let of = |key| entry(INI, Some("Data%20Storage"), key);
        assert_eq!(of("nand\\default").write(text, Some("false")), text.replace("true", "false"));
        assert_eq!(of("nand").write(text, Some("/n")), text.replace("nand=\n", "nand=/n\n"));
    }

    #[test]
    fn a_yaml_option_keeps_its_depth() {
        let text = "Core:\n  Threads: 4\n  Deep:\n    Sky: off\nVideo:\n  Sky:\n\n# end\nSky: no\n";
        assert_eq!(entry(YAML, Some("Core"), "Sky").write(text, Some("on")), text.replace("off", "on"));
        assert_eq!(
            entry(YAML, Some("Video"), "Sky").write(text, Some("on")),
            text.replace("  Sky:\n\n", "  Sky: on\n\n")
        );
        assert_eq!(
            entry(YAML, Some("Video"), "Fog").write(text, Some("1")),
            text.replace("  Sky:\n\n", "  Sky:\n  Fog: 1\n\n")
        );
        assert_eq!(
            entry(YAML, Some("Audio"), "On").write("Core:\n  A: 1\n", Some("true")),
            "Core:\n  A: 1\nAudio:\n  On: true\n"
        );
        assert_eq!(
            entry(YAML, Some("Core"), "Threads").write(text, None),
            text.replace("  Threads: 4\n", "")
        );
    }

    // spec 04 R21
    #[test]
    fn an_empty_yaml_option_is_empty_again() {
        let text = "Video:\n  Sky:\n  Fog: 1\n";
        let sky = entry(YAML, Some("Video"), "Sky");
        let changed = sky.write(text, Some("on"));
        assert_eq!(changed, text.replace("Sky:", "Sky: on"));
        assert_eq!(sky.write(&changed, Some("")), text);
    }

    #[test]
    fn a_file_that_is_not_text_is_left_alone() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("emu.ini");
        assert_eq!(read_file(&path).unwrap(), None);
        std::fs::write(&path, [0xff, 0xfe, 0]).unwrap();
        assert!(read_file(&path).is_err());
    }
}
