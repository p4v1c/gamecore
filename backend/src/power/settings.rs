//! When the console rests: `config/standby.json`. Spec 08 §1.1, §3.
//!
//! The file is read value by value. One written by hand that is not a number once left the TV black.

use serde::Deserialize;
use serde_json::{Map, Value};

const LONGEST_SETTLE: f64 = 8.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Settings {
    pub enabled: bool,
    pub screensaver_mins: u32,
    /// 0: never.
    pub sleep_mins: u32,
    /// From the link of the TV to its first picture.
    pub wake_settle_secs: f64,
}

/// What a request changes.
#[derive(Debug, Clone, Copy, Default, Deserialize)]
pub struct Change {
    pub enabled: Option<bool>,
    pub screensaver_mins: Option<i64>,
    pub sleep_mins: Option<i64>,
    pub wake_settle_secs: Option<f64>,
}

impl Settings {
    /// An application leaves the PC alone until it is asked.
    pub fn read(file: &Map<String, Value>, is_console: bool) -> Self {
        let whole = |name: &str, default| {
            let value = file.get(name).and_then(Value::as_f64);
            value.map_or(default, |value| value as i64)
        };
        let asked = Change {
            enabled: file.get("enabled").and_then(Value::as_bool),
            screensaver_mins: Some(whole("screensaver_mins", 10)),
            sleep_mins: Some(whole("sleep_mins", 20)),
            wake_settle_secs: file.get("wake_settle_secs").and_then(Value::as_f64),
        };
        let blank = Self { enabled: is_console, screensaver_mins: 1, sleep_mins: 0, wake_settle_secs: 2.5 };
        blank.with(&asked)
    }

    pub fn with(self, asked: &Change) -> Self {
        let minutes = |asked: Option<i64>, now: u32| {
            asked.map_or(now, |minutes| u32::try_from(minutes.max(0)).unwrap_or(u32::MAX))
        };
        let screensaver_mins = minutes(asked.screensaver_mins, self.screensaver_mins).max(1);
        let sleep_mins = match minutes(asked.sleep_mins, self.sleep_mins) {
            0 => 0,
            sleep => sleep.max(screensaver_mins),
        };
        let settle = asked.wake_settle_secs.unwrap_or(self.wake_settle_secs).clamp(0.0, LONGEST_SETTLE);
        Self {
            enabled: asked.enabled.unwrap_or(self.enabled),
            screensaver_mins,
            sleep_mins,
            wake_settle_secs: settle,
        }
    }

    /// Over the file as it is: what another version wrote there stays.
    pub fn write(&self, file: &mut Map<String, Value>) {
        file.insert("enabled".to_owned(), self.enabled.into());
        file.insert("screensaver_mins".to_owned(), self.screensaver_mins.into());
        file.insert("sleep_mins".to_owned(), self.sleep_mins.into());
        file.insert("wake_settle_secs".to_owned(), self.wake_settle_secs.into());
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn read(file: Value) -> Settings {
        Settings::read(file.as_object().unwrap(), true)
    }

    // spec 08 R14
    #[test]
    fn a_console_rests_and_an_application_is_asked_first() {
        let settings = read(json!({}));
        let wanted = Settings { enabled: true, screensaver_mins: 10, sleep_mins: 20, wake_settle_secs: 2.5 };
        assert_eq!(settings, wanted);
        assert!(!Settings::read(&Map::new(), false).enabled);
    }

    // spec 08 R6, R7
    #[test]
    fn never_stays_never_and_a_short_delay_moves_to_the_screensaver() {
        let sleep =
            |minutes| read(json!({})).with(&Change { sleep_mins: Some(minutes), ..Change::default() });
        assert_eq!(sleep(0).sleep_mins, 0);
        assert_eq!(sleep(-5).sleep_mins, 0);
        assert_eq!(sleep(3).sleep_mins, 10);
        assert_eq!(sleep(i64::MAX).sleep_mins, u32::MAX);
        assert_eq!(read(json!({"sleep_mins": 0})).sleep_mins, 0);
        let settings = read(json!({})).with(&Change { screensaver_mins: Some(0), ..Change::default() });
        assert_eq!(settings.screensaver_mins, 1);
    }

    /// The present server took these values as they were: the wake stopped before the screen came back.
    #[test]
    fn a_file_written_by_hand_breaks_nothing() {
        let settings = read(json!({"enabled": "no", "screensaver_mins": null, "wake_settle_secs": "soon"}));
        assert_eq!(settings, read(json!({})));
        assert_eq!(read(json!({"wake_settle_secs": 9000})).wake_settle_secs, LONGEST_SETTLE);
        assert_eq!(read(json!({"wake_settle_secs": -1})).wake_settle_secs, 0.0);
    }

    #[test]
    fn unknown_values_of_the_file_stay() {
        let mut file = json!({"later": 1, "sleep_mins": 5}).as_object().unwrap().clone();
        Settings::read(&file, true).write(&mut file);
        assert_eq!(
            Value::Object(file),
            json!({"later": 1, "enabled": true, "screensaver_mins": 10,
            "sleep_mins": 10, "wake_settle_secs": 2.5})
        );
    }
}
