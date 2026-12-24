//! P4 of docs/architecture: can a server that was killed find its game again on Windows?
//!
//! Run by hand in a Windows machine: `cargo run -p platform --example job_adoption`.
//! A first process puts `ping` in a named job and leaves at once. The second must open the job by name,
//! still find the game in it, and end it. The game keeps a handle of the job, as spec 05 §1.10 says:
//! without one the name goes away with the first process.

#[cfg(not(windows))]
fn main() {
    eprintln!("This trial is for Windows.");
}

#[cfg(windows)]
fn main() -> windows::core::Result<()> {
    windows_trial::run()
}

#[cfg(windows)]
mod windows_trial {
    use std::{env, os::windows::io::AsRawHandle, process::Command, thread, time::Duration};

    use windows::{
        Win32::{
            Foundation::{DUPLICATE_SAME_ACCESS, DuplicateHandle, HANDLE},
            System::{
                JobObjects::{
                    AssignProcessToJobObject, CreateJobObjectW, JOBOBJECT_BASIC_ACCOUNTING_INFORMATION,
                    JobObjectBasicAccountingInformation, OpenJobObjectW, QueryInformationJobObject,
                    TerminateJobObject,
                },
                Threading::GetCurrentProcess,
            },
        },
        core::{HSTRING, Result},
    };

    const FIRST: &str = "first";
    /// `JOB_OBJECT_ALL_ACCESS` of winnt.h, which the crate leaves out.
    const EVERY_RIGHT: u32 = 0x1F_003F;

    pub fn run() -> Result<()> {
        let mut args = env::args().skip(1);
        if args.next().as_deref() == Some(FIRST) {
            return start_game(&args.next().unwrap_or_default());
        }
        let name = format!(r"Local\GameCore-trial-{}", std::process::id());
        let ended = Command::new(env::current_exe()?).args([FIRST, &name]).status()?;
        println!("first process: {ended}");
        thread::sleep(Duration::from_secs(1));

        // SAFETY: the name is a valid string for the whole call.
        let job = unsafe { OpenJobObjectW(EVERY_RIGHT, false, &HSTRING::from(name)) }?;
        println!("adopted, {} process alive", count(job)?);
        // SAFETY: `job` was just opened with every right.
        unsafe { TerminateJobObject(job, 137) }?;
        thread::sleep(Duration::from_millis(200));
        println!("ended, {} process alive", count(job)?);
        Ok(())
    }

    fn start_game(name: &str) -> Result<()> {
        // SAFETY: the name is a valid string for the whole call.
        let job = unsafe { CreateJobObjectW(None, &HSTRING::from(name)) }?;
        let game = Command::new("ping").args(["-n", "60", "127.0.0.1"]).spawn()?;
        let game = HANDLE(game.as_raw_handle());
        // SAFETY: both handles are open.
        unsafe { AssignProcessToJobObject(job, game) }?;
        // SAFETY: gives a constant, nothing to close.
        let this = unsafe { GetCurrentProcess() };
        let mut kept = HANDLE::default();
        // SAFETY: all three handles are open and `kept` lives through the call.
        unsafe { DuplicateHandle(this, job, game, &mut kept, 0, false, DUPLICATE_SAME_ACCESS) }
    }

    fn count(job: HANDLE) -> Result<u32> {
        let mut found = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
        let size = size_of_val(&found) as u32;
        // SAFETY: `found` is the structure this question fills, and its size is given.
        unsafe {
            QueryInformationJobObject(
                Some(job),
                JobObjectBasicAccountingInformation,
                (&raw mut found).cast(),
                size,
                None,
            )
        }?;
        Ok(found.ActiveProcesses)
    }
}
