//! The one place of this feature that reaches the internet. A fake PC never does.

use std::{fmt, path::Path, time::Duration};

use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};
use serde_json::Value;

use crate::{
    App,
    foundation::{
        download::{DownloadError, Fetch},
        url::Url,
    },
};

/// The largest picture, clip or paper taken.
pub const MEDIA_BYTES: u64 = 128 << 20;
/// The largest answer in words: the list of consoles has 4 MB, one of libretro's lists 3.
pub const PAGE_BYTES: u64 = 32 << 20;
/// For a whole page over a slow line. A server that sends nothing is given up much sooner.
const PAGE_LIMIT: Duration = Duration::from_secs(120);

/// A question that could not be asked. Says nothing about the game, so nothing is remembered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unreachable(pub String);

impl fmt::Display for Unreachable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// `None`: the source says there is none.
pub type Answer<T> = Result<Option<T>, Unreachable>;

/// Whom the servers see.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Caller {
    /// `GameCore/<version>`.
    GameCore,
    /// The name ScreenScraper, LaunchBox and Steam have always been asked under.
    Scraper,
}

const SCRAPER: &[(&str, &str)] = &[("user-agent", "gamescrape/2.0")];

/// One page, in memory. A server that is down, busy or closed to us says nothing about the game.
pub fn page(app: &App, url: &Url, caller: Caller) -> Answer<Vec<u8>> {
    match bytes(app, url, caller, PAGE_LIMIT, PAGE_BYTES) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(DownloadError::Status { code, .. }) if !is_transient(code) => Ok(None),
        Err(error) => Err(Unreachable(format!("{}: {error}", url.host()))),
    }
}

/// The same for an answer that must be there, and be JSON.
pub fn json(app: &App, url: &Url, caller: Caller) -> Result<Value, Unreachable> {
    let refuse = |why: &str| Unreachable(format!("{}: {why}", url.host()));
    let bytes = page(app, url, caller)?.ok_or_else(|| refuse("refused"))?;
    serde_json::from_slice(&bytes).map_err(|_| refuse("not an answer in JSON"))
}

pub fn is_transient(code: u16) -> bool {
    matches!(code, 403 | 408 | 425 | 429 | 500..)
}

pub fn bytes(
    app: &App,
    url: &Url,
    caller: Caller,
    limit: Duration,
    max_bytes: u64,
) -> Result<Vec<u8>, DownloadError> {
    #[cfg(any(test, feature = "fake"))]
    if app.machine.fake.is_some() {
        return app.media.web.answer(url);
    }
    app.http.bytes(&fetch(url, caller, limit, max_bytes))
}

/// A failure leaves no file. Stops when the server does.
pub fn to_file(
    app: &App,
    url: &Url,
    caller: Caller,
    limit: Duration,
    max_bytes: u64,
    path: &Path,
) -> Result<(), DownloadError> {
    #[cfg(any(test, feature = "fake"))]
    if app.machine.fake.is_some() {
        let bytes = app.media.web.answer(url)?;
        return platform::files::write_atomically(path, &bytes).map_err(DownloadError::Disk);
    }
    let goes_on = |_, _| !app.stopping.is_cancelled();
    app.http.to_file(&fetch(url, caller, limit, max_bytes), path, goes_on).map(|_| ())
}

fn fetch(url: &Url, caller: Caller, limit: Duration, max_bytes: u64) -> Fetch<'_> {
    let headers = if caller == Caller::Scraper { SCRAPER } else { &[] };
    Fetch { url, headers, limit, max_bytes, hosts: None }
}

const PLAIN: AsciiSet = NON_ALPHANUMERIC.remove(b'_').remove(b'.').remove(b'-').remove(b'~');
const PATH: AsciiSet = PLAIN.remove(b'/');
const ENCODED_PATH: AsciiSet = PATH.remove(b'%');

/// As one part of a path: `/` too is written `%2F`.
pub fn encoded(text: &str) -> String {
    utf8_percent_encode(text, &PLAIN).to_string()
}

/// As a path: its `/` stay.
pub fn encoded_path(path: &str) -> String {
    utf8_percent_encode(path, &PATH).to_string()
}

/// The same for a path that may be encoded already.
fn encoded_again(path: &str) -> String {
    utf8_percent_encode(path, &ENCODED_PATH).to_string()
}

/// `name=value` pairs as a form sends them.
pub fn query<'a>(pairs: impl IntoIterator<Item = (&'a str, &'a str)>) -> String {
    let form = |text: &str| encoded(text).replace("%20", "+");
    let pairs = pairs.into_iter().map(|(name, value)| format!("{}={}", form(name), form(value)));
    pairs.collect::<Vec<_>>().join("&")
}

