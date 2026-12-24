//! `gamecore emu`: the commands of `commands.rs` for a prompt and for the installer.
//!
//! 0: everything worked. 1: something failed. 2: a command or an id that does not exist.

use std::{process::ExitCode, sync::Arc, time::Duration};

use platform::roots::Roots;
use serde_json::{Value, json};

use super::commands::{self, Run};
use crate::{
    App,
    foundation::{Error, config::Config, download::Fetch, errors::Result, url::Url},
    packs::{self, Pack, PackKind},
};

const HELP: &str = "usage: gamecore emu <command>

  list [--json]                 what GameCore can install, and what is here
  install <id>... [--kind app]  the program, its settings and its tile; `all` for everything,
                                `--kind emulator` or `--kind app` for one of the two
  remove <id>... [--files]      take the tile off: games, saves and program stay;
                                `--files` deletes the program too
  update [<id>...] [--check]    the newest version of what is here; `--check` only says what there is
  reconfigure <id>...           write GameCore's own settings again, in place of the player's
  verify [<id>...]              whether every file of the program is still there";
const USAGE: u8 = 2;
const PADS_LIMIT: Duration = Duration::from_secs(10);

pub fn command(args: &[String]) -> ExitCode {
    let roots = Roots::find();
    let config = Config::read(&roots.root);
    let app = App::new(roots, config, platform::real());
    match run(&app, args, &mut |line| println!("{line}")) {
        Ok(is_done) => {
            // Here and not in `run`, which the tests call: it would reach the GameCore of their PC.
            if args.first().is_some_and(|command| ["install", "reconfigure"].contains(&command.as_str())) {
                bind_pads(&app);
            }
            if is_done { ExitCode::SUCCESS } else { ExitCode::FAILURE }
        }
        Err(usage) => {
            eprintln!("gamecore emu: {usage}");
            ExitCode::from(USAGE)
        }
    }
}

struct Asked<'a> {
    ids: Vec<&'a str>,
    options: Vec<&'a str>,
    kind: Option<PackKind>,
}

impl<'a> Asked<'a> {
    fn read(args: &'a [String], known: &[&str]) -> std::result::Result<Self, String> {
        let mut asked = Self { ids: Vec::new(), options: Vec::new(), kind: None };
        let mut args = args.iter().map(String::as_str);
        while let Some(arg) = args.next() {
            match arg {
                "--kind" if known.contains(&arg) => {
                    asked.kind = Some(match args.next() {
                        Some("app") => PackKind::App,
                        Some("emulator") => PackKind::Emulator,
                        _ => return Err("--kind is emulator or app".into()),
                    });
                }
                option if option.starts_with('-') => {
                    if !known.contains(&option) {
                        return Err(format!("no option named {option}\n\n{HELP}"));
                    }
                    asked.options.push(option);
                }
                id => asked.ids.push(id),
            }
        }
        Ok(asked)
    }

    fn has(&self, option: &str) -> bool {
        self.options.contains(&option)
    }
}

