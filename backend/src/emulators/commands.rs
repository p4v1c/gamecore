//! What an install is made of besides the program: settings, tile, folder of games. The server and
//! `gamecore emu` run the same commands.
//!
//! Each line starts with `[gamecore-emu] `: the TV shows them, and the installer moves its bar with them.
//! Both act on one of them only: `[gamecore-emu] FAILED <id>: <reason>`.

use std::{fs, sync::Arc};

use serde::Serialize;

use super::{
    ProgramState, privileged,
    programs::{self, Program},
    store::Store,
};
use crate::{
    App,
    foundation::{Error, PackId, SystemId, errors::Result},
    packs::{self, ListedPack, Pack, PackKind, PackOrigin},
};

const PREFIX: &str = "[gamecore-emu] ";

/// One command under way.
pub struct Run<'a> {
    pub app: &'a App,
    say: &'a mut dyn FnMut(&str),
    /// The last one.
    failure: Option<String>,
}

impl<'a> Run<'a> {
    pub fn new(app: &'a App, say: &'a mut dyn FnMut(&str)) -> Self {
        Self { app, say, failure: None }
    }

    /// Why something did not work. `None`: everything did.
    pub fn failure(self) -> Option<String> {
        self.failure
    }

    fn info(&mut self, line: &str) {
        (self.say)(&format!("{PREFIX}{line}"));
    }

    fn detail(&mut self, line: &str) {
        self.info(&format!("  {line}"));
    }

    fn fail(&mut self, id: &PackId, reason: String) {
        self.info(&format!("FAILED {id}: {reason}"));
        self.failure = Some(reason);
    }

    /// For what stops the whole command.
    pub fn stop(&mut self, error: &Error) {
        let reason = error.words();
        self.info(&format!("FAILED: {reason}"));
        self.failure = Some(reason);
    }
}

/// A row of `GET /catalog`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    pub id: PackId,
    pub kind: &'static str,
    pub label: String,
    pub platform: String,
    pub family: String,
    pub color: String,
    pub logo: Option<String>,
    pub emulator_name: String,
    pub description: String,
    pub origin: &'static str,
    /// Whether its tile is on the grid: what the owner sees.
    pub installed: bool,
    /// Whether its program is there. `None`: nobody can tell. Both can differ: a tile taken off keeps its
    /// program, and an antivirus takes a program whose tile stays.
    pub present: Option<bool>,
    pub version: String,
    /// Fields of an owner's pack that are not applied.
    pub restricted: Vec<String>,
    #[serde(skip)]
    pub is_offered: bool,
    #[serde(skip)]
    pub is_removed: bool,
}

/// Every pack this PC can have, with what is here of it. One that is not offered any more is listed while
/// its tile is on the grid, so that the owner can take it off.
pub fn list(app: &App) -> Result<Vec<Row>> {
    let tiles = tiles_on_the_grid(app);
    let mut rows: Vec<Row> = packs::every_pack(app)?
        .into_iter()
        .map(|listed| {
            let is_on = tiles.contains(&SystemId::from(&listed.pack.id));
            row(app, listed, is_on)
        })
        .filter(|row| row.is_offered || row.installed)
        .collect();
    // The page has its own order: `app` before `emulator`, then the ids.
    rows.sort_by(|a, b| (a.kind, &a.id).cmp(&(b.kind, &b.id)));
    Ok(rows)
}

fn row(app: &App, listed: ListedPack, is_on: bool) -> Row {
    let pack = listed.pack;
    let owner = with_program_of(app, &pack);
    let program = Program::of(app, &owner);
    let present = match program.as_ref().map(|program| program.state(app)) {
        Ok(ProgramState::Installed) => Some(true),
        Ok(ProgramState::Missing) => Some(false),
        Ok(ProgramState::NothingToInstall) => pack.ports_only.then_some(true),
        Ok(ProgramState::Unknown) | Err(_) => None,
    };
    Row {
        kind: match pack.kind {
            PackKind::App => "app",
            PackKind::Emulator => "emulator",
        },
        label: pack.label.clone(),
        platform: pack.platform.clone(),
        family: pack.family.clone().unwrap_or_default(),
        color: pack.color.clone(),
        logo: listed.logo,
        emulator_name: pack.program_name().to_owned(),
        description: pack.description.clone(),
        origin: match listed.origin {
            PackOrigin::Shipped => "shipped",
            PackOrigin::Local => "local",
            PackOrigin::Remote => "ota",
        },
        installed: is_on,
        present,
        version: program.map(|program| program.version(app)).unwrap_or_default(),
        restricted: listed.restricted,
        is_offered: is_offered(&pack),
        is_removed: listed.is_removed,
        id: pack.id.clone(),
    }
}

