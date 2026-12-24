//! The real server and the real interface.

use std::{
    os::windows::process::CommandExt,
    process::Stdio,
    time::{Duration, Instant},
};

use anyhow::{Context, Result};
use platform::{EnvChange, Launch, SESSION_VARIABLE};

use super::{
    environment::Environment,
    logs,
    shell::SHELL_MUTEX,
    supervisor::{Part, Program, Supervisor},
};
use crate::{
    command::command,
    server::{Health, Server, wait},
    windows::{
        steps::caddy,
        win32::{processes::Child, screen, services, signals},
    },
};

/// A console that is never shown: what the server runs takes it, instead of a window of its own over the TV.
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const SHELL_LIMIT: Duration = Duration::from_secs(10);
const WEB_ACCESS_TRIES: u32 = 5;
const WEB_ACCESS_EVERY: Duration = Duration::from_secs(30);

windows::core::link!("kernel32.dll" "system" fn GetTickCount64() -> u64);

struct Started {
    child: Child,
    pid: u32,
}

impl Program for Started {
    fn exit_code(&self) -> Option<u32> {
        self.child.exit_code()
    }

    fn end(&self) {
        self.child.end();
    }

    fn pid(&self) -> u32 {
        self.pid
    }
}

fn started(pid: u32) -> Result<Box<dyn Program>> {
    let child = Child::open(pid).context("it ended at once")?;
    Ok(Box::new(Started { child, pid }))
}

/// Out of any job: the games it starts have their own, and outlive it.
fn server(environment: &Environment) -> Result<Box<dyn Program>> {
    let log = logs::open(&environment.logs().join("backend-console.log"))?;
    let mut command = command(&environment.program(r"bin\gamecore.exe"))?;
    command.envs(environment.server()).current_dir(&environment.root);
    command.stdin(Stdio::null()).stdout(log.try_clone()?).stderr(log).creation_flags(CREATE_NO_WINDOW);
    let child = command.spawn().context("the server")?;
    started(child.id())
}

/// With the player's rights and no more: it shows pages of the internet.
fn interface(environment: &Environment) -> Result<Box<dyn Program>> {
    // Those rights are borrowed from the console's shell, which Windows starts at the same moment as this.
    wait(SHELL_LIMIT, || signals::is_held(SHELL_MUTEX) || screen::has_taskbar());
    let mut name = [0_u8; 16];
    getrandom::fill(&mut name).map_err(|error| anyhow::anyhow!("no random number: {error}"))?;
    let name = format!(r"Local\GameCore-{:032x}", u128::from_ne_bytes(name));
    let mut set = vec![(SESSION_VARIABLE.into(), name.into())];
    set.extend(environment.interface().into_iter().map(|(name, value)| (name.into(), value.into())));
    let launch = Launch {
        program: environment.program(r"shell\GameCore.exe"),
        args: vec![],
        env: EnvChange { set, remove: vec![] },
        folder: Some(environment.root.clone()),
        log: Some(logs::open(&environment.logs().join("interface-console.log"))?),
        as_user: true,
        held_script: None,
    };
    let tree = platform::real().processes.spawn(launch).map_err(|error| anyhow::anyhow!("{error:?}"))?;
    started(tree.saved().pid.context("it ended at once")?)
}

pub fn supervisor(environment: &Environment) -> Supervisor<'_> {
    let asked = Server::new(environment.port);
    Supervisor::new(
        Instant::now(),
        Box::new(|part| match part {
            Part::Server => server(environment),
            Part::Interface => interface(environment),
        }),
        Box::new(move || asked.health() == Health::Ready),
    )
}

pub fn since_the_start_of_the_pc() -> String {
    // SAFETY: a plain call.
    let up = Duration::from_millis(unsafe { GetTickCount64() });
    format!("{:.1} s after the start of the PC", up.as_secs_f64())
}

/// One line in the log: where the time of a start goes.
pub fn log_when_ready(port: u16) {
    std::thread::spawn(move || {
        let (begun, server) = (Instant::now(), Server::new(port));
        if wait(Duration::from_secs(180), || server.health() == Health::Ready) {
            let took = begun.elapsed().as_secs_f64();
            log::info!("the server is ready after {took:.1} s, {}", since_the_start_of_the_pc());
        }
    });
}

/// At the start of the PC a service has some 40 s to answer, once: with a busy disk Windows gave up on Caddy, and
/// the phones had no web access until the next start.
pub fn keep_web_access() {
    std::thread::spawn(|| {
        keep(
            WEB_ACCESS_TRIES,
            || std::thread::sleep(WEB_ACCESS_EVERY),
            || {
                if services::is_running(caddy::SERVICE)? {
                    return Ok(true);
                }
                let is_started = services::start(caddy::SERVICE)?;
                if is_started {
                    log::info!("the web access was down: started");
                }
                Ok(is_started)
            },
        );
    });
}

/// `start` says `false` for a service that is absent or switched off: that is the owner's choice.
fn keep(tries: u32, pause: impl Fn(), mut start: impl FnMut() -> Result<bool>) {
    for _ in 0..tries {
        pause();
        match start() {
            Ok(true) => {}
            Ok(false) => return,
            Err(error) => log::warn!("the web access: {error:#}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    // spec 11 R63
    #[test]
    fn a_web_access_windows_gave_up_on_is_started_and_a_declined_one_is_not() {
        let asked = Cell::new(0);
        keep(
            5,
            || {},
            || {
                asked.set(asked.get() + 1);
                if asked.get() < 3 { anyhow::bail!("too busy") } else { Ok(true) }
            },
        );
        assert_eq!(asked.get(), 5);
        asked.set(0);
        keep(
            5,
            || {},
            || {
                asked.set(asked.get() + 1);
                Ok(false)
            },
        );
        assert_eq!(asked.get(), 1);
    }
}
