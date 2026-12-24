//! Four answers over HTTP, on a thread of its own.

use std::{
    io::{Read, Write},
    net::{Shutdown, TcpListener, TcpStream},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

use serde_json::json;

use super::Behaviour;

pub struct FakeServer {
    is_over: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl FakeServer {
    pub fn start(port: u16, version: String, behaviour: Behaviour) -> std::io::Result<Self> {
        // A program another test starts holds a copy of the former socket for an instant.
        let mut listener = TcpListener::bind(("127.0.0.1", port));
        for _ in 0..50 {
            if listener.is_ok() {
                break;
            }
            thread::sleep(Duration::from_millis(20));
            listener = TcpListener::bind(("127.0.0.1", port));
        }
        let listener = listener?;
        listener.set_nonblocking(true)?;
        let is_over = Arc::new(AtomicBool::new(false));
        let stop = is_over.clone();
        let thread = thread::spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((client, _)) => {
                        let _ = answer(client, &version, &behaviour);
                    }
                    Err(_) => thread::sleep(Duration::from_millis(2)),
                }
            }
        });
        Ok(Self { is_over, thread: Some(thread) })
    }
}

impl Drop for FakeServer {
    fn drop(&mut self) {
        self.is_over.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn answer(mut client: TcpStream, version: &String, pc: &Behaviour) -> std::io::Result<()> {
    client.set_nonblocking(false)?;
    client.set_read_timeout(Some(Duration::from_millis(500)))?;
    let mut request = [0; 2048];
    let read = client.read(&mut request)?;
    let request = String::from_utf8_lossy(request.get(..read).unwrap_or_default()).into_owned();
    let path = request.split_whitespace().nth(1).unwrap_or_default();
    let (status, body) = match path {
        "/api/ready" if !pc.sick.contains(version) => ("200 OK", json!({"ready": true})),
        "/api/ready" => ("503 Service Unavailable", json!({"ready": false})),
        "/api/games/session" => ("200 OK", pc.session.clone()),
        "/api/power/close-games" if !pc.is_former => ("200 OK", json!({"survivors": pc.survivors})),
        "/api/power/close" if pc.is_former && pc.survivors == json!([]) => ("200 OK", json!({"forced": 0})),
        "/api/power/close" if pc.is_former => ("500 Internal Server Error", json!({})),
        _ => ("404 Not Found", json!({})),
    };
    let body = body.to_string();
    write!(
        client,
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )?;
    // The body of the request may still be on its way: closing before it came would reset the connection, and
    // the answer with it.
    client.shutdown(Shutdown::Write)?;
    std::io::copy(&mut client, &mut std::io::sink()).map(drop)
}