/// Whether everything worked. An error names what was typed wrong: nothing was done.
fn run(app: &App, args: &[String], say: &mut dyn FnMut(&str)) -> std::result::Result<bool, String> {
    let (command, rest) = args.split_first().ok_or(HELP)?;
    let (known, needs_ids): (&[&str], _) = match command.as_str() {
        "list" => (&["--json"], false),
        "install" => (&["--kind"], true),
        "remove" => (&["--files"], true),
        "update" => (&["--check"], false),
        "reconfigure" => (&[], true),
        "verify" => (&[], false),
        "help" | "-h" | "--help" => {
            say(HELP);
            return Ok(true);
        }
        unknown => return Err(format!("no command named {unknown}\n\n{HELP}")),
    };
    let asked = Asked::read(rest, known)?;
    if needs_ids && asked.ids.is_empty() {
        return Err(format!("{command}: which one?\n\n{HELP}"));
    }
    if command == "list" {
        return list(app, asked.has("--json"), say).map(|()| true).map_err(|error| error.words());
    }
    let every = packs::every_pack(app).map_err(|error| error.words())?;
    let every: Vec<Arc<Pack>> = every.into_iter().map(|listed| listed.pack).collect();
    if every.is_empty() {
        return Err(format!("no catalogue in {}", app.paths.shipped_packs().display()));
    }
    let words = |error: Error| error.words();
    let usual = match command.as_str() {
        "install" => {
            let is_wanted = |pack: &Arc<Pack>| {
                commands::is_offered(pack) && asked.kind.is_none_or(|kind| kind == pack.kind)
            };
            every.iter().filter(|pack| is_wanted(pack)).cloned().collect()
        }
        "verify" => commands::on_the_grid(app).map_err(words)?,
        "remove" => {
            let mut packs = commands::on_the_grid(app).map_err(words)?;
            for pack in commands::with_a_program(app).map_err(words)? {
                if !packs.iter().any(|known| known.id == pack.id) {
                    packs.push(pack);
                }
            }
            packs
        }
        _ => commands::with_a_program(app).map_err(words)?,
    };
    let packs = pick(&every, &asked.ids, usual)?;
    if let Some(old) = packs.iter().find(|pack| command == "install" && !commands::is_offered(pack)) {
        return Err(format!("GameCore cannot install {} (gamecore emu list)", old.id));
    }

    let mut run = Run::new(app, say);
    let done = match command.as_str() {
        "install" => commands::install(&mut run, &packs),
        "remove" => commands::remove(&mut run, &packs, asked.has("--files")),
        "update" => commands::update(&mut run, &packs, asked.has("--check")),
        "reconfigure" => commands::reconfigure(&mut run, &packs),
        _ => {
            commands::verify(&mut run, &packs);
            Ok(())
        }
    };
    if let Err(error) = done {
        run.stop(&error);
    }
    Ok(run.failure().is_none())
}

/// The packs `ids` name; `usual` for `all`, or for no id at all. Each once.
fn pick(
    every: &[Arc<Pack>],
    ids: &[&str],
    usual: Vec<Arc<Pack>>,
) -> std::result::Result<Vec<Arc<Pack>>, String> {
    if ids.is_empty() || ids.contains(&"all") {
        return Ok(usual);
    }
    let find = |id: &str| every.iter().find(|pack| pack.id.as_str() == id).cloned();
    let unknown: Vec<&str> = ids.iter().copied().filter(|id| find(id).is_none()).collect();
    if !unknown.is_empty() {
        return Err(format!("there is no {} in the catalogue (gamecore emu list)", unknown.join(" nor ")));
    }
    let mut picked: Vec<Arc<Pack>> = Vec::new();
    for pack in ids.iter().filter_map(|id| find(id)) {
        if !picked.iter().any(|known| known.id == pack.id) {
            picked.push(pack);
        }
    }
    Ok(picked)
}

fn list(app: &App, is_json: bool, say: &mut dyn FnMut(&str)) -> Result<()> {
    let rows = commands::list(app)?;
    if is_json {
        let rows: Vec<Value> = rows
            .iter()
            .map(|row| {
                json!({"id": row.id, "kind": row.kind, "label": row.label, "platform": row.platform,
                    "origin": row.origin, "offered": row.is_offered, "removed": row.is_removed,
                    "installed": row.installed, "present": row.present, "version": row.version})
            })
            .collect();
        say(&serde_json::to_string_pretty(&rows)?);
        return Ok(());
    }
    for row in rows {
        let there = match (row.installed, row.present) {
            (true, _) => "installed",
            (false, Some(true)) => "no tile",
            _ => "",
        };
        let is_missing = row.installed && row.present == Some(false);
        let missing = if is_missing { "  its program is missing" } else { "" };
        let id = row.id.as_str();
        say(format!("  {there:<10} {id:<13} {}  {}{missing}", row.label, row.version).trim_end());
    }
    Ok(())
}

/// Has a running GameCore write the connected pads into every emulator again: it alone knows who is player
/// 2. One that is not running does it at its start.
fn bind_pads(app: &App) {
    let address = format!("http://127.0.0.1:{}/api/controllers/autoconfig", app.config.port);
    let url = Url::new(address.as_str());
    let fetch = Fetch { url: &url, headers: &[], limit: PADS_LIMIT, max_bytes: 1 << 20, hosts: None };
    let answer = app.http.bytes(&fetch).ok().and_then(|body| serde_json::from_slice::<Value>(&body).ok());
    if answer.is_some_and(|answer| answer.get("enabled") == Some(&Value::Bool(true))) {
        let post = ureq::post(&address)
            .config()
            .timeout_global(Some(PADS_LIMIT))
            .build()
            .header("content-type", "application/json");
        let _ = post.send(r#"{"enabled": true}"#);
    }
}

#[cfg(test)]
mod tests;
