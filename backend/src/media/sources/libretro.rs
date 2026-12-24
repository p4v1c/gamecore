//! Boxes of the libretro project, kept on GitHub: found by the exact name of the dump, else in the list of
//! the console. Spec 03 §3.3.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};

use crate::{
    App,
    foundation::{text, url::Url},
    media::{
        content::picture_suffix,
        manifest::{at, text_of},
        matching::without_tags,
        web::{self, Answer, Caller, Unreachable},
    },
};

const PICTURES: &str = "https://raw.githubusercontent.com/libretro-thumbnails";
const LISTS: &str = "https://api.github.com/repos/libretro-thumbnails";
/// GitHub allows sixty lists an hour to one address.
const LIST_LIVES: Duration = Duration::from_secs(24 * 3600);
const REFUSAL_LIVES: Duration = Duration::from_secs(300);

pattern!(LANGUAGES, r"\(((?:En|Fr|De|Es|It|Ja|Ko|Ru|Pt){2,})\)");

type List = Arc<Vec<String>>;

/// The names a console has pictures for. A console without any is an empty list, and an answer.
#[derive(Default)]
struct Kept {
    list: Option<(Instant, List)>,
    refused: Option<(Instant, Unreachable)>,
}

/// One lock for each console: a screen of covers asks for its list once.
#[derive(Default)]
pub struct Lists(Mutex<HashMap<String, Arc<Mutex<Kept>>>>);

/// `stem` is the name of the file, tags included. `consoles` are tried in order.
pub fn cover(app: &App, consoles: &[String], stem: &str) -> Answer<Vec<u8>> {
    let mut fault = None;
    for console in consoles {
        for name in variants(stem) {
            match picture(app, console, &name) {
                Ok(Some(bytes)) => return Ok(Some(bytes)),
                Ok(None) => {}
                Err(unreachable) => fault = Some(unreachable),
            }
        }
        let (list, refused) = list(app, console);
        fault = refused.or(fault);
        let Some(name) = closest(&list, stem) else { continue };
        match picture(app, console, name) {
            Ok(Some(bytes)) => return Ok(Some(bytes)),
            Ok(None) => {}
            Err(unreachable) => fault = Some(unreachable),
        }
    }
    fault.map_or(Ok(None), Err)
}

/// Spellings worth one request each.
fn variants(stem: &str) -> Vec<String> {
    let mut variants = vec![stem.to_owned()];
    let plain = without_tags(stem);
    let languages = LANGUAGES.captures(stem).map(|found| {
        let codes: Vec<&str> =
            found[1].as_bytes().chunks(2).filter_map(|code| str::from_utf8(code).ok()).collect();
        stem.replace(&found[0], &format!("({})", codes.join(",")))
    });
    for other in [Some(stem.replace('_', " ")), Some(plain), languages].into_iter().flatten() {
        if !other.is_empty() && !variants.contains(&other) {
            variants.push(other);
        }
    }
    variants
}

fn repository(console: &str) -> String {
    web::encoded(&console.replace(' ', "_"))
}

fn picture(app: &App, console: &str, name: &str) -> Answer<Vec<u8>> {
    let ask = |name: &str| {
        let (repository, name) = (repository(console), web::encoded(name));
        let url = format!("{PICTURES}/{repository}/master/Named_Boxarts/{name}.png");
        web::page(app, &Url::new(url), Caller::GameCore)
    };
    let mut found = ask(name)?;
    // A link of the repository: the body is the name of the picture it stands for.
    if let Some(link) = found.as_deref().filter(|bytes| bytes.ends_with(b".png")) {
        let target = String::from_utf8_lossy(link).into_owned();
        found = ask(text::stem(text::base_name(&target)))?;
    }
    Ok(found.filter(|bytes| picture_suffix(bytes).is_some()))
}

/// The former list serves while a new one is refused, but proves nothing.
fn list(app: &App, console: &str) -> (List, Option<Unreachable>) {
    let kept = {
        let mut lists = app.media.libretro.0.lock().unwrap_or_else(PoisonError::into_inner);
        Arc::clone(lists.entry(console.to_owned()).or_default())
    };
    let mut kept = kept.lock().unwrap_or_else(PoisonError::into_inner);
    let list = kept.list.as_ref();
    if let Some((_, list)) = list.filter(|(at, _)| at.elapsed() < LIST_LIVES) {
        return (Arc::clone(list), None);
    }
    let former = list.map(|(_, list)| Arc::clone(list)).unwrap_or_default();
    if let Some((_, refusal)) = kept.refused.as_ref().filter(|(at, _)| at.elapsed() < REFUSAL_LIVES) {
        return (former, Some(refusal.clone()));
    }
    match ask_list(app, console) {
        Ok(names) => {
            let names = Arc::new(names);
            *kept = Kept { list: Some((Instant::now(), Arc::clone(&names))), refused: None };
            (names, None)
        }
        Err(refusal) => {
            kept.refused = Some((Instant::now(), refusal.clone()));
            (former, Some(refusal))
        }
    }
}

fn ask_list(app: &App, console: &str) -> Result<Vec<String>, Unreachable> {
    let url = Url::new(format!("{LISTS}/{}/git/trees/master:Named_Boxarts", repository(console)));
    let Some(bytes) = web::page(app, &url, Caller::GameCore)? else { return Ok(Vec::new()) };
    let answer: serde_json::Value =
        serde_json::from_slice(&bytes).map_err(|_| Unreachable("GitHub sent no list".into()))?;
    let Some(tree) = at(&answer, "/tree").as_array() else {
        return Err(Unreachable("GitHub sent no list".into()));
    };
    let names = tree.iter().map(|entry| text_of(at(entry, "/path")));
    Ok(names.filter_map(|name| name.strip_suffix(".png").map(str::to_owned)).collect())
}

