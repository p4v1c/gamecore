//! Lines of text over a loopback connection: Electron has no stdin on Windows.
//!
//! The port is open to every program of the PC, and to the requests of a web page. Only the program that was
//! started knows the token, which is its first line.

use std::{io, time::Duration};

use subtle::ConstantTimeEq;
use tokio::{
    net::{
        TcpListener, TcpStream,
        tcp::{OwnedReadHalf, OwnedWriteHalf},
    },
    task::JoinSet,
    time::{sleep, timeout},
};

/// For whoever calls to say who it is.
const HELLO: Duration = Duration::from_secs(5);
/// Callers heard at once: a program that keeps calling must not fill the memory.
const MOST_CALLERS: usize = 16;
/// Its own lines are a few words.
const LONGEST: usize = 4096;
/// The system refused a connection, for want of room: not asked again at once.
const PAUSE: Duration = Duration::from_millis(100);

pub struct Lines {
    half: OwnedReadHalf,
    held: Vec<u8>,
}

impl Lines {
    /// `None`: the line is cut, or what comes is not lines.
    pub async fn next(&mut self) -> Option<String> {
        loop {
            if let Some(end) = self.held.iter().position(|byte| *byte == b'\n') {
                let line: Vec<u8> = self.held.drain(..=end).collect();
                return Some(String::from_utf8_lossy(&line).trim().to_owned());
            }
            if self.held.len() > LONGEST {
                return None;
            }
            self.half.readable().await.ok()?;
            let mut part = [0; 512];
            match self.half.try_read(&mut part) {
                Ok(0) => return None,
                Ok(size) => self.held.extend_from_slice(part.get(..size)?),
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
                Err(_) => return None,
            }
        }
    }
}

pub async fn say(half: &OwnedWriteHalf, word: &str) -> io::Result<()> {
    let text = format!("{word}\n");
    let mut left = text.as_bytes();
    while !left.is_empty() {
        half.writable().await?;
        match half.try_write(left) {
            Ok(size) => left = left.get(size..).unwrap_or_default(),
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

/// Waits for the one who knows the token. Everybody else is hung up on. The port is closed on return.
pub async fn wait_for(listener: TcpListener, token: String) -> (Lines, OwnedWriteHalf) {
    let mut callers = JoinSet::new();
    loop {
        tokio::select! {
            called = listener.accept(), if callers.len() < MOST_CALLERS => match called {
                Ok((stream, _)) => drop(callers.spawn(greet(stream, token.clone()))),
                Err(_) => sleep(PAUSE).await,
            },
            Some(greeted) = callers.join_next() => {
                if let Ok(Some(link)) = greeted {
                    return link;
                }
            }
        }
    }
}

async fn greet(stream: TcpStream, token: String) -> Option<(Lines, OwnedWriteHalf)> {
    let (read, write) = stream.into_split();
    let mut lines = Lines { half: read, held: Vec::new() };
    let said = timeout(HELLO, lines.next()).await.ok()??;
    bool::from(said.as_bytes().ct_eq(token.as_bytes())).then_some((lines, write))
}
