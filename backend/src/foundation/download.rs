//! Fetches from the internet, with a limit on time, on size and on the hosts it may be led to.
//!
//! Every call blocks: call it by `Workers::run_slow`.

use std::{
    fmt,
    fs::File,
    io::{self, Read, Write},
    path::Path,
    time::{Duration, Instant},
};

use sha2::{Digest, Sha256};
use ureq::{Agent, Body, http::Response};

use super::url::Url;

const CONNECT: Duration = Duration::from_secs(15);
/// A server that sends nothing for this long is given up.
const SILENCE: Duration = Duration::from_secs(30);
/// As browsers allow.
const REDIRECTS: usize = 10;
const CHUNK: usize = 64 * 1024;

/// What to fetch.
#[derive(Debug, Clone)]
pub struct Fetch<'a> {
    pub url: &'a Url,
    pub headers: &'a [(&'a str, &'a str)],
    /// For the whole exchange.
    pub limit: Duration,
    /// Refused above this, whatever the server announced.
    pub max_bytes: u64,
    /// Hosts it may be led to by a redirect, all in https. `None`: any, but never from https to http.
    pub hosts: Option<&'a [&'a str]>,
}

#[derive(Debug)]
pub enum DownloadError {
    /// The server's own answer: 403, 404, 429.
    Status {
        code: u16,
        retry_after: Option<Duration>,
    },
    /// Led to a host nobody asked for.
    Refused(String),
    TooBig,
    TimedOut,
    /// Stopped by the caller.
    Stopped,
    Network(String),
    Disk(io::Error),
}

impl fmt::Display for DownloadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Status { code, .. } => write!(f, "the server answered {code}"),
            Self::Refused(host) => write!(f, "led to {host}, which is not allowed"),
            Self::TooBig => f.write_str("the file is larger than allowed"),
            Self::TimedOut => f.write_str("the server did not answer in time"),
            Self::Stopped => f.write_str("stopped"),
            Self::Network(cause) => f.write_str(cause),
            Self::Disk(cause) => write!(f, "could not be written: {cause}"),
        }
    }
}

impl std::error::Error for DownloadError {}

pub type Result<T> = std::result::Result<T, DownloadError>;

/// Connections are kept and used again.
pub struct Downloader {
    agent: Agent,
}

impl Downloader {
    pub fn new(version: &str) -> Self {
        let config = Agent::config_builder()
            .user_agent(format!("GameCore/{version}"))
            .http_status_as_error(false)
            // Followed here, where each host is checked.
            .max_redirects(0)
            .max_redirects_will_error(false)
            .timeout_connect(Some(CONNECT))
            .timeout_per_read(Some(SILENCE))
            .build();
        Self { agent: config.new_agent() }
    }

    /// The body, in memory.
    pub fn bytes(&self, fetch: &Fetch<'_>) -> Result<Vec<u8>> {
        let mut bytes = Vec::new();
        self.copy(fetch, &mut bytes, |_, _| true)?;
        Ok(bytes)
    }

    /// Writes the body at `path` and gives its SHA-256. A failed download leaves no file.
    ///
    /// `progress` gets the bytes so far and the announced total; answering `false` stops.
    pub fn to_file(
        &self,
        fetch: &Fetch<'_>,
        path: &Path,
        progress: impl FnMut(u64, Option<u64>) -> bool,
    ) -> Result<[u8; 32]> {
        let mut out = Hashed { file: File::create(path).map_err(DownloadError::Disk)?, hash: Sha256::new() };
        let written = self
            .copy(fetch, &mut out, progress)
            .and_then(|()| out.file.sync_all().map_err(DownloadError::Disk));
        let hash = out.hash.finalize().into();
        drop(out.file);
        if written.is_err() {
            let _ = std::fs::remove_file(path);
        }
        written.map(|()| hash)
    }

