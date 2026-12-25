//! The PC as root sees it: where its files are, and how its programs are started.

use std::{
    fs, io,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use rustix::process::{Pid, Signal, kill_process};

pub struct Root {
    /// `/`, or the folder of a test.
    folder: PathBuf,
}

impl Root {
    pub fn of_this_pc() -> Self {
        Self { folder: PathBuf::from("/") }
    }

    #[cfg(test)]
    pub fn at(folder: &Path) -> Self {
        Self { folder: folder.to_owned() }
    }

    /// `path` has no slash at its front.
    pub fn file(&self, path: &str) -> PathBuf {
        self.folder.join(path)
    }

    /// Whole or not at all, also over a power cut.
    pub fn write(&self, path: &str, text: &str) -> Result<(), String> {
        let (file, beside) = (self.file(path), self.file(&format!("{path}.new")));
        let written = || -> io::Result<()> {
            fs::create_dir_all(file.parent().unwrap_or(Path::new("/")))?;
            fs::write(&beside, text)?;
            fs::File::open(&beside)?.sync_all()?;
            fs::rename(&beside, &file)
        };
        written().map_err(|error| format!("{}: {error}", file.display()))
    }

    /// `false`: it was not there.
    pub fn remove(&self, path: &str) -> Result<bool, String> {
        match fs::remove_file(self.file(path)) {
            Ok(()) => Ok(true),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(format!("{path}: {error}")),
        }
    }

    /// The programs of this PC do not know the folder of a test.
    fn is_of_a_test(&self) -> bool {
        cfg!(test) && self.folder != Path::new("/")
    }

    /// A program by its full path, with nothing of the caller's environment. What it says goes to the caller.
    fn command(program: &str, arguments: &[&str]) -> Command {
        let mut command = Command::new(program);
        command.args(arguments).env_clear().env("PATH", "/usr/bin").env("LC_ALL", "C.UTF-8");
        command.current_dir("/").stdin(Stdio::null());
        command
    }

    pub fn run(&self, program: &str, arguments: &[&str], limit: Duration) -> Result<(), String> {
        if self.is_of_a_test() {
            return Ok(());
        }
        let mut child =
            Self::command(program, arguments).spawn().map_err(|error| format!("{program}: {error}"))?;
        let end = Instant::now() + limit;
        loop {
            match child.try_wait() {
                Ok(Some(status)) if status.success() => return Ok(()),
                Ok(Some(status)) => return Err(format!("{program} failed ({status})")),
                Ok(None) if Instant::now() < end => thread::sleep(Duration::from_millis(100)),
                Ok(None) => {
                    stop(&mut child);
                    return Err(format!("{program} did not end within {} s", limit.as_secs()));
                }
                Err(error) => return Err(format!("{program}: {error}")),
            }
        }
    }

    pub fn answer(&self, program: &str, arguments: &[&str]) -> Result<String, String> {
        if self.is_of_a_test() {
            return Ok(String::new());
        }
        let answer = Self::command(program, arguments).output();
        let answer = answer.map_err(|error| format!("{program}: {error}"))?;
        Ok(String::from_utf8_lossy(&answer.stdout).into_owned())
    }
}

/// `pacman` puts its lock away when it is asked to end, and leaves it when it is killed: nothing could be
/// installed any more.
fn stop(child: &mut Child) {
    if let Some(pid) = i32::try_from(child.id()).ok().and_then(Pid::from_raw) {
        let _ = kill_process(pid, Signal::TERM);
    }
    let end = Instant::now() + Duration::from_secs(20);
    while Instant::now() < end {
        if !matches!(child.try_wait(), Ok(None)) {
            return;
        }
        thread::sleep(Duration::from_millis(100));
    }
    let _ = child.kill();
    let _ = child.wait();
}