/// An address handed over by a source, with raw blanks in its query, written as an address must be. The
/// pairs named in `without` are left out, `with` is added.
pub fn rewritten(address: &str, without: &[&str], with: &[(&str, &str)]) -> String {
    let address = address.trim();
    let Some((path, pairs)) = address.split_once('?') else { return address.to_owned() };
    let decoded = |text: &str| percent_decode_str(&text.replace('+', " ")).decode_utf8_lossy().into_owned();
    let pairs = pairs.split('&').filter(|pair| !pair.is_empty()).map(|pair| {
        let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
        (decoded(name), decoded(value))
    });
    let kept: Vec<(String, String)> =
        pairs.filter(|(name, _)| !without.contains(&name.to_lowercase().as_str())).collect();
    let pairs = kept.iter().map(|(name, value)| (name.as_str(), value.as_str()));
    let (scheme, rest) = path.split_once("://").unwrap_or(("https", path));
    let (host, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    format!("{scheme}://{host}{}?{}", encoded_again(path), query(pairs.chain(with.iter().copied())))
}

/// The internet of a fake PC: there is none, or the one a test tells.
#[cfg(any(test, feature = "fake"))]
#[derive(Default)]
pub struct Pretended {
    pages: std::sync::Mutex<Option<std::sync::Arc<Pages>>>,
    asked: std::sync::Mutex<Vec<(std::time::Instant, String)>>,
}

/// Gives the status and the body for an address. A status of 0: no connection.
#[cfg(any(test, feature = "fake"))]
type Pages = dyn Fn(&str) -> (u16, Vec<u8>) + Send + Sync;

#[cfg(any(test, feature = "fake"))]
impl Pretended {
    fn answer(&self, url: &Url) -> Result<Vec<u8>, DownloadError> {
        let locked = |_| DownloadError::Network("no network".into());
        self.asked.lock().map_err(|_| locked(()))?.push((std::time::Instant::now(), url.reveal().into()));
        // Not held while the page is made: two may be asked at once.
        let pages = self.pages.lock().map_err(|_| locked(()))?.clone();
        match pages.map(|pages| pages(url.reveal())) {
            Some((200, body)) => Ok(body),
            None | Some((0, _)) => Err(locked(())),
            Some((code, _)) => Err(DownloadError::Status { code, retry_after: None }),
        }
    }
}

#[cfg(test)]
impl Pretended {
    pub fn tell(&self, pages: impl Fn(&str) -> (u16, Vec<u8>) + Send + Sync + 'static) {
        *self.pages.lock().unwrap() = Some(std::sync::Arc::new(pages));
    }

    /// The addresses asked since the last call.
    pub fn asked(&self) -> Vec<String> {
        std::mem::take(&mut *self.asked.lock().unwrap()).into_iter().map(|(_, url)| url).collect()
    }

    pub fn times(&self) -> Vec<std::time::Instant> {
        self.asked.lock().unwrap().iter().map(|(at, _)| *at).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec 03 R16
    #[test]
    fn an_address_is_cleaned_and_loses_its_keys() {
        let raw = " https://neoclone.screenscraper.fr/api2/mediaJeu.php?devid=me&ssid=you&media=maps(Complete Map)&jeuid=3";
        let clean = rewritten(raw, &["devid", "ssid"], &[]);
        assert_eq!(
            clean,
            "https://neoclone.screenscraper.fr/api2/mediaJeu.php?media=maps%28Complete+Map%29&jeuid=3"
        );
        assert_eq!(rewritten(&clean, &[], &[("devid", "a b")]), format!("{clean}&devid=a+b"));
        assert_eq!(rewritten("https://x/a b%20c", &["devid"], &[]), "https://x/a b%20c");
        assert_eq!(rewritten("https://x/a b%20c?d", &[], &[]), "https://x/a%20b%20c?d=");
    }

    /// The two tests that count the requests running at once see nothing otherwise.
    #[test]
    fn the_pretended_internet_answers_two_at_once() {
        let web = Pretended::default();
        let both = std::sync::Barrier::new(2);
        web.tell(move |_| {
            both.wait();
            (404, vec![])
        });
        std::thread::scope(|scope| {
            for _ in 0..2 {
                scope.spawn(|| web.answer(&Url::new("https://x/a")).unwrap_err());
            }
        });
    }

    /// The largest list of libretro over a line of 50 KB a second.
    #[test]
    fn a_slow_line_brings_a_page() {
        assert!(PAGE_LIMIT.as_secs() * 50_000 >= 3 << 20);
    }

    #[test]
    fn a_name_of_a_picture_is_one_part_of_the_path() {
        assert_eq!(encoded("Mario & Luigi/é"), "Mario%20%26%20Luigi%2F%C3%A9");
        assert_eq!(encoded_path("a b/c-d.png"), "a%20b/c-d.png");
    }
}