    fn copy(
        &self,
        fetch: &Fetch<'_>,
        out: &mut impl Write,
        mut progress: impl FnMut(u64, Option<u64>) -> bool,
    ) -> Result<()> {
        let end = Instant::now() + fetch.limit;
        let mut answer = self.open(fetch, end)?;
        let total = answer.body().content_length();
        if total.is_some_and(|total| total > fetch.max_bytes) {
            return Err(DownloadError::TooBig);
        }
        let mut body = answer.body_mut().as_reader();
        let mut chunk = vec![0; CHUNK];
        let mut done = 0;
        loop {
            let read = body.read(&mut chunk).map_err(|error| from_read(&error))?;
            let Some(bytes) = chunk.get(..read).filter(|bytes| !bytes.is_empty()) else {
                return Ok(());
            };
            done += read as u64;
            if done > fetch.max_bytes {
                return Err(DownloadError::TooBig);
            }
            if Instant::now() > end {
                return Err(DownloadError::TimedOut);
            }
            out.write_all(bytes).map_err(DownloadError::Disk)?;
            if !progress(done, total) {
                return Err(DownloadError::Stopped);
            }
        }
    }

    /// Follows redirects until an answer.
    fn open(&self, fetch: &Fetch<'_>, end: Instant) -> Result<Response<Body>> {
        let mut url = fetch.url.clone();
        for _ in 0..=REDIRECTS {
            let is_allowed = fetch.hosts.is_none_or(|hosts| url.is_https() && hosts.contains(&&*url.host()));
            if !is_allowed || (fetch.url.is_https() && !url.is_https()) {
                return Err(DownloadError::Refused(url.host()));
            }
            let mut request = self.agent.get(url.reveal());
            // A key is for the host it was given for. The name of who asks is no secret.
            let is_same_host = url.host() == fetch.url.host();
            for (name, value) in fetch.headers {
                if is_same_host || name.eq_ignore_ascii_case("user-agent") {
                    request = request.header(*name, *value);
                }
            }
            let left = end.saturating_duration_since(Instant::now());
            let answer = request.config().timeout_global(Some(left)).build().call().map_err(from_network)?;
            let header = |name: &str| answer.headers().get(name).and_then(|value| value.to_str().ok());
            match answer.status().as_u16() {
                200 => return Ok(answer),
                301 | 302 | 303 | 307 | 308 => match header("location") {
                    Some(location) => url = url.join(location),
                    None => return Err(DownloadError::Network("a redirect without an address".into())),
                },
                code => {
                    let retry_after = header("retry-after").and_then(|seconds| seconds.trim().parse().ok());
                    return Err(DownloadError::Status {
                        code,
                        retry_after: retry_after.map(Duration::from_secs),
                    });
                }
            }
        }
        Err(DownloadError::Network("too many redirects".into()))
    }
}

/// Never the address: it may hold a key.
fn from_network(error: ureq::Error) -> DownloadError {
    match error {
        ureq::Error::Timeout(_) => DownloadError::TimedOut,
        ureq::Error::BadUri(_) => DownloadError::Network("not a valid address".into()),
        error => DownloadError::Network(error.to_string()),
    }
}

fn from_read(error: &io::Error) -> DownloadError {
    let is_timeout = matches!(
        error.get_ref().and_then(|inner| inner.downcast_ref::<ureq::Error>()),
        Some(ureq::Error::Timeout(_))
    );
    if is_timeout || error.kind() == io::ErrorKind::TimedOut {
        return DownloadError::TimedOut;
    }
    DownloadError::Network(error.to_string())
}

struct Hashed {
    file: File,
    hash: Sha256,
}

impl Write for Hashed {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let written = self.file.write(bytes)?;
        self.hash.update(bytes.get(..written).unwrap_or_default());
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

#[cfg(test)]
mod tests {
    use std::{
        io::{BufRead, BufReader},
        net::TcpListener,
        thread,
    };

    use super::*;

    const LIMIT: Duration = Duration::from_secs(5);

