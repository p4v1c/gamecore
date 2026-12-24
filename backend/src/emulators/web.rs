//! The one place of this feature that reaches the internet. A fake PC never does.
//!
//! Only https, and only the host the pack names: a redirect to another one is refused, but for GitHub, which
//! keeps its files elsewhere.

use std::{
    fs::File,
    io::Read,
    path::Path,
    thread,
    time::{Duration, Instant},
};

use crate::{
    App,
    foundation::{
        Error,
        download::{DownloadError, Fetch},
        errors::Result,
        text::base_name,
        url::Url,
    },
};

/// Those of a release: its pages, its answers, its files.
const GITHUB: [&str; 4] =
    ["github.com", "api.github.com", "objects.githubusercontent.com", "release-assets.githubusercontent.com"];
const PAGE_LIMIT: Duration = Duration::from_secs(60);
const MAX_PAGE: u64 = 16 << 20;
/// 200 MB at the slowest rate that is not a stall.
const FILE_LIMIT: Duration = Duration::from_secs(2 * 3600);
const MAX_FILE: u64 = 4 << 30;
/// A transfer that brings less than this in that time has stalled.
const STALL: (Duration, u64) = (Duration::from_secs(30), 30 * 1024);
const WAITS: [Duration; 2] =
    if cfg!(test) { [Duration::ZERO; 2] } else { [Duration::from_secs(2), Duration::from_secs(5)] };

/// Neutral, as in the present editions: it names neither the project nor a person.
// ponytail: `Downloader` drops the headers when a server sends to another host, so GitHub's file host still
// sees `GameCore/<version>`; it needs a name per `Fetch` there.
const CALLER: (&str, &str) = ("user-agent", "emulator-installer/1.0");

/// The body of a page.
pub fn page(app: &App, address: &str) -> Result<Vec<u8>> {
    let url = Url::new(address);
    #[cfg(any(test, feature = "fake"))]
    if app.machine.fake.is_some() {
        return app.emulators.web.answer(&url).map_err(|error| failed(&url, &error));
    }
    let host = url.host();
    let hosts = hosts_of(&host);
    let accept = if host == "api.github.com" { "application/vnd.github+json" } else { "*/*" };
    let headers = [CALLER, ("accept", accept)];
    let fetch =
        Fetch { url: &url, headers: &headers, limit: PAGE_LIMIT, max_bytes: MAX_PAGE, hosts: Some(&hosts) };
    app.http.bytes(&fetch).map_err(|error| failed(&url, &error))
}

/// What a file must be.
#[derive(Debug, Clone, Copy, Default)]
pub struct Expected<'a> {
    /// In hexadecimal.
    pub sha256: Option<&'a str>,
    /// How it starts: the only check left when nobody publishes a checksum.
    pub magic: Option<&'a [u8]>,
}

/// Writes the file at `path`, or leaves none. A failure of the network is tried again, a wrong file never is.
pub fn download(
    app: &App,
    address: &str,
    path: &Path,
    expected: Expected<'_>,
    say: &mut dyn FnMut(&str),
) -> Result<()> {
    let url = Url::new(address);
    let name = path.file_name().map(|name| name.to_string_lossy()).unwrap_or_default();
    let mut waits = WAITS.iter();
    let hash = loop {
        match transfer(app, &url, path, &name, say) {
            Ok(hash) => break hash,
            Err(error) => {
                let is_over = app.stopping.is_cancelled() || !is_the_network(&error);
                let Some(wait) = waits.next().filter(|_| !is_over) else { return Err(failed(&url, &error)) };
                say(&format!("{}; trying again", failed(&url, &error).words()));
                thread::sleep(*wait);
            }
        }
    };
    let refusal = if expected.sha256.is_some_and(|sha256| !sha256.eq_ignore_ascii_case(&hex(&hash))) {
        "the download does not match its checksum".to_owned()
    } else if !expected.magic.is_none_or(|magic| starts_with(path, magic)) {
        format!("{} sent something else than {name}", url.host())
    } else {
        return Ok(());
    };
    std::fs::remove_file(path)?;
    Err(Error::conflict(refusal))
}

