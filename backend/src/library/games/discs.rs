//! One game, one entry: a disc image is a small descriptor and its tracks. Spec 02 §1.4.

use std::{
    collections::{BTreeMap, HashMap},
    io::{self, Read},
    path::{Path, PathBuf},
    sync::LazyLock,
};

use regex::Regex;

use super::scan::{Entry, matches_any};
use crate::{foundation::text, library::ids};

const DESCRIPTORS: [&str; 6] = [".cue", ".gdi", ".m3u", ".ccd", ".mds", ".toc"];
const TRACKS: [&str; 4] = [".bin", ".img", ".iso", ".raw"];
/// A real one is some kilobytes. What follows is not read.
const MAX_DESCRIPTOR_BYTES: u64 = 1024 * 1024;

/// `FILE "game.bin" BINARY` in a `.cue`, a bare name in a `.gdi`.
#[expect(clippy::unwrap_used, reason = "a constant pattern, compiled by the tests")]
static REFERENCE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)"([^"]+)"|([^\s"]+\.(?:bin|img|iso|raw|cue|chd|wav|mp3|ogg|flac))"#).unwrap()
});

#[derive(Default)]
pub struct Hidden {
    /// The name in lower case of a file that is part of another entry: that entry. Playtime was kept under
    /// the name that was shown, and has to follow.
    pub by_name: HashMap<String, String>,
    /// The descriptors that were read.
    pub read: Vec<PathBuf>,
}

pub fn has_descriptor(entries: &[Entry]) -> bool {
    entries.iter().any(|entry| DESCRIPTORS.contains(&entry.lower_suffix().as_str()))
}

/// Only a descriptor this system shows hides anything: a grid older than `*.cue` went from one game to none.
pub fn hidden(entries: &[Entry], extensions: &[String]) -> Hidden {
    let mut hidden = Hidden::default();
    let mut stems: HashMap<String, &str> = HashMap::new();
    let is_descriptor = |entry: &&Entry| {
        DESCRIPTORS.contains(&entry.lower_suffix().as_str()) && matches_any(&entry.lower_name(), extensions)
    };
    for descriptor in entries.iter().filter(is_descriptor) {
        stems.entry(stem_key(&descriptor.name)).or_insert(&descriptor.name);
        hidden.read.push(descriptor.path.clone());
        // One that cannot be read hides nothing by its content.
        let content = read_start(&descriptor.path).unwrap_or_default();
        for name in names_in(&descriptor.lower_suffix(), &content) {
            hidden.by_name.entry(name).or_insert_with(|| descriptor.name.clone());
        }
    }
    // A dump renamed while its descriptor still points at the old name. Never a descriptor by its own stem.
    for track in entries.iter().filter(|entry| TRACKS.contains(&entry.lower_suffix().as_str())) {
        if let Some(owner) = stems.get(&stem_key(&track.name)) {
            hidden.by_name.entry(track.lower_name()).or_insert_with(|| (*owner).to_owned());
        }
    }
    hidden
}

fn stem_key(name: &str) -> String {
    text::stem(name).trim().to_lowercase()
}

fn read_start(path: &Path) -> io::Result<String> {
    let mut content = Vec::new();
    ids::open_file(path)?.take(MAX_DESCRIPTOR_BYTES).read_to_end(&mut content)?;
    Ok(String::from_utf8_lossy(&content).into_owned())
}

/// The files a descriptor names, in lower case, without their folder.
fn names_in(suffix: &str, content: &str) -> Vec<String> {
    let last_part = |written: &str| text::base_name(written.trim()).to_lowercase();
    let names: Vec<String> = if suffix == ".m3u" {
        // Paths without quotes, often with blanks: a line is one path.
        let lines = content.lines().map(str::trim).filter(|line| !line.starts_with('#'));
        lines.map(last_part).collect()
    } else {
        let found = REFERENCE.captures_iter(content);
        found.filter_map(|found| found.get(1).or(found.get(2))).map(|name| last_part(name.as_str())).collect()
    };
    names.into_iter().filter(|name| !name.is_empty()).collect()
}

