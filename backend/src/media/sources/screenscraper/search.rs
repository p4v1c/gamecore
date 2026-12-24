//! Finds one game: by the digest of its file, then by its name on each console it may be of.

use serde_json::Value;

use super::{
    NAME,
    answer::{self, Digest},
    client,
    hashes::Hashes,
};
use crate::{
    App,
    foundation::text,
    media::{
        manifest::{at, taken, text_of},
        matching::{self, NAME_ACCEPT},
        sources::{Hit, Question},
        web::{Answer, Unreachable},
    },
};

/// One request: on which console, and whether the digest goes with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Attempt {
    console: Option<u32>,
    with_hashes: bool,
}

struct Best {
    score: f64,
    game: Value,
    digest: Option<Digest>,
}

/// A weak answer is given too, and says so. `None`: no such game there.
pub fn search(app: &App, question: &Question, hashes: Option<&Hashes>, has_consoles: bool) -> Answer<Hit> {
    let attempts = attempts(&question.consoles, hashes.is_some());
    if attempts.is_empty() {
        return Err(Unreachable("console undetermined and no usable hash".into()));
    }
    let title = question.own_title.as_deref().unwrap_or(&question.parsed.title);
    let mut best = ask_all(app, &question.name, title, hashes, &attempts)?;
    let mut dropped = false;
    // "FIFA 22 Nintendo Switch Legacy Edition": their search does not forgive the console.
    if best.as_ref().is_none_or(|best| best.score < NAME_ACCEPT)
        && let Some(reduced) = matching::without_platform(&question.name)
    {
        let by_name = |console: &u32| Attempt { console: Some(*console), with_hashes: false };
        let attempts: Vec<Attempt> = question.consoles.iter().map(by_name).collect();
        let again = ask_all(app, &reduced, text::stem(&reduced), hashes, &attempts)?;
        let least = best.as_ref().map_or(-1.0, |best| best.score);
        if let Some(again) = again.filter(|again| again.score > least) {
            (best, dropped) = (Some(again), true);
        }
    }
    // Their search always answers something: a weak likeness needs letters to be seen as one.
    let is_sure = |best: &Best| best.score >= NAME_ACCEPT || !matching::is_unreadable(title);
    let Some(best) = best.filter(is_sure) else {
        if question.consoles.is_empty() && !has_consoles {
            return Err(Unreachable("the list of consoles did not load".into()));
        }
        return Ok(None);
    };
    let tag = question.parsed.region;
    Ok(Some(Hit {
        source: NAME,
        game_id: Value::String(text_of(at(&best.game, "/id"))),
        matched_by: matched_by(&best, dropped),
        meta: answer::meta(&best.game, &app.config.scraper_languages, tag),
        media: answer::media(&best.game, tag),
    }))
}

/// The digest alone, then with each console, then the name alone: a dump no list knows must not hide a game
/// its name finds. A request with neither would be refused, and counted.
fn attempts(consoles: &[u32], has_hashes: bool) -> Vec<Attempt> {
    let mut attempts = Vec::new();
    if has_hashes {
        attempts.push(Attempt { console: None, with_hashes: true });
    }
    attempts.extend(consoles.iter().map(|id| Attempt { console: Some(*id), with_hashes: has_hashes }));
    if has_hashes {
        attempts.extend(consoles.first().map(|id| Attempt { console: Some(*id), with_hashes: false }));
    }
    attempts
}

/// Their search always answers something, so the answers are compared. Nearly the same name ends it.
fn ask_all(
    app: &App,
    name: &str,
    title: &str,
    hashes: Option<&Hashes>,
    attempts: &[Attempt],
) -> Answer<Best> {
    let mut best: Option<Best> = None;
    for attempt in attempts {
        let console = attempt.console.map(|id| id.to_string());
        let sent = hashes.filter(|_| attempt.with_hashes);
        let mut fields = vec![("romtype", "rom"), ("romnom", name)];
        fields.extend(hashes.map(|hashes| ("romtaille", hashes.size.as_str())));
        fields.extend(console.as_deref().map(|console| ("systemeid", console)));
        if let Some(hashes) = sent {
            fields.extend([("crc", &*hashes.crc), ("md5", &*hashes.md5), ("sha1", &*hashes.sha1)]);
        }
        let Some(mut found) = client::call(app, "jeuInfos.php", &fields)? else { continue };
        let game = taken(&mut found, "/response/jeu");
        if game.as_object().is_none_or(serde_json::Map::is_empty) {
            continue;
        }
        let digest = sent.map(|hashes| answer::digest(&game, hashes));
        if digest == Some(Digest::Confirmed) {
            return Ok(Some(Best { score: 1.0, game, digest }));
        }
        let score = answer::score(&game, title);
        if best.as_ref().is_none_or(|best| score > best.score) {
            best = Some(Best { score, game, digest });
        }
        if score >= NAME_ACCEPT {
            break;
        }
    }
    Ok(best)
}

/// How it was really found, not what was sent.
fn matched_by(best: &Best, dropped: bool) -> String {
    let mut words = match best.digest {
        Some(Digest::Confirmed) => "hash",
        Some(Digest::Unverifiable) => "hash (unverifiable)",
        Some(Digest::Other) => "name (hash sent, not confirmed)",
        None => "name",
    }
    .to_owned();
    if words.starts_with("name") && best.score < NAME_ACCEPT {
        words += &format!(" (weak, {:.0}%)", best.score * 100.0);
    }
    if dropped {
        words += ", console name dropped";
    }
    words
}
