//! What the server and the program that started it say to each other: systemd on Linux, `gamecore-session`
//! on Windows, which asks `/api/ready` and needs no message.

use std::io;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Notice {
    /// The port is open.
    Ready,
    /// Still working. Silent for longer than its limit, the server is started again.
    Alive,
    Stopping,
}

/// Does nothing when nobody asked to be told.
pub fn tell(notice: Notice) {
    #[cfg(target_os = "linux")]
    if let Some(socket) = std::env::var_os("NOTIFY_SOCKET")
        && let Err(error) = send(&socket, notice)
    {
        log::warn!("systemd was not told {notice:?}: {error}");
    }
    #[cfg(windows)]
    let _ = notice;
}

#[cfg(target_os = "linux")]
fn send(socket: &std::ffi::OsStr, notice: Notice) -> io::Result<()> {
    use std::os::{
        linux::net::SocketAddrExt,
        unix::{
            ffi::OsStrExt,
            net::{SocketAddr, UnixDatagram},
        },
    };
    // `@name`: a socket without a file.
    let address = match socket.as_bytes().strip_prefix(b"@") {
        Some(name) => SocketAddr::from_abstract_name(name)?,
        None => SocketAddr::from_pathname(socket)?,
    };
    let text: &[u8] = match notice {
        Notice::Ready => b"READY=1",
        Notice::Alive => b"WATCHDOG=1",
        Notice::Stopping => b"STOPPING=1",
    };
    UnixDatagram::unbound()?.send_to_addr(text, &address).map(|_| ())
}

/// Ends when the system, or a person in a terminal, asks the server to stop.
pub async fn stop_requested() -> io::Result<()> {
    #[cfg(target_os = "linux")]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let mut stop = signal(SignalKind::terminate())?;
        tokio::select! {
            _ = stop.recv() => Ok(()),
            asked = tokio::signal::ctrl_c() => asked,
        }
    }
    #[cfg(windows)]
    {
        use tokio::signal::windows;
        let (mut close, mut end) = (windows::ctrl_close()?, windows::ctrl_shutdown()?);
        let mut stop = windows::ctrl_break()?;
        tokio::select! {
            _ = close.recv() => Ok(()),
            _ = end.recv() => Ok(()),
            _ = stop.recv() => Ok(()),
            asked = tokio::signal::ctrl_c() => asked,
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use std::os::unix::net::UnixDatagram;

    use super::*;

    #[test]
    fn systemd_hears_that_the_port_is_open() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("notify");
        let systemd = UnixDatagram::bind(&path).unwrap();
        send(path.as_os_str(), Notice::Ready).unwrap();
        let mut heard = [0; 32];
        let size = systemd.recv(&mut heard).unwrap();
        assert_eq!(&heard[..size], b"READY=1");
    }
}