    /// Answers each connection with the next text, and gives what was asked.
    fn server(answers: Vec<String>) -> (Url, thread::JoinHandle<Vec<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = Url::new(format!("http://{}/file", listener.local_addr().unwrap()));
        let asked = thread::spawn(move || {
            let mut asked = Vec::new();
            for answer in answers {
                let (mut client, _) = listener.accept().unwrap();
                let lines = BufReader::new(client.try_clone().unwrap()).lines().map_while(|line| line.ok());
                asked.push(lines.take_while(|line| !line.is_empty()).collect::<Vec<_>>().join("\n"));
                let _ = client.write_all(answer.as_bytes());
            }
            asked
        });
        (url, asked)
    }

    fn answer(head: &str, body: &str) -> String {
        format!("HTTP/1.1 {head}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())
    }

    fn fetch(url: &Url) -> Fetch<'_> {
        Fetch { url, headers: &[], limit: LIMIT, max_bytes: 1000, hosts: None }
    }

    #[test]
    fn a_file_is_written_with_its_hash() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("file");
        let (url, _server) = server(vec![answer("200 OK", "abc")]);
        let mut seen = Vec::new();
        let hash = Downloader::new("v1")
            .to_file(&fetch(&url), &path, |done, total| {
                seen.push((done, total));
                true
            })
            .unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"abc");
        assert_eq!(hash, <[u8; 32]>::from(Sha256::digest("abc")));
        assert_eq!(seen, [(3, Some(3))]);
    }

    #[test]
    fn a_body_over_the_limit_is_refused_even_unannounced() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("file");
        let body = "x".repeat(2000);
        let unannounced = format!("HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n{body}");
        for text in [answer("200 OK", &body), unannounced] {
            let (url, _server) = server(vec![text]);
            let failed = Downloader::new("v1").to_file(&fetch(&url), &path, |_, _| true);
            assert!(matches!(failed, Err(DownloadError::TooBig)), "{failed:?}");
            assert!(!path.exists());
        }
    }

    #[test]
    fn a_body_cut_short_is_no_success() {
        let (url, _server) =
            server(vec!["HTTP/1.1 200 OK\r\nContent-Length: 10\r\nConnection: close\r\n\r\nabc".into()]);
        assert!(Downloader::new("v1").bytes(&fetch(&url)).is_err());
    }

    #[test]
    fn the_answer_of_the_server_is_told() {
        let (url, _server) = server(vec![answer("429 Too Many\r\nRetry-After: 7", "")]);
        let Err(DownloadError::Status { code, retry_after }) = Downloader::new("v1").bytes(&fetch(&url))
        else {
            panic!("an error is expected");
        };
        assert_eq!((code, retry_after), (429, Some(Duration::from_secs(7))));
    }

    #[test]
    fn a_redirect_is_followed_and_keeps_the_key_for_its_host() {
        let (second, second_asked) = server(vec![answer("200 OK", "abc")]);
        // The same machine under another name, so another host.
        let moved = second.reveal().replace("127.0.0.1", "localhost");
        let (first, first_asked) = server(vec![answer(&format!("302 Found\r\nLocation: {moved}"), "")]);
        let fetch = Fetch { headers: &[("X-Key", "secret"), ("user-agent", "tool/1.0")], ..fetch(&first) };
        assert_eq!(Downloader::new("v1").bytes(&fetch).unwrap(), b"abc");
        assert!(first_asked.join().unwrap()[0].to_lowercase().contains("x-key"));
        let second_asked = second_asked.join().unwrap()[0].to_lowercase();
        assert!(!second_asked.contains("x-key") && second_asked.contains("tool/1.0"), "{second_asked}");
    }

    #[test]
    fn a_host_nobody_named_is_not_asked() {
        let url = Url::new("https://evil.example/file");
        let fetch = Fetch { hosts: Some(&["github.com"]), ..fetch(&url) };
        assert!(matches!(Downloader::new("v1").bytes(&fetch), Err(DownloadError::Refused(_))));
    }
}