fn transfer(
    app: &App,
    url: &Url,
    path: &Path,
    name: &str,
    say: &mut dyn FnMut(&str),
) -> std::result::Result<[u8; 32], DownloadError> {
    let mut step = 0;
    let mut said = |done: u64, total: Option<u64>| {
        let Some(total) = total.filter(|total| *total > 0) else { return };
        if done * 10 >= total * step {
            let percent = done * 100 / total;
            say(&format!("downloading {name}: {percent} % ({} of {} MB)", done >> 20, total >> 20));
            step = done * 10 / total + 1;
        }
    };
    #[cfg(any(test, feature = "fake"))]
    if app.machine.fake.is_some() {
        let bytes = app.emulators.web.answer(url)?;
        said(bytes.len() as u64, Some(bytes.len() as u64));
        platform::files::write_atomically(path, &bytes).map_err(DownloadError::Disk)?;
        return Ok(<sha2::Sha256 as sha2::Digest>::digest(&bytes).into());
    }
    let hosts = url.host();
    let hosts = hosts_of(&hosts);
    let fetch =
        Fetch { url, headers: &[CALLER], limit: FILE_LIMIT, max_bytes: MAX_FILE, hosts: Some(&hosts) };
    let (mut since, mut before) = (Instant::now(), 0);
    app.http.to_file(&fetch, path, |done, total| {
        said(done, total);
        if since.elapsed() > STALL.0 {
            if done - before < STALL.1 {
                return false;
            }
            (since, before) = (Instant::now(), done);
        }
        !app.stopping.is_cancelled()
    })
}

fn hosts_of(host: &str) -> Vec<&str> {
    if GITHUB.contains(&host) { GITHUB.to_vec() } else { vec![host] }
}

/// Whether the same request may work in a moment.
fn is_the_network(error: &DownloadError) -> bool {
    match error {
        DownloadError::Status { code, .. } => *code >= 500,
        // Stopped by us: it had stalled.
        DownloadError::Network(_) | DownloadError::TimedOut | DownloadError::Stopped => true,
        _ => false,
    }
}

fn failed(url: &Url, error: &DownloadError) -> Error {
    let host = url.host();
    Error::conflict(match error {
        DownloadError::Status { code, .. } => {
            let path = url.reveal().split_once(&host).map_or("", |(_, path)| path);
            format!("{host} answered {code} for {path}")
        }
        DownloadError::Refused(to) => format!("{host} sends to another address, which is refused: {to}"),
        DownloadError::Stopped => format!("{host} stopped sending {}", base_name(url.reveal())),
        DownloadError::TooBig => format!("{host} sends more than allowed"),
        DownloadError::Disk(error) => format!("could not write {}: {error}", base_name(url.reveal())),
        DownloadError::Network(_) | DownloadError::TimedOut => {
            format!("could not reach {host}. Is this PC online? ({error})")
        }
    })
}