fn letters(name: &str) -> String {
    name.to_lowercase().chars().filter(char::is_ascii_alphanumeric).collect()
}

/// The same name, else the same title with more tags, else the same title of another region.
fn closest<'a>(list: &'a [String], stem: &str) -> Option<&'a str> {
    let wanted = letters(stem);
    let plain = without_tags(stem);
    let title = letters(&plain);
    if wanted.is_empty() || title.is_empty() {
        return None;
    }
    if let Some(same) = list.iter().find(|name| letters(name) == wanted) {
        return Some(same);
    }
    let of_title = |name: &str| letters(&without_tags(name)) == title;
    // "Sonic The Hedgehog 3 (USA)" is shorter than "Sonic The Hedgehog (USA, Europe)".
    let longer = list.iter().filter(|name| letters(name).starts_with(&wanted));
    if let Some(best) = longer.min_by_key(|name| (!of_title(name), name.chars().count())) {
        return Some(best);
    }
    if plain == stem {
        return None;
    }
    list.iter().filter(|name| of_title(name)).min_by_key(|name| region_rank(name)).map(String::as_str)
}

fn region_rank(name: &str) -> usize {
    let name = name.to_lowercase();
    let ranks: [&[&str]; 3] = [&["usa", "world"], &["eur"], &["japan", "jpn"]];
    let is_of = |regions: &&[&str]| regions.iter().any(|region| name.contains(region));
    ranks.iter().position(is_of).unwrap_or(ranks.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::server::testing::TestServer;

    const GAME_BOY: &str = "Nintendo - Game Boy";

    fn png(name: &str) -> Vec<u8> {
        [b"\x89PNG\r\n\x1a\n--------", name.as_bytes()].concat()
    }

    /// A repository that holds these names.
    fn holding(names: &'static [&'static str]) -> TestServer {
        let server = TestServer::start();
        server.app.media.web.tell(move |url| {
            if url.starts_with(LISTS) {
                let tree: Vec<_> =
                    names.iter().map(|name| serde_json::json!({"path": format!("{name}.png")})).collect();
                return (200, serde_json::json!({"tree": tree}).to_string().into_bytes());
            }
            let found = names.iter().find(|name| url.ends_with(&format!("/{}.png", web::encoded(name))));
            found.map_or((404, Vec::new()), |name| (200, png(name)))
        });
        server
    }

    fn found(server: &TestServer, stem: &str) -> Option<String> {
        let bytes = cover(&server.app, &[GAME_BOY.to_owned()], stem).unwrap()?;
        Some(String::from_utf8_lossy(&bytes[16..]).into_owned())
    }

    // spec 03 R8
    #[test]
    fn a_game_never_gets_the_box_of_its_sequel() {
        let server = holding(&[
            "Sonic The Hedgehog 3 (USA)",
            "Sonic The Hedgehog (USA, Europe)",
            "Tetris (Japan)",
            "Tetris (World)",
        ]);
        assert_eq!(found(&server, "Sonic The Hedgehog").unwrap(), "Sonic The Hedgehog (USA, Europe)");
        assert_eq!(found(&server, "Tetris (Korea)").unwrap(), "Tetris (World)");
        assert_eq!(found(&server, "ゼルダ"), None);
    }

    // spec 03 R9
    #[test]
    fn a_link_in_the_repository_is_followed_and_never_saved() {
        let server = TestServer::start();
        server.app.media.web.tell(|url| match url {
            url if url.contains("Linked%20Name") => (200, b"Real Name (USA).png".to_vec()),
            url if url.contains("Real%20Name") => (200, png("real")),
            url if url.contains("Lost%20Link") => (200, b"Nowhere.png".to_vec()),
            _ => (404, Vec::new()),
        });
        assert_eq!(found(&server, "Linked Name").unwrap(), "real");
        assert_eq!(found(&server, "Lost Link"), None);
    }

    // spec 03 R10
    #[test]
    fn a_screen_of_covers_costs_one_list_refused_or_not() {
        for status in [403, 404] {
            let server = TestServer::start();
            server.app.media.web.tell(move |url| (if url.starts_with(LISTS) { status } else { 404 }, vec![]));
            std::thread::scope(|scope| {
                for game in ["A Game", "B Game", "C Game"] {
                    let app = &server.app;
                    scope.spawn(move || {
                        let found = cover(app, &[GAME_BOY.to_owned()], game);
                        assert_eq!(found.is_err(), status == 403);
                    });
                }
            });
            let lists = server.app.media.web.asked().iter().filter(|url| url.starts_with(LISTS)).count();
            assert_eq!(lists, 1, "{status}");
        }
    }

    #[test]
    fn a_name_is_tried_under_its_usual_spellings() {
        assert_eq!(
            variants("Some_Game (Europe) (EnFrDe)"),
            [
                "Some_Game (Europe) (EnFrDe)",
                "Some Game (Europe) (EnFrDe)",
                "Some_Game",
                "Some_Game (Europe) (En,Fr,De)"
            ]
        );
        assert_eq!(variants("Tetris"), ["Tetris"]);
    }
}
