//! One request at a time, 1.2 s apart, for the whole program: the developer id is the same for every
//! GameCore in the world, and it is what gets banned.

use std::{
    path::Path,
    sync::{Mutex, MutexGuard, PoisonError},
    thread,
    time::{Duration, Instant, SystemTime},
};

use serde_json::Value;

use crate::{
    App,
    foundation::{download::DownloadError, url::Url},
    media::{
        manifest::{at, text_of},
        web::{self, Answer, Caller, Unreachable},
    },
};

const API: &str = "https://api.screenscraper.fr/api2/";
/// They ask for a second. Do not change.
const PACE: Duration = Duration::from_millis(1200);
const TRIES: u32 = 3;
const LIMIT: Duration = Duration::from_secs(60);
const MEDIA_LIMIT: Duration = Duration::from_secs(300);
/// Quota used up, or sign-in refused: no request leaves for this long.
const CLOSED: Duration = Duration::from_secs(3600);
const KEYS: [&str; 4] = ["devid", "devpassword", "ssid", "sspassword"];
/// In the words of the server, which speaks French to everybody. They come with a status of 200.
const FATAL: [&str; 5] = [
    "api totalement ferm",
    "quota de scrape est",
    "erreur de login",
    "blacklist",
    "closed for non-registered",
];

#[derive(Default)]
pub struct Client {
    turn: Mutex<Turn>,
    #[cfg(test)]
    pub is_hurried: std::sync::atomic::AtomicBool,
}

#[derive(Default)]
struct Turn {
    last: Option<Instant>,
    /// By the clock: a console sleeps more often than it restarts.
    closed_at: Option<SystemTime>,
}

impl Client {
    fn pause(&self, time: Duration) {
        #[cfg(test)]
        if self.is_hurried.load(std::sync::atomic::Ordering::Relaxed) {
            return;
        }
        thread::sleep(time);
    }

    /// Waits for its turn. The next request leaves once the answer is dropped. `None`: closed for the hour,
    /// said at once.
    fn turn(&self) -> Option<MutexGuard<'_, Turn>> {
        let mut turn = self.turn.lock().unwrap_or_else(PoisonError::into_inner);
        if turn.is_closed() {
            return None;
        }
        self.keep_pace(&mut turn);
        Some(turn)
    }

    fn keep_pace(&self, turn: &mut Turn) {
        let left = turn.last.map_or(Duration::ZERO, |last| PACE.saturating_sub(last.elapsed()));
        if !left.is_zero() {
            self.pause(left);
        }
        turn.last = Some(Instant::now());
    }
}

impl Turn {
    /// A clock set back does not close it for longer.
    fn is_closed(&self) -> bool {
        let since = self.closed_at.map(|at| SystemTime::now().duration_since(at));
        matches!(since, Some(Ok(since)) if since < CLOSED)
    }
}

pub fn is_configured(app: &App) -> bool {
    !app.config.screenscraper_dev_id.is_empty() && !app.config.screenscraper_dev_password.is_empty()
}

fn keys(app: &App) -> Vec<(&'static str, &str)> {
    let config = &app.config;
    let mut keys = vec![
        ("devid", config.screenscraper_dev_id.reveal()),
        ("devpassword", config.screenscraper_dev_password.reveal()),
    ];
    if !config.screenscraper_user.is_empty() {
        keys.push(("ssid", config.screenscraper_user.reveal()));
        keys.push(("sspassword", config.screenscraper_password.reveal()));
    }
    keys
}

/// The address as it may be written on the disk.
pub fn without_keys(address: &str) -> String {
    web::rewritten(address, &KEYS, &[])
}

/// The address of a manifest, ready to be opened. A manifest is a file: only their own hosts get the keys.
fn with_keys(app: &App, address: &str) -> Url {
    let url = Url::new(address);
    let host = url.host();
    let is_theirs = host == "screenscraper.fr" || host.ends_with(".screenscraper.fr");
    if !(is_theirs && url.is_https() && is_configured(app)) {
        return url;
    }
    let address = if address.contains('?') { address.to_owned() } else { format!("{address}?") };
    Url::new(web::rewritten(&address, &KEYS, &keys(app)))
}

/// One file, at the same pace as the questions.
pub fn download(app: &App, address: &str, path: &Path) -> Result<(), DownloadError> {
    let closed = || DownloadError::Network("ScreenScraper is closed for the hour".into());
    let mut turn = app.media.screenscraper.turn().ok_or_else(closed)?;
    let url = with_keys(app, address);
    let done = web::to_file(app, &url, Caller::Scraper, MEDIA_LIMIT, web::MEDIA_BYTES, path);
    if let Err(DownloadError::Status { code, .. }) = done
        && closes(code)
        // Only about this file.
        && code != 403
    {
        turn.closed_at = Some(SystemTime::now());
    }
    done
}

