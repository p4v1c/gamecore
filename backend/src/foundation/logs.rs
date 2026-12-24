//! The server's log: `backend/backend.log` for every warning, and one file per area for its whole story.
//! Spec 01 §3.6.
//!
//! The logger is the only global of the backend. An area is known by the module that speaks: nothing to do
//! in a feature but `log::info!`.

use std::{
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard, OnceLock, PoisonError},
};

use log::{Level, LevelFilter, Log, Metadata, Record};

use super::log_files::{self, Usage};

const MOST_BYTES: u64 = 2 * 1024 * 1024;
/// `x.log.1` and `x.log.2`.
const OLD_COPIES: u32 = 2;
/// What the interface reports is logged under this name.
pub const UI: &str = "gamecore.ui";

/// The first match wins.
const SECTIONS: [(&str, &str); 14] = [
    ("backend::controllers", "controllers"),
    ("backend::settings::usb", "controllers"),
    ("platform::sdl", "controllers"),
    ("platform::linux::pads", "controllers"),
    ("platform::windows::pads", "controllers"),
    ("backend::media", "media"),
    ("backend::launch", "session"),
    ("backend::power", "session"),
    ("platform::linux::sleep", "session"),
    ("platform::windows::sleep", "session"),
    ("backend::settings", "network"),
    ("backend::update", "ota"),
    ("backend::addons", "addons"),
    (UI, "ui"),
];

static LOGGER: OnceLock<Logger> = OnceLock::new();

/// Starts logging in the folder `logs`. Once per process; a test leaves it out and writes nothing.
pub fn install(logs: &Path, is_debug: bool) {
    let logger = LOGGER.get_or_init(|| Logger::new(logs, is_debug));
    if log::set_logger(logger).is_ok() {
        log::set_max_level(if is_debug { LevelFilter::Debug } else { LevelFilter::Info });
    }
}

/// Deletes every log and tells what was there. A line written meanwhile waits, and lands in a new file.
pub fn purge(logs: &Path) -> Usage {
    let freed = log_files::usage(logs);
    {
        let mut files = LOGGER.get().map(Logger::lock);
        for file in files.iter_mut().flat_map(|files| files.iter_mut()) {
            file.open = None;
        }
        log_files::delete_all(logs);
    }
    log::info!("logs: {} files deleted, {} bytes", freed.files, freed.bytes);
    freed
}

fn section_of(target: &str) -> Option<&'static str> {
    let is_in = |module: &str| {
        target.strip_prefix(module).is_some_and(|rest| rest.is_empty() || rest.starts_with("::"))
    };
    SECTIONS.iter().find(|(module, _)| is_in(module)).map(|(_, section)| *section)
}

struct Logger {
    is_debug: bool,
    /// `backend` first, then one per section.
    files: Mutex<Vec<LogFile>>,
}

struct LogFile {
    section: &'static str,
    path: PathBuf,
    open: Option<(File, u64)>,
}

impl Logger {
    fn new(logs: &Path, is_debug: bool) -> Self {
        let mut names = vec!["backend"];
        for (_, section) in SECTIONS {
            if !names.contains(&section) {
                names.push(section);
            }
        }
        let file = |section| LogFile {
            section,
            path: logs.join(section).join(format!("{section}.log")),
            open: None,
        };
        Self { is_debug, files: Mutex::new(names.into_iter().map(file).collect()) }
    }

    fn lock(&self) -> MutexGuard<'_, Vec<LogFile>> {
        self.files.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The most talkative level a module may use.
    fn level_of(&self, target: &str) -> LevelFilter {
        let is_ours = target.starts_with("backend") || target.starts_with("platform") || target == UI;
        // A library's own debug lines hold addresses, with their keys.
        match section_of(target) {
            _ if is_ours && self.is_debug => LevelFilter::Debug,
            Some(_) => LevelFilter::Info,
            None => LevelFilter::Warn,
        }
    }
}

impl Log for Logger {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        metadata.level() <= self.level_of(metadata.target())
    }

    fn log(&self, record: &Record<'_>) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let date = jiff::ZonedDateTime::now().strftime("%Y-%m-%d %H:%M:%S,%3f");
        let line = format!("{date} {} {}: {}\n", level_name(record.level()), record.target(), record.args());
        #[cfg(not(test))]
        // Windows gives a service no console: nowhere to write is no error.
        let _ = io::stderr().write_all(line.as_bytes());

        let section = section_of(record.target());
        for file in self.lock().iter_mut() {
            let is_wanted = match file.section {
                "backend" => record.level() <= Level::Warn,
                name => section == Some(name) && record.level() <= Level::Info,
            };
            if is_wanted {
                file.write(line.as_bytes());
            }
        }
    }

    fn flush(&self) {}
}