/// For each file of a disc that is not in `shown`, in lower case: the one of the same disc that is. The
/// extensions of the grid are not looked at: they may have changed since the player's hours were counted.
pub fn shown_instead(entries: &[Entry], shown: &[String]) -> HashMap<String, String> {
    let mut discs: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (name, owner) in hidden(entries, &[]).by_name {
        discs.entry(owner.clone()).or_insert_with(|| vec![owner.to_lowercase()]).push(name);
    }
    let listed: HashMap<String, usize> =
        shown.iter().enumerate().map(|(place, name)| (name.to_lowercase(), place)).collect();
    let mut instead = HashMap::new();
    for members in discs.values() {
        let first = members.iter().filter_map(|name| listed.get(name)).min();
        let Some(kept) = first.and_then(|place| shown.get(*place)) else { continue };
        // A disc listed under its own name keeps its hours: one list may name two of them.
        let others = members.iter().filter(|name| !listed.contains_key(*name));
        instead.extend(others.map(|name| (name.clone(), kept.clone())));
    }
    instead
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::{
        super::scan::{Rules, children, scan},
        *,
    };

    const DISCS: [&str; 3] = ["*.cue", "*.bin", "*.m3u"];

    fn folder_with(files: &[(&str, &str)]) -> tempfile::TempDir {
        let folder = tempfile::tempdir().unwrap();
        for (name, content) in files {
            fs::write(folder.path().join(name), content).unwrap();
        }
        folder
    }

    fn shown(folder: &Path, extensions: &[&str]) -> Vec<String> {
        let extensions = extensions.iter().map(|text| (*text).to_owned()).collect();
        let scan = scan(folder, &Rules { extensions, ..Rules::default() }, |_| None).unwrap();
        scan.shown.into_iter().map(|shown| shown.entry.name).collect()
    }

    // spec 02 R1, R2, R3
    #[test]
    fn a_descriptor_stands_for_its_tracks() {
        for files in [
            &[("Meadow.cue", "FILE \"Meadow.bin\" BINARY"), ("Meadow.bin", "")][..],
            &[("Dragon .cue", "FILE \"Dragon (Europe).bin\" BINARY"), ("Dragon .bin", "")],
            &[
                ("Meadow.cue", "FILE \"M (Track 1).bin\" BINARY\nFILE \"M (Track 2).bin\" BINARY"),
                ("M (Track 1).bin", ""),
                ("m (track 2).BIN", ""),
            ],
            &[("Meadow.cue", "file sub\\Meadow.old.bin binary"), ("meadow.old.bin", "")],
        ] {
            let folder = folder_with(files);
            assert_eq!(shown(folder.path(), &DISCS), [files[0].0]);
            assert_eq!(shown(folder.path(), &[]), [files[0].0]);
        }
    }

    const TWO_DISCS: [(&str, &str); 5] = [
        ("Two Moons.m3u", "#EXTM3U\n\n  Two Moons (Disc 1).cue \r\ndiscs\\Two Moons (Disc 2).cue\n"),
        ("Two Moons (Disc 1).cue", "FILE \"one.bin\" BINARY"),
        ("Two Moons (Disc 2).cue", "FILE \"two.bin\" BINARY"),
        ("one.bin", ""),
        ("two.bin", ""),
    ];

    // spec 02 R4
    #[test]
    fn a_playlist_stands_for_its_discs_and_their_tracks() {
        assert_eq!(shown(folder_with(&TWO_DISCS).path(), &DISCS), ["Two Moons.m3u"]);
    }

    // spec 02 R5, R6
    #[test]
    fn a_descriptor_that_is_not_shown_hides_nothing() {
        let folder = folder_with(&[("Meadow.cue", "FILE \"Meadow.bin\" BINARY"), ("Meadow.bin", "")]);
        assert_eq!(shown(folder.path(), &["*.bin"]), ["Meadow.bin"]);
        assert_eq!(shown(folder.path(), &[]), ["Meadow.cue"]);
        let folder = folder_with(&TWO_DISCS);
        assert_eq!(shown(folder.path(), &["*.cue", "*.bin"]).len(), 2);
    }

    // spec 02 R7
    #[test]
    fn what_no_descriptor_names_stays() {
        let folder = folder_with(&[("Meadow.cue", "FILE \"Meadow.bin\" BINARY"), ("Lonely.bin", "")]);
        assert_eq!(shown(folder.path(), &DISCS), ["Lonely.bin", "Meadow.cue"]);
        let folder = folder_with(&[("a.bin", ""), ("b.iso", "")]);
        assert_eq!(shown(folder.path(), &[]), ["a.bin", "b.iso"]);
    }

    #[test]
    fn a_hostile_descriptor_is_read_up_to_a_limit() {
        let folder =
            folder_with(&[("Huge.cue", "FILE \"Near.bin\" BINARY"), ("Near.bin", ""), ("Far.bin", "")]);
        let path = folder.path().join("Huge.cue");
        let mut content = fs::read(&path).unwrap();
        content.resize(MAX_DESCRIPTOR_BYTES as usize, b' ');
        content.extend(b"FILE \"Far.bin\" BINARY");
        fs::write(&path, content).unwrap();
        fs::File::options().write(true).open(&path).unwrap().set_len(2 << 30).unwrap();
        assert_eq!(shown(folder.path(), &DISCS), ["Far.bin", "Huge.cue"]);
        assert_eq!(read_start(&path).unwrap().len() as u64, MAX_DESCRIPTOR_BYTES);
    }

    fn instead(files: &[(&str, &str)], listed: &[&str]) -> Vec<(String, String)> {
        let folder = folder_with(files);
        let entries = children(folder.path()).unwrap();
        let listed: Vec<_> = listed.iter().map(|name| (*name).to_owned()).collect();
        let mut instead: Vec<_> = shown_instead(&entries, &listed).into_iter().collect();
        instead.sort();
        instead
    }

    fn pair(from: &str, to: &str) -> (String, String) {
        (from.to_owned(), to.to_owned())
    }

    // spec 02 R17, R19, R20; spec 04 R19
    #[test]
    fn the_listed_file_of_a_disc_stands_for_the_others() {
        const DUMP: [(&str, &str); 3] = [
            ("Comet.cue", "FILE \"Comet (Track 1).bin\" BINARY\nFILE \"Comet (Track 2).bin\" BINARY"),
            ("Comet (Track 1).bin", ""),
            ("Comet (Track 2).bin", ""),
        ];
        assert_eq!(
            instead(&DUMP, &["Comet.cue"]),
            [pair("comet (track 1).bin", "Comet.cue"), pair("comet (track 2).bin", "Comet.cue")]
        );
        assert_eq!(
            instead(&DUMP[..2], &["Comet (Track 1).bin"]),
            [pair("comet (track 2).bin", "Comet (Track 1).bin"), pair("comet.cue", "Comet (Track 1).bin")]
        );
        assert_eq!(instead(&DUMP, &[]), []);
        assert_eq!(instead(&[("a.nes", ""), ("b.bin", "")], &["a.nes", "b.bin"]), []);
        assert_eq!(
            instead(&[("d.gdi", "2\n1 0 4 2352 track01.bin 0")], &["d.gdi"]),
            [pair("track01.bin", "d.gdi")]
        );
        let discs = [("IX.m3u", "# two\nIX (Disc 1).chd\nsub/IX (Disc 2).chd\n")];
        assert_eq!(
            instead(&discs, &["IX.m3u"]),
            [pair("ix (disc 1).chd", "IX.m3u"), pair("ix (disc 2).chd", "IX.m3u")]
        );
        // A grid that does not scan lists: each disc is a game of its own.
        let both = instead(&discs, &["IX (Disc 1).chd", "IX (Disc 2).chd"]);
        assert_eq!(both, [pair("ix.m3u", "IX (Disc 1).chd")]);
    }

    #[test]
    fn the_hours_of_a_hidden_file_have_a_place_to_go() {
        let folder = folder_with(&[("Meadow.cue", "FILE \"Old.bin\" BINARY"), ("Meadow.bin", "")]);
        let entries = children(folder.path()).unwrap();
        let instead = |extensions: &[&str]| shown_instead(&entries, &shown(folder.path(), extensions));
        assert_eq!(instead(&DISCS)["meadow.bin"], "Meadow.cue");
        assert_eq!(instead(&["*.bin"])["meadow.cue"], "Meadow.bin");
        assert!(instead(&["*.chd"]).is_empty());
    }
}
