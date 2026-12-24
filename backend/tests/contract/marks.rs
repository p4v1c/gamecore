//! Replaces what changes from one run to the next. The same rules as `contract/marks.mjs`, which wrote the
//! recordings.

use std::sync::LazyLock;

use jiff::{SignedDuration, Timestamp};
use regex::{Captures, Regex};
use serde_json::Value;

const RANDOM_KEYS: [&str; 8] =
    ["pgid", "pid", "job", "boot_id", "leader_start", "since_start_s", "elapsed", "bg_total"];
const TWO_DAYS: SignedDuration = SignedDuration::from_hours(48);

static ISO_DATE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(\d{4}-\d\d-\d\d)[T ](\d\d:\d\d:\d\d)(?:[.,]\d+)?(Z|[+-]\d\d:\d\d)?").unwrap()
});
static HTTP_DATE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[A-Z][a-z]{2}, \d\d [A-Z][a-z]{2} \d{4} \d\d:\d\d:\d\d GMT").unwrap());
static PATH: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"<(?:DATA|CODE|HOME|WORK|GAME|CONTRACT)>[^"'\n]*"#).unwrap());
static PICTURE_DATE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\?v=[0-9]+").unwrap());
static SECONDS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b[0-9]{10}\b").unwrap());
static PASSWORD_HASH: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\$argon2id\$[A-Za-z0-9_+/=,.$-]+").unwrap());

/// Real text and its mark: `("/tmp/x/data", "<DATA>")`.
#[derive(Default)]
pub struct Marker(Vec<(String, String)>);

fn is_now(date: Option<Timestamp>) -> bool {
    date.is_some_and(|date| date.duration_since(Timestamp::now()).abs() < TWO_DAYS)
}

impl Marker {
    pub fn add(&mut self, real: &str, mark: &str) {
        if real.is_empty() {
            return;
        }
        for spelled in [real.to_owned(), real.replace('\\', "/"), real.replace('\\', "\\\\")] {
            self.0.push((spelled, mark.to_owned()));
        }
        // The data folder is inside the work folder: the longest first.
        self.0.sort_by_key(|(real, _)| std::cmp::Reverse(real.len()));
    }

    pub fn text(&self, text: &str) -> String {
        let marked = self.0.iter().fold(text.to_owned(), |text, (real, mark)| text.replace(real, mark));
        let marked =
            PATH.replace_all(&marked, |path: &Captures<'_>| path[0].replace("\\\\", "/").replace('\\', "/"));
        let marked = PICTURE_DATE.replace_all(&marked, "?v=<TIME>");
        let marked = SECONDS.replace_all(&marked, |seconds: &Captures<'_>| {
            let date = seconds[0].parse().ok().and_then(|seconds| Timestamp::from_second(seconds).ok());
            if is_now(date) { "<TIME>".to_owned() } else { seconds[0].to_owned() }
        });
        let marked = PASSWORD_HASH.replace_all(&marked, "<HASH>");
        let marked = ISO_DATE.replace_all(&marked, |date: &Captures<'_>| {
            let zone = date.get(3).map_or("Z", |zone| zone.as_str());
            let is_now = is_now(format!("{}T{}{zone}", &date[1], &date[2]).parse().ok());
            if is_now { "<DATE>".to_owned() } else { date[0].to_owned() }
        });
        let marked = HTTP_DATE.replace_all(&marked, |date: &Captures<'_>| {
            let parsed = jiff::fmt::rfc2822::parse(&date[0]).ok().map(|date| date.timestamp());
            if is_now(parsed) { "<DATE>".to_owned() } else { date[0].to_owned() }
        });
        marked.into_owned()
    }

    pub fn value(&self, value: &Value) -> Value {
        self.field("", value)
    }

    fn field(&self, key: &str, value: &Value) -> Value {
        match value {
            Value::Null => Value::Null,
            _ if RANDOM_KEYS.contains(&key) => "<RANDOM>".into(),
            Value::String(text) => self.text(text).into(),
            Value::Number(number) => {
                let seconds = number.as_f64().filter(|seconds| *seconds > 1e9 && *seconds < 1e10);
                let date = seconds.and_then(|seconds| Timestamp::from_second(seconds as i64).ok());
                if is_now(date) { "<TIME>".into() } else { value.clone() }
            }
            Value::Array(items) => items.iter().map(|item| self.field("", item)).collect(),
            Value::Object(fields) => {
                fields.iter().map(|(name, item)| (self.text(name), self.field(name, item))).collect()
            }
            Value::Bool(_) => value.clone(),
        }
    }
}

#[test]
fn a_date_of_today_is_marked_and_an_old_one_is_kept() {
    let mut marks = Marker::default();
    marks.add("/tmp/x/data", "<DATA>");
    marks.add("/tmp/x", "<WORK>");
    let now = Timestamp::now().to_string();
    assert_eq!(marks.text(&format!("at {now} in /tmp/x/data/a")), "at <DATE> in <DATA>/a");
    assert_eq!(marks.text("2025-01-02T03:04:05+00:00 /tmp/x/b"), "2025-01-02T03:04:05+00:00 <WORK>/b");
    let value = serde_json::json!({"elapsed": 12, "level": 40, "at": Timestamp::now().as_second()});
    assert_eq!(marks.value(&value), serde_json::json!({"elapsed": "<RANDOM>", "level": 40, "at": "<TIME>"}));
    let seconds = Timestamp::now().as_second();
    let text = format!("/a.png?v=12 {seconds} 1000000000 $argon2id$v=19$m=65536,t=3,p=4$c2FsdA$aGFzaA");
    assert_eq!(marks.text(&text), "/a.png?v=<TIME> <TIME> 1000000000 <HASH>");
}