/// As the present edition writes them.
fn level_name(level: Level) -> &'static str {
    match level {
        Level::Error => "ERROR",
        Level::Warn => "WARNING",
        Level::Info => "INFO",
        Level::Debug | Level::Trace => "DEBUG",
    }
}

impl LogFile {
    /// A failure is dropped: there is nowhere left to say it. The next line opens the file again.
    fn write(&mut self, line: &[u8]) {
        let size = line.len() as u64;
        if self.open.as_ref().is_some_and(|(_, written)| written + size > MOST_BYTES) {
            self.open = None;
            self.rotate();
        }
        if self.open.is_none() {
            self.open = self.append().ok();
        }
        if let Some((file, written)) = &mut self.open {
            match file.write_all(line) {
                Ok(()) => *written += size,
                Err(_) => self.open = None,
            }
        }
    }

    fn append(&self) -> io::Result<(File, u64)> {
        // Made again after a purge.
        fs::create_dir_all(self.path.parent().unwrap_or(Path::new(".")))?;
        let file = OpenOptions::new().create(true).append(true).open(&self.path)?;
        let written = file.metadata()?.len();
        Ok((file, written))
    }

    fn rotate(&self) {
        let copy = |number: u32| match number {
            0 => self.path.clone(),
            number => self.path.with_extension(format!("log.{number}")),
        };
        for number in (0..OLD_COPIES).rev() {
            let _ = fs::rename(copy(number), copy(number + 1));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn say(logger: &Logger, level: Level, target: &str, text: &str) {
        logger.log(&Record::builder().level(level).target(target).args(format_args!("{text}")).build());
    }

    fn read(logs: &Path, name: &str) -> String {
        fs::read_to_string(logs.join(name)).unwrap_or_default()
    }

    // spec 01 R46
    #[test]
    fn each_area_writes_its_file_and_warnings_reach_the_general_one() {
        let logs = tempfile::tempdir().unwrap();
        let logger = Logger::new(logs.path(), false);
        say(&logger, Level::Info, "backend::controllers::roster", "a pad");
        say(&logger, Level::Warn, "backend::settings::wifi", "no wifi");
        say(&logger, Level::Info, "backend::library", "not kept");
        say(&logger, Level::Debug, "backend::controllers", "not kept");
        say(&logger, Level::Info, "ureq::run", "https://host/?key=secret");

        let pads = read(logs.path(), "controllers/controllers.log");
        assert!(pads.ends_with(" INFO backend::controllers::roster: a pad\n"), "{pads}");
        assert_eq!(pads.lines().count(), 1);
        // 2026-12-24 01:02:03,123
        assert_eq!(pads.as_bytes()[19], b',');
        assert_eq!(pads.as_bytes()[23], b' ');
        let general = read(logs.path(), "backend/backend.log");
        assert!(general.ends_with(" WARNING backend::settings::wifi: no wifi\n"), "{general}");
        assert_eq!(general.lines().count(), 1);
        assert!(read(logs.path(), "network/network.log").contains("no wifi"));
    }

    #[test]
    fn debug_never_shows_what_a_library_says() {
        let logs = tempfile::tempdir().unwrap();
        let logger = Logger::new(logs.path(), true);
        let is_shown =
            |target| logger.enabled(&Metadata::builder().level(Level::Debug).target(target).build());
        assert!(is_shown("backend::library"));
        assert!(!is_shown("ureq::run"));
    }

    #[test]
    fn a_full_file_moves_aside_and_two_old_ones_stay() {
        let logs = tempfile::tempdir().unwrap();
        let logger = Logger::new(logs.path(), false);
        let half = "x".repeat(MOST_BYTES as usize / 2);
        for _ in 0..9 {
            say(&logger, Level::Error, UI, &half);
        }
        let mut names: Vec<_> = fs::read_dir(logs.path().join("ui"))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        assert_eq!(names, ["ui.log", "ui.log.1", "ui.log.2"]);
    }

    /// The only test of the process that installs the global logger.
    // spec 01 R47
    #[test]
    fn logging_goes_on_after_a_purge() {
        let logs = tempfile::tempdir().unwrap();
        install(logs.path(), false);
        install(logs.path(), false);
        log::error!(target: UI, "before");
        let freed = purge(logs.path());
        assert!(freed.files >= 2);
        assert_eq!(read(logs.path(), "ui/ui.log"), "");
        log::error!(target: UI, "after");
        let text = read(logs.path(), "ui/ui.log");
        assert!(text.contains("after") && !text.contains("before"));
        assert_eq!(text.lines().count(), 1);
    }
}