pub fn starts_with(path: &Path, magic: &[u8]) -> bool {
    let mut start = Vec::new();
    let read = File::open(path).and_then(|file| file.take(magic.len() as u64).read_to_end(&mut start));
    read.is_ok() && start == magic
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The internet of a fake PC: there is none, or the one a test tells.
#[cfg(any(test, feature = "fake"))]
#[derive(Default)]
pub struct Pretended {
    #[cfg(test)]
    pages: std::sync::Mutex<std::collections::HashMap<String, Vec<Page>>>,
    #[cfg(test)]
    asked: std::sync::Mutex<Vec<String>>,
}

/// `Err`: the status of the answer, 0 without a connection.
#[cfg(test)]
pub type Page = std::result::Result<Vec<u8>, u16>;

#[cfg(all(not(test), feature = "fake"))]
impl Pretended {
    #[allow(clippy::unused_self)]
    fn answer(&self, _url: &Url) -> std::result::Result<Vec<u8>, DownloadError> {
        Err(DownloadError::Network("an invented PC has no network".into()))
    }
}

#[cfg(test)]
impl Pretended {
    fn answer(&self, url: &Url) -> std::result::Result<Vec<u8>, DownloadError> {
        self.asked.lock().unwrap().push(url.reveal().into());
        let mut pages = self.pages.lock().unwrap();
        let answers = pages.get_mut(url.reveal()).filter(|answers| !answers.is_empty());
        let answer = answers.map(|list| if list.len() > 1 { list.remove(0) } else { list[0].clone() });
        match answer.unwrap_or(Err(0)) {
            Ok(body) => Ok(body),
            Err(0) => Err(DownloadError::Network("no network".into())),
            Err(code) => Err(DownloadError::Status { code, retry_after: None }),
        }
    }

    /// What an address answers, one after the other; the last one stays.
    pub fn tell(&self, address: &str, answers: Vec<Page>) {
        self.pages.lock().unwrap().insert(address.into(), answers);
    }

    /// The addresses asked since the last call.
    pub fn asked(&self) -> Vec<String> {
        std::mem::take(&mut *self.asked.lock().unwrap())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::server::testing::TestServer;

    const FILE: &str = "https://dl.example.org/emu.zip";

    fn fetched(answers: Vec<Page>, expected: Expected<'_>) -> (Result<Vec<u8>>, Vec<String>, usize) {
        let server = TestServer::start();
        server.app.emulators.web.tell(FILE, answers);
        let path = server.folder.path().join("emu.zip");
        let mut said = Vec::new();
        let done = download(&server.app, FILE, &path, expected, &mut |line| said.push(line.to_owned()));
        let body = done.map(|()| std::fs::read(&path).unwrap());
        assert_eq!(path.exists(), body.is_ok());
        (body, said, server.app.emulators.web.asked().len())
    }

    // spec 07 R30
    #[test]
    fn a_wrong_file_is_asked_for_once_and_leaves_nothing() {
        let sha256 = "a".repeat(64);
        for (expected, why) in [
            (Expected { sha256: Some(&sha256), magic: None }, "the download does not match its checksum"),
            (
                Expected { sha256: None, magic: Some(b"7z") },
                "dl.example.org sent something else than emu.zip",
            ),
        ] {
            let (body, _, asked) = fetched(vec![Ok(b"PK<html>".to_vec())], expected);
            assert_eq!((body.unwrap_err().words().as_str(), asked), (why, 1));
        }
        let own = hex(&<sha2::Sha256 as sha2::Digest>::digest(b"PK")).to_uppercase();
        let (body, said, _) =
            fetched(vec![Ok(b"PK".to_vec())], Expected { sha256: Some(&own), magic: Some(b"PK") });
        assert_eq!(body.unwrap(), b"PK");
        assert_eq!(said, ["downloading emu.zip: 100 % (0 of 0 MB)"]);
    }

    // spec 07 R32
    #[test]
    fn a_failure_of_the_network_is_tried_three_times() {
        let (body, said, asked) = fetched(vec![Err(0), Err(502), Ok(b"x".to_vec())], Expected::default());
        assert_eq!((body.unwrap(), asked), (b"x".to_vec(), 3));
        assert!(
            said[0].ends_with("; trying again")
                && said[1].starts_with("dl.example.org answered 502 for /emu.zip")
        );

        let (body, _, asked) = fetched(vec![Err(0)], Expected::default());
        assert_eq!(asked, 3);
        assert!(body.unwrap_err().words().starts_with("could not reach dl.example.org. Is this PC online?"));

        let (_, _, asked) = fetched(vec![Err(404)], Expected::default());
        assert_eq!(asked, 1);
    }

    // spec 07 R32
    #[test]
    fn only_github_may_lead_to_its_other_hosts() {
        assert!(hosts_of("github.com").contains(&"release-assets.githubusercontent.com"));
        assert_eq!(hosts_of("dl.example.org"), ["dl.example.org"]);
    }
}
