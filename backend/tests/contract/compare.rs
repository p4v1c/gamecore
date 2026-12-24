//! Where an answer differs from its recording.

use std::collections::BTreeMap;

use serde_json::Value;

use crate::{recording::Recording, server::Answer};

/// Facts of the PC the tests run on, not of the fake one.
const OF_THIS_PC: [&str; 3] = ["body.storage_used_gb", "body.storage_total_gb", "body.storage_free_gb"];

/// Each difference with its place, `body.profiles[0].name`. Keys may be added, none changed or missing.
pub fn differences(recording: &Recording, answer: &Answer) -> Vec<(String, String)> {
    let mut found =
        Differences { is_shape_enough: recording.compare.as_deref() == Some("shape"), list: Vec::new() };
    if recording.status != answer.status {
        found.add("status", format!("{} became {}: {}", recording.status, answer.status, answer.body));
        return found.list;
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
    found.compare_files(&recording.files, &answer.files);
    found.list
}

/// Whether every recorded file was changed, and to what was recorded.
pub fn are_files_as_recorded(recording: &Recording, files: &BTreeMap<String, Value>) -> bool {
    let is_shape_enough = recording.compare.as_deref() == Some("shape");
    let mut found = Differences { is_shape_enough, list: Vec::new() };
    found.compare_files(&recording.files, files);
    found.list.is_empty()
}

/// Whether every recorded event was sent, in this order. Others may come between.
pub fn contains_in_order(sent: &[Value], recorded: &[Value], is_shape_enough: bool) -> bool {
    let mut sent = sent.iter();
    recorded.iter().all(|wanted| {
        sent.any(|event| {
            let mut found = Differences { is_shape_enough, list: Vec::new() };
            found.compare("", &wanted["data"], &event["data"]);
            event["event"] == wanted["event"] && found.list.is_empty()
        })
    })
}

struct Differences {
    is_shape_enough: bool,
    list: Vec<(String, String)>,
}

impl Differences {
    fn add(&mut self, place: &str, how: String) {
        self.list.push((place.to_owned(), how));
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

    fn compare(was: &Value, now: &Value) -> Vec<String> {
        let mut found = Differences { is_shape_enough: false, list: Vec::new() };
        found.compare("body", was, now);
        found.list.into_iter().map(|(place, _)| place).collect()
    }

    #[test]
    fn a_key_may_be_added_and_none_lost_or_changed() {
        let was = json!({"a": 1, "b": [{"c": "x"}], "d": 200});
        assert!(compare(&was, &json!({"a": 1, "b": [{"c": "x", "new": 1}], "d": 200.0, "e": 0})).is_empty());
        assert_eq!(compare(&was, &json!({"a": 2, "b": [{}], "d": 200})), ["body.a", "body.b[0].c"]);
        assert_eq!(compare(&was, &json!({"a": 1, "b": [], "d": 200})), ["body.b"]);
    }

    #[test]
    fn events_keep_their_order() {
        let [a, b, c] = ["a", "b", "c"].map(|name| json!({"event": name, "data": {}}));
        assert!(contains_in_order(&[a.clone(), b.clone(), c.clone()], &[a.clone(), c.clone()], false));
        assert!(!contains_in_order(&[c.clone(), a.clone()], &[a, c], false));
        assert!(!contains_in_order(&[], &[b], false));
    }
}
