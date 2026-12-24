//! The server's log: `backend/backend.log` for every warning, and one file per area for its whole story.
//! Spec 01 §3.6.
//!
//! A thread of its own writes, so that a disk that hangs stops the log and not the TV: a line that finds the
//! queue full is counted and lost.
//!
//! The logger is the only global of the backend. An area is known by the module that speaks: nothing to do
//! in a feature but `log::info!`.

use std::{
    fs::{self, File, OpenOptions},
    io::{self, Write},
    panic,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, OnceLock, PoisonError,
        atomic::{AtomicU64, Ordering},
        mpsc::{Receiver, SyncSender, sync_channel},
    },
    thread,
    time::Duration,
};

use log::{Level, LevelFilter, Log, Metadata, Record};

use super::log_files::{self, Usage};

const MOST_BYTES: u64 = 2 * 1024 * 1024;
/// `x.log.1` and `x.log.2`.
const OLD_COPIES: u32 = 2;
/// Lines waiting for the disk: some minutes of a busy evening.
const QUEUE: usize = 1024;
/// For the last lines before the end. Reached only when the disk hangs.
const FLUSH: Duration = Duration::from_secs(1);
/// What the interface reports is logged under this name.
pub const UI: &str = "gamecore.ui";
/// Its remarks go to the general file: when the server started, and which version.
const BOOT: &str = "backend::boot";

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

/// Starts logging in the folder `logs`, panics included. Once per process; a test leaves it out and writes
/// nothing.
pub fn install(logs: &Path, is_debug: bool) {
    let logger = LOGGER.get_or_init(|| Logger::new(logs, is_debug));
    if log::set_logger(logger).is_ok() {
        log::set_max_level(if is_debug { LevelFilter::Debug } else { LevelFilter::Info });
        let usual = panic::take_hook();
        panic::set_hook(Box::new(move |fault| {
            // Windows has no console to read it in.
            log::error!(target: "backend", "{}", log_files::one_line(&fault.to_string()));
            usual(fault);
        }));
    }
}

/// Deletes every log and tells what was there. A line written meanwhile waits, and lands in a new file.
pub fn purge(logs: &Path) -> Usage {
    log::logger().flush();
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
    queue: SyncSender<Message>,
    lost: Arc<AtomicU64>,
    files: Files,
}

/// `backend` first, then one per section.
type Files = Arc<Mutex<Vec<LogFile>>>;

enum Message {
    Line {
        text: String,
        is_general: bool,
        section: Option<&'static str>,
    },
    /// Answered once everything before it is written.
    Flush(SyncSender<()>),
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
        let files: Files = Arc::new(Mutex::new(names.into_iter().map(file).collect()));
        let lost = Arc::new(AtomicU64::new(0));
        let (queue, lines) = sync_channel(QUEUE);
        let (of_thread, of_count) = (files.clone(), lost.clone());
        // Refused: the PC has no thread left, and the lines are lost.
        let _ = thread::Builder::new()
            .name("logs".to_owned())
            .spawn(move || write_lines(&lines, &of_thread, &of_count));
        Self { is_debug, queue, lost, files }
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
            None if target == BOOT => LevelFilter::Info,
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
        let line = Message::Line {
            text: line(record.level(), record.target(), &record.args().to_string()),
            is_general: record.level() <= Level::Warn
                || (record.target() == BOOT && record.level() <= Level::Info),
            section: section_of(record.target()).filter(|_| record.level() <= Level::Info),
        };
        if self.queue.try_send(line).is_err() {
            self.lost.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn flush(&self) {
        let (done, wait) = sync_channel(1);
        if self.queue.try_send(Message::Flush(done)).is_ok() {
            let _ = wait.recv_timeout(FLUSH);
        }
    }
}

fn line(level: Level, target: &str, words: &str) -> String {
    let date = jiff::ZonedDateTime::now().strftime("%Y-%m-%d %H:%M:%S,%3f");
    format!("{date} {} {target}: {words}\n", level_name(level))
}

/// The thread of the log.
fn write_lines(lines: &Receiver<Message>, files: &Files, lost: &AtomicU64) {
    while let Ok(message) = lines.recv() {
        let (text, is_general, section) = match message {
            Message::Line { text, is_general, section } => (text, is_general, section),
            Message::Flush(done) => {
                let _ = done.try_send(());
                continue;
            }
        };
        #[cfg(not(test))]
        // Windows gives a service no console: nowhere to write is no error.
        let _ = io::stderr().write_all(text.as_bytes());

        let lost = lost.swap(0, Ordering::Relaxed);
        for file in files.lock().unwrap_or_else(PoisonError::into_inner).iter_mut() {
            let is_wanted =
                if file.section == "backend" { is_general } else { section == Some(file.section) };
            if file.section == "backend" && lost > 0 {
                let words = format!("{lost} lines lost, the disk did not follow");
                file.write(line(Level::Warn, "backend", &words).as_bytes());
            }
            if is_wanted {
                file.write(text.as_bytes());
            }
        }
    }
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
        logger.flush();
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
        log::logger().flush();
        let text = read(logs.path(), "ui/ui.log");
        assert!(text.contains("after") && !text.contains("before"));
        assert_eq!(text.lines().count(), 1);

        let fell = thread::spawn(|| panic!("a fault\nof a feature")).join();
        assert!(fell.is_err());
        log::logger().flush();
        let general = read(logs.path(), "backend/backend.log");
        assert!(general.contains("logs.rs") && general.contains("a fault\\nof a feature"), "{general}");
    }

    #[test]
    fn the_start_is_in_the_general_file_without_being_a_warning() {
        let logs = tempfile::tempdir().unwrap();
        let logger = Logger::new(logs.path(), false);
        say(&logger, Level::Info, BOOT, "GameCore answers");
        assert!(read(logs.path(), "backend/backend.log").contains(" INFO backend::boot: GameCore answers"));
    }

    /// A pipe nobody reads: opening it waits for ever, as a disk that hangs does.
    #[cfg(unix)]
    #[test]
    fn a_disk_that_hangs_does_not_stop_who_speaks() {
        let logs = tempfile::tempdir().unwrap();
        fs::create_dir(logs.path().join("network")).unwrap();
        let pipe = logs.path().join("network/network.log");
        assert!(std::process::Command::new("mkfifo").arg(&pipe).status().unwrap().success());
        let general = logs.path().join("backend/backend.log");
        let logger = Arc::new(Logger::new(logs.path(), false));
        let (of_thread, (done, wait)) = (logger.clone(), sync_channel(1));
        thread::spawn(move || {
            let warn = || {
                let words = format_args!("no wifi");
                of_thread.log(
                    &Record::builder().level(Level::Warn).target("backend::settings").args(words).build(),
                );
            };
            warn();
            // Its thread takes the count, writes the general file, then hangs on the pipe.
            while !general.exists() {
                thread::sleep(Duration::from_millis(5));
            }
            for _ in 0..QUEUE * 2 {
                warn();
            }
            done.send(()).unwrap();
        });
        assert!(wait.recv_timeout(Duration::from_secs(60)).is_ok(), "the server would be frozen");
        assert_eq!(logger.lost.load(Ordering::Relaxed), QUEUE as u64);
    }
}
