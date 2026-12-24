//! Where an answer differs from its recording.

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::LazyLock,
};

use regex::Regex;
use serde_json::Value;

use crate::{recording::Recording, server::Answer};

/// Facts of the PC the tests run on, not of the fake one.
const OF_THIS_PC: [&str; 3] = ["body.storage_used_gb", "body.storage_total_gb", "body.storage_free_gb"];

/// Comes at regular times whatever is asked: the recordings leave it out.
const REGULAR: &str = "gp:controllers";
static ITEM: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[\d+\]").unwrap());

/// How an answer is not its recording.
#[derive(Default)]
pub struct Differences {
    is_shape_enough: bool,
    /// Each with its place, `body.profiles[0].name`, and how.
    pub list: Vec<(String, String)>,
    /// What the present edition does not say: `body.profiles[].name`, `events.audio:changed`,
    /// `files.config/theme.json`.
    pub added: BTreeSet<String>,
}

pub fn differences(recording: &Recording, answer: &Answer) -> Differences {
    let mut found = Differences::of(recording);
    if recording.status != answer.status {
        found.add("status", format!("{} became {}: {}", recording.status, answer.status, answer.body));
        return found;
    }
    for (name, value) in &recording.headers {
        match answer.headers.get(name) {
            Some(now) if now == value => {}
            now => found.add(&format!("headers.{name}"), format!("{value:?} became {now:?}")),
        }
    }
    // A sentence, where the present server gives the list of its own library. Spec 01 §2.1.
    let is_other_refusal = recording.status == 422 && answer.body["detail"].is_string();
    if !is_other_refusal {
        found.compare("body", &recording.body, &answer.body);
    }
    if !contains_in_order(&answer.events, &recording.events, found.is_shape_enough) {
        let texts = |events: &[Value]| events.iter().map(Value::to_string).collect::<Vec<_>>().join(", ");
        found.add("events", format!("[{}] became [{}]", texts(&recording.events), texts(&answer.events)));
    }
    found.look_for_more_events(&recording.events, &answer.events);
    found.compare_files(&recording.files, &answer.files);
    let more = answer.files.keys().filter(|name| !recording.files.contains_key(*name));
    found.added.extend(more.map(|name| format!("files.{name}")));
    found
}

/// Whether every recorded file was changed, and to what was recorded.
pub fn are_files_as_recorded(recording: &Recording, files: &BTreeMap<String, Value>) -> bool {
    let mut found = Differences::of(recording);
    found.compare_files(&recording.files, files);
    found.list.is_empty()
}

/// Whether every recorded event was sent, in this order. Others may come between.
pub fn contains_in_order(sent: &[Value], recorded: &[Value], is_shape_enough: bool) -> bool {
    let mut sent = sent.iter();
    recorded.iter().all(|wanted| {
        sent.any(|event| {
            let mut found = Differences { is_shape_enough, ..Differences::default() };
            found.compare("", &wanted["data"], &event["data"]);
            event["event"] == wanted["event"] && found.list.is_empty()
        })
    })
}

impl Differences {
    fn of(recording: &Recording) -> Self {
        Self { is_shape_enough: recording.compare.as_deref() == Some("shape"), ..Self::default() }
    }

    fn add(&mut self, place: &str, how: String) {
        self.list.push((place.to_owned(), how));
    }

    /// By their names, each as often as it was recorded.
    fn look_for_more_events(&mut self, recorded: &[Value], sent: &[Value]) {
        let mut known: Vec<_> = recorded.iter().map(|event| &event["event"]).collect();
        for name in sent.iter().map(|event| &event["event"]).filter(|name| *name != REGULAR) {
            match known.iter().position(|known| *known == name) {
                Some(at) => drop(known.swap_remove(at)),
                None => drop(self.added.insert(format!("events.{}", name.as_str().unwrap_or_default()))),
            }
        }
    }

    fn compare_files(&mut self, recorded: &BTreeMap<String, Value>, files: &BTreeMap<String, Value>) {
        for (name, wanted) in recorded {
            let place = format!("files.{name}");
            match files.get(name) {
                Some(now) => self.compare(&place, wanted, now),
                None => self.add(&place, "is not changed any more".to_owned()),
            }
        }
    }

    fn compare(&mut self, place: &str, was: &Value, now: &Value) {
        match (was, now) {
            (Value::Object(was), Value::Object(now)) => {
                for (key, was) in was {
                    let place = format!("{place}.{key}");
                    match now.get(key) {
                        Some(now) => self.compare(&place, was, now),
                        None => self.add(&place, format!("{was} is missing")),
                    }
                }
                for key in now.keys().filter(|key| !was.contains_key(*key)) {
                    self.added.insert(ITEM.replace_all(&format!("{place}.{key}"), "[]").into_owned());
                }
            }
            (Value::Array(was), Value::Array(now)) => {
                if was.len() != now.len() && !self.is_shape_enough {
                    self.add(place, format!("{} items became {}", was.len(), now.len()));
                }
                for (index, (was, now)) in was.iter().zip(now).enumerate() {
                    self.compare(&format!("{place}[{index}]"), was, now);
                }
            }
            _ if OF_THIS_PC.contains(&place) && now.is_number() => {}
            // 200 and 200.0 are one number.
            (Value::Number(was), Value::Number(now)) if was.as_f64() == now.as_f64() => {}
            _ if was == now => {}
            _ if self.is_shape_enough && std::mem::discriminant(was) == std::mem::discriminant(now) => {}
            _ => self.add(place, format!("{was} became {now}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn compare(was: &Value, now: &Value) -> (Vec<String>, Vec<String>) {
        let mut found = Differences::default();
        found.compare("body", was, now);
        (found.list.into_iter().map(|(place, _)| place).collect(), found.added.into_iter().collect())
    }

    #[test]
    fn a_key_that_is_new_is_told_apart_from_one_that_is_lost_or_changed() {
        let was = json!({"a": 1, "b": [{"c": "x"}], "d": 200});
        let more = json!({"a": 1, "b": [{"c": "x", "new": 1}], "d": 200.0, "e": 0});
        assert_eq!(compare(&was, &more), (vec![], vec!["body.b[].new".to_owned(), "body.e".to_owned()]));
        assert_eq!(compare(&was, &json!({"a": 2, "b": [{}], "d": 200})).0, ["body.a", "body.b[0].c"]);
        assert_eq!(compare(&was, &json!({"a": 1, "b": [], "d": 200})).0, ["body.b"]);
    }

    #[test]
    fn events_keep_their_order_and_one_too_many_is_told() {
        let [a, b, c] = ["a", "b", "c"].map(|name| json!({"event": name, "data": {}}));
        assert!(contains_in_order(&[a.clone(), b.clone(), c.clone()], &[a.clone(), c.clone()], false));
        assert!(!contains_in_order(&[c.clone(), a.clone()], &[a.clone(), c.clone()], false));
        assert!(!contains_in_order(&[], std::slice::from_ref(&b), false));
        let mut found = Differences::default();
        let regular = json!({"event": REGULAR, "data": {}});
        found.look_for_more_events(&[a.clone(), c.clone()], &[a.clone(), b, a, c, regular]);
        assert_eq!(found.added.into_iter().collect::<Vec<_>>(), ["events.a", "events.b"]);
    }
}
