//! Files from the internet, in https only, wherever a redirect leads.

use std::{
    fs::File,
    io::{Read, Write},
    path::Path,
    time::Duration,
};

use anyhow::{Context, Result, bail};
use sha2::{Digest, Sha256};
use ureq::{Agent, Body, http::Response};

use crate::{
    signature::to_hex,
    system::{Said, Say},
};

const CHUNK: usize = 256 * 1024;
const MB: u64 = 1_000_000;

fn open(url: &str, limit: Duration) -> Result<Response<Body>> {
    let agent: Agent = Agent::config_builder()
        .https_only(!cfg!(test))
        .user_agent("GameCore-setup")
        .timeout_connect(Some(Duration::from_secs(15)))
        // A server that sends nothing.
        .timeout_per_read(Some(Duration::from_secs(60)))
        .timeout_global(Some(limit))
        .build()
        .into();
    let mut asked = agent.get(url);
    if url.starts_with("https://api.github.com/") {
        asked = asked.header("Accept", "application/vnd.github+json");
    }
    asked.call().with_context(|| format!("cannot read {url}"))
}

pub fn text(url: &str, max_bytes: u64) -> Result<String> {
    let mut answer = open(url, Duration::from_secs(20))?;
    let body = answer.body_mut().with_config().limit(max_bytes).read_to_string();
    body.with_context(|| format!("cannot read {url}"))
}

/// Writes it at `path` and gives its SHA-256. A failed download leaves nothing.
pub fn to_file(url: &str, path: &Path, max_bytes: u64, say: Say) -> Result<String> {
    let written = copy(url, path, max_bytes, say);
    if written.is_err() {
        let _ = std::fs::remove_file(path);
    }
    written
}

fn copy(url: &str, path: &Path, max_bytes: u64, say: Say) -> Result<String> {
    let mut answer = open(url, Duration::from_secs(3600))?;
    let total = answer.body().content_length().unwrap_or(0);
    let mut file = File::create(path).with_context(|| path.display().to_string())?;
    let mut body = answer.body_mut().as_reader();
    let (mut hash, mut chunk) = (Sha256::new(), vec![0; CHUNK]);
    let (mut done, mut tenth) = (0_u64, 1);
    loop {
        let read = body.read(&mut chunk).with_context(|| format!("the download stopped ({url})"))?;
        let Some(bytes) = chunk.get(..read).filter(|bytes| !bytes.is_empty()) else { break };
        done += read as u64;
        if done > max_bytes {
            bail!("{url} is larger than {} MB", max_bytes / MB);
        }
        file.write_all(bytes).map_err(full_disk)?;
        hash.update(bytes);
        if total > 0 && done * 10 >= total * tenth {
            say(Said::Line(format!("Downloaded {} % ({} MB)", done * 100 / total, done / MB)));
            tenth = done * 10 / total + 1;
        }
    }
    file.sync_all().map_err(full_disk)?;
    Ok(to_hex(&hash.finalize()))
}

/// In words a player can act on.
pub fn full_disk(error: std::io::Error) -> anyhow::Error {
    if error.kind() == std::io::ErrorKind::StorageFull {
        return anyhow::anyhow!("the disk is full. Free some room, then try again");
    }
    error.into()
}

pub fn sha256(path: &Path) -> Result<String> {
    let mut file = File::open(path).with_context(|| path.display().to_string())?;
    let (mut hash, mut chunk) = (Sha256::new(), vec![0; CHUNK]);
    loop {
        let read = file.read(&mut chunk)?;
        let Some(bytes) = chunk.get(..read).filter(|bytes| !bytes.is_empty()) else { break };
        hash.update(bytes);
    }
    Ok(to_hex(&hash.finalize()))
}

#[cfg(test)]
pub(crate) mod tests {
    use std::{net::TcpListener, thread};

    use super::*;

    /// Serves these files on this PC until the tests end, and gives the address. Every other name is a 404.
    pub fn serve(files: Vec<(&'static str, Vec<u8>)>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        thread::spawn(move || {
            for client in listener.incoming() {
                let mut client = client.unwrap();
                let mut request = [0; 2048];
                let read = client.read(&mut request).unwrap_or(0);
                let request = String::from_utf8_lossy(&request[..read]).into_owned();
                let asked = request.split_whitespace().nth(1).unwrap_or("/").trim_start_matches('/');
                let (status, body) = match files.iter().find(|(name, _)| *name == asked) {
                    Some((_, body)) => ("200 OK", body.as_slice()),
                    None => ("404 Not Found", &b"no"[..]),
                };
                let head = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = client.write_all(head.as_bytes()).and_then(|()| client.write_all(body));
            }
        });
        address
    }

    #[test]
    fn a_file_comes_whole_with_its_sum_or_not_at_all() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("file");
        let base = serve(vec![("a", vec![7; 600_000])]);
        let sum = to_file(&format!("{base}/a"), &path, 1_000_000, &|_| {}).unwrap();
        assert_eq!((sum.clone(), std::fs::metadata(&path).unwrap().len()), (sha256(&path).unwrap(), 600_000));
        for (name, limit) in [("a", 1000), ("none", 1000)] {
            assert!(to_file(&format!("{base}/{name}"), &path, limit, &|_| {}).is_err());
            assert!(!path.exists(), "{name}");
        }
    }
}
