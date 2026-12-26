pub use crate::packs::pads::playstation::Pads;

#[cfg(test)]
mod tests {
    use platform::Os;
    use regex::Regex;

    use crate::packs::{
        ini, pack,
        pads::scenarios::Played,
        testing::{id, shipped},
    };

    // spec 04 R46
    /// DuckStation keeps a save in its memory for some seconds. Its log says so, and when it is on the disk.
    #[test]
    fn a_save_is_held_from_its_last_sector_to_the_disk() {
        let server = shipped(Os::Windows);
        let pack = pack(&server.app, &id("duckstation")).unwrap();
        let late = pack.launch.as_ref().unwrap().late_save.as_ref().unwrap();
        let last =
            |rule: &str, log: &str| Regex::new(rule).unwrap().find_iter(log).last().map(|it| it.start());
        let start = "I/Pad: Memory card slot 0: C:\\memcards\\Crash_1.mcd\n";
        // The BIOS or a game that tries the card.
        let trial = "I/MemoryCard: Writing memory card sector 63\n";
        let save = "I/MemoryCard: Writing memory card sector 64\n";
        let disk = "I/MemoryCard: Saving memory card to Crash_1.mcd...\n";
        for (lines, is_held) in [
            (&[start][..], false),
            (&[start, trial], false),
            (&[start, trial, save], true),
            (&[start, save, disk], false),
            (&[start, save, disk, trial], false),
            (&[start, save, disk, save], true),
        ] {
            let log = lines.concat();
            assert_eq!(last(&late.held, &log) > last(&late.written, &log), is_held, "{log}");
        }
        for sector in [0, 5, 6, 7, 59, 60, 62, 63, 64, 69, 163, 630, 639, 1023] {
            let line = format!("Writing memory card sector {sector}\n");
            assert_eq!(last(&late.held, &line).is_some(), sector != 63, "{sector}");
        }
        // Its folder and its name are DuckStation's own.
        assert_eq!(late.log, format!("{}/duckstation.log", pack.config.as_ref().unwrap().dest));
        let seed = Played::on("duckstation", Os::Windows).text("settings.ini");
        for (key, value) in [("LogToFile", "true"), ("LogLevel", "Info"), ("MemoryCard", "true")] {
            assert_eq!(ini::value(&seed, "Logging", key), Some(value), "{key}");
        }
    }
}
