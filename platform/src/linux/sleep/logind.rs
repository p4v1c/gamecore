//! logind announces every sleep and every wake, whoever asked. A delay lock makes it wait for us.

use std::{
    future::poll_fn,
    pin::pin,
    sync::mpsc::{Receiver, SyncSender, sync_channel},
    thread,
    time::Duration,
};

use zbus::{Connection, MatchRule, MessageStream, OwnedFd, export::futures_core::Stream, message::Type};

use crate::{Error, Result, SleepHold, SystemEvent};

const LOGIND: &str = "org.freedesktop.login1";
const PATH: &str = "/org/freedesktop/login1";
const MANAGER: &str = "org.freedesktop.login1.Manager";
const LIMIT: Duration = Duration::from_secs(5);
/// The bus was started again, or logind was.
const TRY_AGAIN: Duration = Duration::from_secs(30);
const QUEUE: usize = 32;

/// On a thread of its own, until the receiver is dropped or the program ends, which gives the lock back.
pub fn follow() -> Result<Receiver<SystemEvent>> {
    let (sender, receiver) = sync_channel(QUEUE);
    let run = move || {
        let mut is_said = false;
        loop {
            let ended = zbus::block_on(async {
                let bus = zbus::connection::Builder::system().method_timeout(LIMIT).build().await?;
                listen(&bus, &sender).await
            });
            match ended {
                Ok(()) => return,
                Err(error) if !is_said => {
                    log::warn!("logind: a sleep or a wake will not be noticed: {error}");
                    is_said = true;
                }
                Err(_) => {}
            }
            thread::sleep(TRY_AGAIN);
        }
    };
    thread::Builder::new().name("sleep".to_owned()).spawn(run).map_err(Error::from)?;
    Ok(receiver)
}

/// `Ok`: nobody reads the events any more. The lock is held only while this listens: one that nobody stands
/// behind would delay every sleep for nothing.
async fn listen(bus: &Connection, events: &SyncSender<SystemEvent>) -> zbus::Result<()> {
    let rule = MatchRule::builder()
        .msg_type(Type::Signal)
        .sender(LOGIND)
        .path(PATH)
        .interface(MANAGER)
        .member("PrepareForSleep")
        .build()?;
    let mut signals = pin!(MessageStream::for_match_rule(rule, bus, None).await?);
    let mut lock = take_lock(bus).await;
    while let Some(signal) = poll_fn(|context| signals.as_mut().poll_next(context)).await {
        let event = if signal?.body().deserialize::<bool>()? {
            // Without a lock the games are closed all the same, as far as the PC lets us.
            SystemEvent::GoingToSleep(SleepHold::new(lock.take()))
        } else {
            if lock.is_none() {
                lock = take_lock(bus).await;
            }
            SystemEvent::Woke
        };
        if events.send(event).is_err() {
            return Ok(());
        }
    }
    Err(zbus::Error::Failure("the bus closed the connection".to_owned()))
}

async fn take_lock(bus: &Connection) -> Option<OwnedFd> {
    let body = ("sleep", "GameCore", "Closing games before sleep", "delay");
    let reply = bus.call_method(Some(LOGIND), PATH, Some(MANAGER), "Inhibit", &body).await;
    match reply.and_then(|reply| reply.body().deserialize::<OwnedFd>()) {
        Ok(lock) => Some(lock),
        Err(error) => {
            log::warn!("logind will not wait: a game may outlive a sleep GameCore did not ask: {error}");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{
        io::{BufRead, BufReader, PipeReader, Read, pipe},
        os::fd::OwnedFd as StdFd,
        process::{Child, Command, Stdio},
        sync::Mutex,
        sync::mpsc::{Sender, channel},
    };

    use super::*;

    const PATIENCE: Duration = Duration::from_secs(10);

    /// Gives, for each lock taken, the end of a pipe that closes with it.
    struct Logind(Mutex<Sender<(String, PipeReader)>>);

    #[zbus::interface(name = "org.freedesktop.login1.Manager")]
    impl Logind {
        fn inhibit(&self, what: &str, _who: &str, _why: &str, mode: &str) -> OwnedFd {
            let (reader, writer) = pipe().unwrap();
            self.0.lock().unwrap().send((format!("{what} {mode}"), reader)).unwrap();
            StdFd::from(writer).into()
        }
    }

    struct Bus {
        child: Child,
        address: String,
        _folder: tempfile::TempDir,
    }

    impl Bus {
        /// A bus of our own. `None`: this PC has no `dbus-daemon`.
        fn start() -> Option<Self> {
            let folder = tempfile::tempdir().unwrap();
            let mut child = Command::new("dbus-daemon")
                .args(["--session", "--nofork", "--print-address"])
                .arg(format!("--address=unix:dir={}", folder.path().display()))
                .stdout(Stdio::piped())
                .spawn()
                .ok()?;
            let mut address = String::new();
            BufReader::new(child.stdout.take().unwrap()).read_line(&mut address).unwrap();
            Some(Self { child, address: address.trim().to_owned(), _folder: folder })
        }

        fn connect(&self) -> zbus::connection::Builder<'static> {
            zbus::connection::Builder::address(self.address.as_str())
        }
    }

    impl Drop for Bus {
        fn drop(&mut self) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }

    // spec 08 R42
    #[test]
    fn a_sleep_waits_until_its_hold_is_dropped_and_the_next_one_too() {
        let Some(bus) = Bus::start() else {
            eprintln!("not run: no dbus-daemon on this PC");
            return;
        };
        let (locks, taken) = channel();
        let service = bus.connect().serve_at(PATH, Logind(Mutex::new(locks))).name(LOGIND).build();
        let service = zbus::block_on(service).unwrap();
        let (sender, events) = sync_channel(QUEUE);
        let client = bus.connect();
        let listener = thread::spawn(move || {
            zbus::block_on(async { listen(&client.build().await.unwrap(), &sender).await })
        });
        let announce = |is_start: bool| {
            let signal = service.emit_signal(None::<&str>, PATH, MANAGER, "PrepareForSleep", &is_start);
            zbus::block_on(signal).unwrap();
        };

        for _ in 0..2 {
            let (asked, mut lock) = taken.recv_timeout(PATIENCE).unwrap();
            assert_eq!(asked, "sleep delay");
            announce(true);
            let Ok(SystemEvent::GoingToSleep(hold)) = events.recv_timeout(PATIENCE) else {
                panic!("the sleep was not announced");
            };
            let (closed, is_closed) = channel();
            thread::spawn(move || {
                let _ = lock.read(&mut [0]);
                closed.send(()).unwrap();
            });
            assert!(is_closed.recv_timeout(Duration::from_millis(50)).is_err(), "the lock went too soon");
            drop(hold);
            is_closed.recv_timeout(PATIENCE).unwrap();
            announce(false);
            assert!(matches!(events.recv_timeout(PATIENCE), Ok(SystemEvent::Woke)));
        }

        // spec 08 R51
        drop(bus);
        let ended = listener.join().unwrap();
        assert!(ended.is_err(), "the end of the bus is an error, to be tried again");
    }
}
