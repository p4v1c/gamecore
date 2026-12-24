//! What woke the PC, from the journal Windows writes at each wake. A Modern Standby PC writes none.

use std::{os::windows::process::CommandExt, process::Command, time::Duration};

use regex::Regex;
use windows::Win32::System::Threading::CREATE_NO_WINDOW;

use crate::{WakeMark, ask};

const LIMIT: Duration = Duration::from_secs(10);
const WAKES: &str = "/q:*[System[Provider[@Name='Microsoft-Windows-Power-Troubleshooter'] and (EventID=1)]]";

#[derive(Debug, PartialEq, Eq)]
struct Wake {
    record: u64,
    source: String,
}

/// The number of the newest wake; empty when it cannot be read.
pub fn mark() -> WakeMark {
    WakeMark(newest().map(|wake| wake.record.to_string()).unwrap_or_default())
}

pub fn reason(since: &WakeMark) -> Option<String> {
    let wake = newest()?;
    is_new(&wake, since).then_some(wake.source)
}

/// Without a mark, the newest is the best that is known.
fn is_new(wake: &Wake, since: &WakeMark) -> bool {
    since.0.parse().is_ok_and(|before: u64| wake.record > before) || since.0.is_empty()
}

fn newest() -> Option<Wake> {
    let mut command = Command::new("wevtutil.exe");
    command.args(["qe", "System", WAKES, "/c:1", "/rd:true", "/f:xml"]).creation_flags(CREATE_NO_WINDOW.0);
    let answer = ask(&mut command, LIMIT).ok()?;
    if answer.is_success() { read(&answer.stdout) } else { None }
}

/// The names of the fields are never translated.
fn read(event: &str) -> Option<Wake> {
    let record = Regex::new(r"<EventRecordID>(\d+)</EventRecordID>").ok()?.captures(event)?;
    let field = |name: &str| {
        let field = Regex::new(&format!(r#"<Data Name=['"]{name}['"]>([^<]*)</Data>"#)).ok()?;
        let text = field.captures(event)?.get(1)?.as_str().trim();
        (!text.is_empty()).then(|| text.replace("&amp;", "&"))
    };
    let source = field("WakeSourceText").unwrap_or_else(|| match field("WakeSourceType") {
        Some(kind) => format!("a source without a name (type {kind})"),
        None => "a source without a name".to_owned(),
    });
    Some(Wake { record: record.get(1)?.as_str().parse().ok()?, source })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(source: &str) -> String {
        format!(
            "<Event xmlns='http://schemas.microsoft.com/win/2004/08/events/event'><System>\
             <EventRecordID>4321</EventRecordID></System><EventData><Data Name='WakeSourceType'>5</Data>\
             {source}</EventData></Event>"
        )
    }

    // spec 08 R61
    #[test]
    fn a_wake_is_named_only_when_it_is_of_this_sleep() {
        let named = read(&event("<Data Name='WakeSourceText'>Radio &amp; co</Data>")).unwrap();
        assert_eq!(named, Wake { record: 4321, source: "Radio & co".to_owned() });
        assert!(is_new(&named, &WakeMark("4320".to_owned())));
        assert!(!is_new(&named, &WakeMark("4321".to_owned())));
        let unnamed = read(&event("<Data Name='WakeSourceText'></Data>")).unwrap();
        assert_eq!(unnamed.source, "a source without a name (type 5)");
        assert_eq!(read("not an event"), None);
    }
}