/// Sign-in refused, program refused, quota used up. 401 closes for members first: only this request.
fn closes(code: u16) -> bool {
    matches!(code, 403 | 423 | 426 | 430 | 431)
}

/// What to do with one answer.
enum Reply {
    Found(Value),
    NotFound,
    Closed(String),
    /// Ask again after this long.
    Again(String, Duration),
}

/// `None`: the server says it does not know this game.
pub fn call(app: &App, endpoint: &str, fields: &[(&str, &str)]) -> Answer<Value> {
    let client = &app.media.screenscraper;
    let closed = || Unreachable("quota used up or sign-in refused less than an hour ago".into());
    let mut turn = client.turn().ok_or_else(closed)?;
    let fixed = [("softname", "gamecore"), ("output", "json")];
    let pairs = keys(app).into_iter().chain(fixed).chain(fields.iter().copied());
    let url = Url::new(format!("{API}{endpoint}?{}", web::query(pairs)));
    let mut last = String::new();
    for attempt in 1..=TRIES {
        if attempt > 1 {
            client.keep_pace(&mut turn);
        }
        let answer = web::bytes(app, &url, Caller::Scraper, LIMIT, web::PAGE_BYTES);
        match understood(answer, attempt) {
            Reply::Found(answer) => {
                if has_nothing_left(&answer) {
                    turn.closed_at = Some(SystemTime::now());
                }
                return Ok(Some(answer));
            }
            Reply::NotFound => return Ok(None),
            Reply::Closed(why) => {
                if why != "HTTP 401" {
                    turn.closed_at = Some(SystemTime::now());
                }
                return Err(Unreachable(without_secrets(app, &why)));
            }
            Reply::Again(why, wait) => {
                last = why;
                if attempt < TRIES {
                    client.pause(wait);
                }
            }
        }
    }
    Err(Unreachable(without_secrets(app, &last)))
}

/// The first words are read before any JSON: a refusal is a sentence, with a status of 200.
fn understood(answer: Result<Vec<u8>, DownloadError>, attempt: u32) -> Reply {
    let slowly = Duration::from_secs(2) * attempt;
    let bytes = match answer {
        Ok(bytes) => bytes,
        Err(DownloadError::Status { code: 404, .. }) => return Reply::NotFound,
        Err(DownloadError::Status { code, .. }) if code == 401 || closes(code) => {
            return Reply::Closed(format!("HTTP {code}"));
        }
        Err(DownloadError::Status { code: 429, .. }) => return Reply::Again("HTTP 429".into(), slowly),
        Err(DownloadError::Status { code, .. }) => {
            return Reply::Again(format!("HTTP {code}"), Duration::ZERO);
        }
        Err(error) => return Reply::Again(error.to_string(), Duration::from_millis(1500) * attempt),
    };
    let head = String::from_utf8_lossy(bytes.get(..1024).unwrap_or(&bytes)).into_owned();
    let words = head.trim().chars().take(160).collect::<String>();
    let low = head.to_lowercase();
    if low.contains("non trouv") {
        return Reply::NotFound;
    }
    if FATAL.iter().any(|fatal| low.contains(fatal)) {
        return Reply::Closed(words);
    }
    if low.contains("maximum threads") || low.contains("api ferm") {
        return Reply::Again(words, slowly);
    }
    // They leave a comma behind the last item.
    let text = String::from_utf8_lossy(&bytes).replace("],\n\t\t}", "]\n\t\t}");
    match serde_json::from_str(&text) {
        Ok(answer) => Reply::Found(answer),
        Err(_) => Reply::Again(format!("unreadable JSON: {words}"), Duration::ZERO),
    }
}

fn has_nothing_left(answer: &Value) -> bool {
    let user = at(answer, "/response/ssuser");
    let number = |name: &str| text_of(&user[name]).trim().parse::<i64>().ok();
    let most = number("maxrequestsperday");
    most.zip(number("requeststoday")).is_some_and(|(most, today)| most - today <= 0)
}

/// Their words may quote the request.
fn without_secrets(app: &App, words: &str) -> String {
    let secrets = keys(app).into_iter().map(|(_, value)| value).filter(|value| value.len() > 2);
    secrets.fold(words.to_owned(), |words, secret| {
        words.replace(secret, "***").replace(&web::encoded(secret), "***")
    })
}