pub fn is_offered(pack: &Pack) -> bool {
    pack.superseded_by.is_empty()
}

/// Wii has GameCube's emulator, and its pack may leave the install to GameCube's.
pub fn with_program_of(app: &App, pack: &Arc<Pack>) -> Arc<Pack> {
    if pack.install.is_some() || pack.shares_emulator.is_none() {
        return pack.clone();
    }
    packs::owner(app, &pack.id).unwrap_or_else(|| pack.clone())
}

/// None when the grid cannot be read: the grid says so itself.
fn tiles_on_the_grid(app: &App) -> Vec<SystemId> {
    packs::tiles(app).map(|tiles| tiles.iter().map(|tile| tile.id.clone()).collect()).unwrap_or_default()
}

/// The packs whose tile is on the grid.
pub fn on_the_grid(app: &App) -> Result<Vec<Arc<Pack>>> {
    let tiles = tiles_on_the_grid(app);
    let packs = packs::every_pack(app)?.into_iter().map(|listed| listed.pack);
    Ok(packs.filter(|pack| tiles.contains(&SystemId::from(&pack.id))).collect())
}

/// The packs that install a program which is there.
pub fn with_a_program(app: &App) -> Result<Vec<Arc<Pack>>> {
    let packs = packs::every_pack(app)?.into_iter().map(|listed| listed.pack);
    Ok(packs.filter(|pack| super::state_of(app, pack) == ProgramState::Installed).collect())
}

/// The program of each, its settings, its tile. One failure does not stop the others.
pub fn install(run: &mut Run<'_>, asked: &[Arc<Pack>]) -> Result<()> {
    let app = run.app;
    let store = Store::open(&app.paths.emulators())?;
    for (number, pack) in asked.iter().enumerate() {
        run.info(&format!("installing {} ({}/{})", pack.label, number + 1, asked.len()));
        install_one(run, &store, pack);
    }
    // Where the games go, before anybody looks for it.
    for pack in on_the_grid(app)? {
        if let Some(roms) = &pack.roms {
            let folder = roms.dir.clone().unwrap_or_else(|| format!("emu/{}", pack.id));
            fs::create_dir_all(app.paths.roots().data.join(folder))?;
        }
    }
    Ok(())
}

fn install_one(run: &mut Run<'_>, store: &Store, pack: &Arc<Pack>) {
    let (app, id) = (run.app, &pack.id);
    let program = with_program_of(app, pack);
    // Asked first: a setting that was there before this program is the player's.
    let keep = packs::seed_files_present(app, id);
    match programs::install(app, store, &program, &mut |line| run.detail(line)) {
        Ok(done) => run.detail(&format!("OK {}", done.message)),
        // A tile that starts nothing helps nobody.
        Err(error) => return run.fail(id, error.words()),
    }
    if let Err(error) = privileged::apply(app, pack, &mut |line| run.detail(line)) {
        run.fail(id, error.words());
    }
    if let Err(error) = keep.and_then(|keep| packs::write_seed(app, id, &keep)) {
        run.fail(id, format!("its settings could not be written ({})", error.words()));
    }
    let last =
        packs::hooks(app, pack).map(|hooks| hooks.after_install(app, pack, &mut |line| run.detail(line)));
    if let Some(Err(error)) = last {
        return run.fail(id, error.words());
    }
    let why = match packs::add_tiles(app, std::slice::from_ref(id)) {
        Err(error) => error.words(),
        Ok(_) if tiles_on_the_grid(app).contains(&SystemId::from(id)) => return,
        Ok(notes) => {
            let own = notes.iter().find(|note| note.starts_with(&format!("{id}: ")));
            own.or(notes.last()).cloned().unwrap_or_else(|| "nobody said why".into())
        }
    };
    run.fail(id, format!("its tile could not be added ({why})"));
}

