//! Being told to end: a sign-out, a shut-down. Once this listens, a signal never ends the program by itself, so
//! a second one cannot cut the closing short. Spec 11 R72.

use std::{
    sync::mpsc::{Receiver, RecvTimeoutError, channel},
    thread,
    time::Duration,
};

use anyhow::{Context, Result};
use tokio::signal::unix::{SignalKind, signal};

pub struct Signals(Receiver<()>);

impl Signals {
    pub fn listen() -> Result<Self> {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
        let kinds = [SignalKind::terminate(), SignalKind::interrupt(), SignalKind::hangup()];
        let [mut end, mut interrupt, mut hang_up] = {
            let _inside = runtime.enter();
            [signal(kinds[0])?, signal(kinds[1])?, signal(kinds[2])?]
        };
        let (sender, heard) = channel();
        thread::Builder::new()
            .name("signals".to_owned())
            .spawn(move || {
                runtime.block_on(async {
                    loop {
                        tokio::select! {
                            _ = end.recv() => {}
                            _ = interrupt.recv() => {}
                            _ = hang_up.recv() => {}
                        }
                        let _ = sender.send(());
                    }
                });
            })
            .context("the signals")?;
        Ok(Self(heard))
    }

    /// Waits this long. `true`: at once, the program is told to end.
    pub fn wait(&self, time: Duration) -> bool {
        !matches!(self.0.recv_timeout(time), Err(RecvTimeoutError::Timeout))
    }
}

#[cfg(test)]
mod tests {
    use rustix::process::{Signal, getpid, kill_process};

    use super::*;

    // spec 11 R72
    #[test]
    fn a_second_signal_does_not_end_the_program() {
        let signals = Signals::listen().unwrap();
        assert!(!signals.wait(Duration::from_millis(1)));
        for signal in [Signal::HUP, Signal::TERM, Signal::TERM] {
            kill_process(getpid(), signal).unwrap();
            assert!(signals.wait(Duration::from_secs(10)));
        }
    }
}
