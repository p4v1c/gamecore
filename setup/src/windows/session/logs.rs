//! One file for each program, and the one before: a crash is still there after the restart that follows it.

use std::{
    fs::{self, File},
    io::Write,
    path::Path,
    sync::{Mutex, PoisonError},
};

use anyhow::{Context, Result};

use crate::update::last::now;

const KEPT: u64 = 1_000_000;

pub fn open(path: &Path) -> Result<File> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder).with_context(|| folder.display().to_string())?;
    }
    if fs::metadata(path).is_ok_and(|found| found.len() > KEPT) {
        let _ = fs::rename(path, path.with_extension("log.1"));
    }
    File::options().create(true).append(true).open(path).with_context(|| path.display().to_string())
}

struct Log(Mutex<File>);

impl log::Log for Log {
    fn enabled(&self, about: &log::Metadata) -> bool {
        about.level() <= log::Level::Info
    }

    fn log(&self, record: &log::Record) {
        if self.enabled(record.metadata()) {
            let mut file = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            // In one go: the server writes in this file too.
            let line = format!("{} {} {}\n", now(), record.level(), record.args());
            let _ = file.write_all(line.as_bytes());
        }
    }

    fn flush(&self) {}
}

/// Without a log GameCore still starts.
pub fn start(path: &Path) {
    if let Ok(file) = open(path)
        && log::set_boxed_logger(Box::new(Log(Mutex::new(file)))).is_ok()
    {
        log::set_max_level(log::LevelFilter::Info);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_former_log_is_kept() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join(r"logs\session\session.log");
        open(&path).unwrap().write_all(&vec![b'x'; KEPT as usize + 1]).unwrap();
        open(&path).unwrap().write_all(b"new").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"new");
        assert_eq!(fs::metadata(path.with_extension("log.1")).unwrap().len(), KEPT + 1);
    }
}