/// Takes the tiles off. The games and the saves stay, and so does the program unless `with_files`.
pub fn remove(run: &mut Run<'_>, asked: &[Arc<Pack>], with_files: bool) -> Result<()> {
    let app = run.app;
    let store = Store::open(&app.paths.emulators())?;
    let ids: Vec<PackId> = asked.iter().map(|pack| pack.id.clone()).collect();
    packs::remove_tiles(app, &ids)?;
    let names = if ids.is_empty() {
        "nothing".into()
    } else {
        ids.iter().map(PackId::as_str).collect::<Vec<_>>().join(", ")
    };
    run.info(&format!("off the grid: {names}. Games and saves are kept."));
    if !with_files {
        return Ok(());
    }
    let on_the_grid = on_the_grid(app)?;
    let staying: Vec<Arc<Pack>> = on_the_grid.iter().map(|pack| with_program_of(app, pack)).collect();
    let staying: Vec<&Pack> = staying.iter().map(|pack| &**pack).collect();
    for pack in asked {
        let program = with_program_of(app, pack);
        let first =
            packs::hooks(app, pack).map(|hooks| hooks.before_remove(app, pack, &mut |line| run.detail(line)));
        if let Some(Err(error)) = first {
            run.fail(&pack.id, error.words());
            continue;
        }
        match programs::remove(app, &store, &program, &staying, &mut |line| run.detail(line)) {
            Ok(done) => run.detail(&format!("OK {}", done.message)),
            Err(error) => {
                run.fail(&pack.id, error.words());
                continue;
            }
        }
        if let Err(error) = privileged::undo(app, pack, &on_the_grid, &mut |line| run.detail(line)) {
            run.fail(&pack.id, error.words());
        }
    }
    Ok(())
}

/// The newest version of each program, once. With `is_check`, only says what there is.
pub fn update(run: &mut Run<'_>, asked: &[Arc<Pack>], is_check: bool) -> Result<()> {
    let app = run.app;
    let store = if is_check { None } else { Some(Store::open(&app.paths.emulators())?) };
    let mut seen: Vec<Vec<String>> = Vec::new();
    for pack in asked {
        let program = with_program_of(app, pack);
        // Four consoles run on the same core.
        let names = Program::of(app, &program).map(|program| program.names()).unwrap_or_default();
        if !names.is_empty() && seen.contains(&names) {
            continue;
        }
        seen.push(names);
        match programs::update(app, store.as_ref(), &program, &mut |line| run.detail(line)) {
            Ok(done) => run.info(&done.message),
            Err(error) => run.fail(&pack.id, error.words()),
        }
    }
    Ok(())
}

/// Writes GameCore's own settings again, in place of the player's.
pub fn reconfigure(run: &mut Run<'_>, asked: &[Arc<Pack>]) -> Result<()> {
    let app = run.app;
    let _store = Store::open(&app.paths.emulators())?;
    for pack in asked {
        if super::state_of(app, pack) == ProgramState::Missing {
            run.fail(&pack.id, "it is not installed".into());
            continue;
        }
        match packs::write_seed(app, &pack.id, &[]) {
            Ok(()) => run.info(&format!("{}: GameCore's settings are in place", pack.id)),
            Err(error) => run.fail(&pack.id, error.words()),
        }
    }
    Ok(())
}

/// Whether every file of each program is still there.
pub fn verify(run: &mut Run<'_>, asked: &[Arc<Pack>]) {
    let app = run.app;
    for pack in asked {
        let program = with_program_of(app, pack);
        let found = Program::of(app, &program).and_then(|program| {
            let state = program.state(app);
            Ok((state, program.missing_files(app)?))
        });
        match found {
            Err(error) => run.fail(&pack.id, error.words()),
            Ok((_, files)) if !files.is_empty() => {
                let first = files.first().map(|file| file.display().to_string()).unwrap_or_default();
                let more =
                    if files.len() > 1 { format!(", and {} more", files.len() - 1) } else { String::new() };
                run.fail(&pack.id, format!("{first} is missing{more}"));
            }
            Ok((ProgramState::Missing, _)) => run.fail(&pack.id, "it is not installed".into()),
            // No failure: nothing says that it is gone.
            Ok((ProgramState::Unknown, _)) => {
                run.info(&format!("{}: ? the system could not say whether it is there", pack.id));
            }
            Ok(_) => run.info(&format!("{}: OK", pack.id)),
        }
    }
}
