//! What a player had in Eden, which ran the Switch in the first versions for Linux: its keys, its firmware and
//! the saves, which are nowhere else. Copied to Ryujinx; Eden is never written.
//!
//! `nand/user/save/0000000000000000/<user>/<title>/`: the user is his 16 bytes as two numbers, the second one
//! first; zeros are the console itself.
//!
//! A save Ryujinx has already is never touched. Each one is copied once: deleted in Ryujinx, it stays so.

use std::{
    collections::BTreeSet,
    fs,
    io::{self, ErrorKind},
    path::{Path, PathBuf},
};

use platform::files;
use serde_json::{Value, json};

use super::{
    firmware::{REGISTERED, installed, remove},
    read_json,
    save_index::{ACCOUNT, DEVICE, INDEX, Index, NOBODY, SAVES, User, key, write_extra_data},
};
use crate::{
    App,
    foundation::{Error, errors::Result, worker::Deadline},
};

const EDEN: &str = "dev.eden_emu.eden";
const EMULATORS: [&str; 3] = [EDEN, "app.ryujinx.Ryujinx", "io.github.ryubing.Ryujinx"];
const EDEN_SAVES: &str = "nand/user/save";
const EDEN_FIRMWARE: &str = "nand/system/Contents/registered";
const EDEN_USERS: &str = "nand/system/save/8000000000000010/su/avators/profiles.dat";
/// Of `profiles.dat`: a head, then the players, each starting with his id.
const USERS_HEAD: usize = 0x10;
const USER: usize = 0xC8;
const MAX_USERS: usize = 8;
/// Eden's own note of a size. Ryujinx has its own.
const SIZE_FILE: &str = ".yuzu_save_size";
/// The saves already copied, beside the index: it follows the player.
const MARKER: &str = "gamecore-eden-import.json";
/// Held by who copies. Not in the folders of a player, which change places.
const LOCK: &str = "bis/gamecore-eden-import.lock";
/// The saves of the first player, put aside while those of another were in their place.
const PUT_ASIDE: &str = "save.gamecore-primary";
/// Those of another player, in his folder of this console.
const OF_PROFILE: &str = "save";
const TOO_LATE: &str = "no time left: the rest at the next start";

pub struct Note {
    pub text: String,
    pub is_copy: bool,
}

impl From<String> for Note {
    fn from(text: String) -> Self {
        Self { text, is_copy: false }
    }
}

struct Save {
    title: u64,
    user: User,
    kind: u8,
    folder: PathBuf,
}

/// `None`: Eden was never on this PC.
fn eden_of(app: &App) -> Option<PathBuf> {
    let eden = app.paths.roots().home.join(".var/app").join(EDEN).join("data/eden");
    eden.is_dir().then_some(eden)
}

/// The keys and the firmware, where Ryujinx has none.
pub fn import_system_files(app: &App, ryujinx: &Path) -> Result<Vec<String>> {
    let Some(eden) = eden_of(app) else { return Ok(Vec::new()) };
    let mut notes = Vec::new();
    for name in ["prod.keys", "title.keys"] {
        let (from, to) = (eden.join("keys").join(name), ryujinx.join("system").join(name));
        if from.is_file() && !to.exists() {
            fs::create_dir_all(ryujinx.join("system"))?;
            files::copy_file(&from, &to)?;
            notes.push(format!("{name}: copied from Eden"));
        }
    }
    let (from, to) = (eden.join(EDEN_FIRMWARE), ryujinx.join(REGISTERED));
    let count = installed(&from)?.len();
    if count > 0 && !installed(&to)?.is_empty() {
        notes.push("firmware: Ryujinx has its own, that of Eden is left alone".into());
    } else if count > 0 {
        // Both have the same form. Under another name until it is whole.
        let staged = to.with_file_name("registered.gamecore-tmp");
        remove(&staged)?;
        copy_folder(&from, &staged)?;
        if to.is_dir() {
            fs::remove_dir(&to)?;
        }
        files::replace_file(&staged, &to)?;
        notes.push(format!("firmware: {count} files copied from Eden"));
    }
    Ok(notes)
}

/// The saves of who plays now that Ryujinx does not have.
///
/// Those of every game at once: which title a file holds is known only once it is deciphered. After the first
/// time this only reads.
pub fn import_saves(app: &App, ryujinx: &Path, deadline: &Deadline) -> Result<Vec<Note>> {
    let Some(eden) = eden_of(app) else { return Ok(Vec::new()) };
    let from = saves_of_player(ryujinx, &eden, &app.paths.profile_saves())?;
    copy_saves(ryujinx, &from, &eden.join(EDEN_USERS), deadline, &|| {
        Ok(app.machine.programs.running_apps()?)
    })
}

/// The saves of Eden that belong to whoever those of Ryujinx belong to now.
fn saves_of_player(ryujinx: &Path, eden: &Path, profiles: &Path) -> Result<PathBuf> {
    let saves = ryujinx.join(SAVES);
    if files::is_link(&saves) {
        let target = files::link_target(&saves)?;
        if let Some(folder) = target.parent().filter(|folder| folder.starts_with(profiles)) {
            return Ok(folder.join(OF_PROFILE));
        }
    }
    let own = eden.join(EDEN_SAVES);
    let aside = own.with_file_name(PUT_ASIDE);
    if aside.is_dir() {
        return Ok(aside);
    }
    if files::is_link(&own) {
        return Err(Error::conflict("nobody can tell whose saves they are"));
    }
    Ok(own)
}

fn copy_saves(
    ryujinx: &Path,
    from: &Path,
    users: &Path,
    deadline: &Deadline,
    running: &dyn Fn() -> Result<Vec<String>>,
) -> Result<Vec<Note>> {
    let (saves, mut notes) = saves_in(from, &users_in(users)?, ryujinx)?;
    // Lost, it costs a save the player had deleted, which comes back.
    let marker = ryujinx.join(INDEX).join(MARKER);
    let done = read_json(&marker).ok().flatten();
    let done = done.as_ref().and_then(|done| done.get("imported")).and_then(Value::as_array);
    let mut done: BTreeSet<String> =
        done.into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect();
    let name = |save: &Save| format!("{:016X}:{}", save.title, save.kind);
    let left: Vec<Save> = saves.into_iter().filter(|save| !done.contains(&name(save))).collect();
    if left.is_empty() {
        return Ok(Vec::new());
    }
    let mut index = Index::read(ryujinx)?;
    if deadline.commit(|| ()).is_none() {
        notes.push(TOO_LATE.to_owned().into());
        return Ok(notes);
    }
    is_free(running)?;
    // An install and a launch can both be here, and `gamecore emu` is another program than the server.
    let lock = ryujinx.join(LOCK);
    fs::create_dir_all(lock.parent().unwrap_or(ryujinx))?;
    let lock = files::open_lock(&lock)?;
    lock.try_lock().map_err(|_| Error::conflict("they are being copied by an install"))?;
    let leads_to = || [SAVES, INDEX].map(|place| files::link_target(&ryujinx.join(place)).ok());
    let place = leads_to();
    for save in left {
        let (name, key) = (name(&save), key(save.title, &save.user, save.kind));
        if index.has(&key) {
            notes.push(format!("{name}: Ryujinx has its own save, that of Eden is left alone").into());
            done.insert(name);
            deadline.commit(|| remember(&marker, &done)).transpose()?;
            continue;
        }
        let staged = index.saves.join(format!("{:016X}-{}.gamecore-tmp", save.title, save.kind));
        let copied = remove(&staged)
            .and_then(|()| copy_folder(&save.folder, &staged.join("0")))
            .map_err(Error::from)
            .and_then(|()| write_extra_data(&staged, &key, save.title, 0));
        // The copy took its time: a game may have started, for another player too, and changed the index.
        let added = copied.map(|()| {
            deadline.commit(|| {
                is_free(running)?;
                if leads_to() != place {
                    return Err(Error::conflict("another player started a game"));
                }
                index = Index::read(ryujinx)?;
                let id = index.next_id()?;
                if index.has(&key) {
                    return Err(Error::conflict("Ryujinx has just made its own"));
                }
                files::replace_file(&staged, &index.saves.join(format!("{id:016x}")))?;
                index.add(key, id)?;
                done.insert(name.clone());
                remember(&marker, &done)?;
                Ok(id)
            })
        });
        match added.map(Option::transpose).and_then(|added| added) {
            Ok(Some(id)) => notes.push(Note {
                text: format!("{name}: copied from {} as {id:016x}", save.folder.display()),
                is_copy: true,
            }),
            Ok(None) => {
                remove(&staged)?;
                notes.push(TOO_LATE.to_owned().into());
                break;
            }
            Err(error) => {
                remove(&staged)?;
                return Err(error);
            }
        }
    }
    Ok(notes)
}

/// The saves are in use while one of the two runs. Not to know is not to know that nothing runs.
fn is_free(running: &dyn Fn() -> Result<Vec<String>>) -> Result<()> {
    match running()?.iter().find(|app| EMULATORS.contains(&app.as_str())) {
        Some(app) => {
            Err(Error::conflict(format!("{} is running", if app == EDEN { "Eden" } else { "Ryujinx" })))
        }
        None => Ok(()),
    }
}

fn remember(marker: &Path, done: &BTreeSet<String>) -> Result<()> {
    let text = serde_json::to_vec_pretty(&json!({"imported": done})).map_err(anyhow::Error::from)?;
    files::write_atomically(marker, &text)?;
    Ok(())
}

/// The players Eden knows.
fn users_in(profiles: &Path) -> Result<Vec<User>> {
    let bytes = match files::read_shared(profiles) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        bytes => bytes?,
    };
    let rows = bytes.get(USERS_HEAD..).unwrap_or_default().chunks(USER).take(MAX_USERS);
    let users = rows.filter_map(|row| User::try_from(row.get(..16)?).ok());
    Ok(users.filter(|user| *user != NOBODY).collect())
}

/// The player of Ryujinx, by the two numbers of his id.
fn ryujinx_user(ryujinx: &Path) -> Result<User> {
    let unreadable = || Error::conflict("the list of Ryujinx's players cannot be read");
    let profiles = read_json(&ryujinx.join("system/Profiles.json")).map_err(|_| unreadable())?;
    let last = profiles.as_ref().map(|profiles| profiles.get("last_opened").and_then(Value::as_str));
    match last {
        // The one Ryujinx makes the first time.
        None => Ok(user_of(1, 0)),
        Some(id) => id.and_then(two_numbers).map(|(low, high)| user_of(low, high)).ok_or_else(unreadable),
    }
}

fn user_of(low: u64, high: u64) -> User {
    (u128::from(low) | u128::from(high) << 64).to_le_bytes()
}

fn two_numbers(text: &str) -> Option<(u64, u64)> {
    let number = |part: Option<&str>| u64::from_str_radix(part?, 16).ok();
    (text.len() == 32).then_some(())?;
    Some((number(text.get(..16))?, number(text.get(16..))?))
}

/// The saves that can be copied, and a remark for each folder left out.
///
/// With several players in Eden, nobody can tell which one plays in Ryujinx: only the saves of the console are
/// copied then.
fn saves_in(from: &Path, users: &[User], ryujinx: &Path) -> Result<(Vec<Save>, Vec<Note>)> {
    let (mut saves, mut notes) = (Vec::new(), Vec::new());
    for folder in folders_in(&from.join("0000000000000000"))? {
        let written = name_of(&folder);
        let Some((high, low)) = two_numbers(&written) else {
            notes.push(format!("{written}: not the folder of a player, left out").into());
            continue;
        };
        let user = user_of(low, high);
        let (kind, user) = if user == NOBODY {
            (DEVICE, NOBODY)
        } else if users == [user] {
            (ACCOUNT, ryujinx_user(ryujinx)?)
        } else {
            let why = if users.contains(&user) { "Eden has several players" } else { "not a player of Eden" };
            notes.push(format!("{written}: {why}, left out").into());
            continue;
        };
        for folder in folders_in(&folder)? {
            let Ok(title) = u64::from_str_radix(&name_of(&folder), 16) else { continue };
            if has_data(&folder)? {
                saves.push(Save { title, user, kind, folder });
            }
        }
    }
    Ok((saves, notes))
}

fn name_of(folder: &Path) -> String {
    folder.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

/// In the order of their names. None in a folder that is not there.
fn folders_in(folder: &Path) -> io::Result<Vec<PathBuf>> {
    let entries = match fs::read_dir(folder) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        entries => entries?.collect::<io::Result<Vec<_>>>()?,
    };
    let mut folders: Vec<PathBuf> =
        entries.iter().map(fs::DirEntry::path).filter(|path| path.is_dir()).collect();
    folders.sort();
    Ok(folders)
}

fn has_data(folder: &Path) -> io::Result<bool> {
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let is_folder = entry.file_type()?.is_dir();
        if if is_folder { has_data(&entry.path())? } else { entry.file_name() != SIZE_FILE } {
            return Ok(true);
        }
    }
    Ok(false)
}

fn copy_folder(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let to = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_folder(&entry.path(), &to)?;
        } else if entry.file_name() != SIZE_FILE {
            files::copy_file(&entry.path(), &to)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{
        super::save_index::tests::{by_title, forget},
        *,
    };

    const FIFA: u64 = 0x0100_2160_1447_2000;
    const MK8: u64 = 0x0100_1520_0002_2000;
    const ACNH: u64 = 0x0100_6F80_0232_6000;
    const PLAYER: &str = "00000000000000000000000000000001";
    const CONSOLE: &str = "00000000000000000000000000000000";

    fn write(path: &Path, bytes: &[u8]) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        files::write_atomically(path, bytes).unwrap();
    }

    /// A PC with both emulators, and the saves of three games in Eden.
    struct Pc {
        folder: tempfile::TempDir,
        ryujinx: PathBuf,
        eden: PathBuf,
    }

    impl Pc {
        fn new(users: &[User]) -> Self {
            let folder = tempfile::tempdir().unwrap();
            let (ryujinx, eden) = (folder.path().join("Ryujinx"), folder.path().join("eden"));
            let mut profiles = vec![0; USERS_HEAD + MAX_USERS * USER];
            for (at, user) in users.iter().enumerate() {
                profiles[USERS_HEAD + at * USER..][..16].copy_from_slice(user);
            }
            write(&eden.join(EDEN_USERS), &profiles);
            for (user, title, file, text) in [
                (PLAYER, FIFA, "SaveData", "fifa"),
                (PLAYER, FIFA, "sub/Settings", "s"),
                (PLAYER, MK8, "userdata.dat", "of the player"),
                (CONSOLE, MK8, "ghosts.dat", "of the console"),
                (CONSOLE, ACNH, "main.dat", "island"),
                (CONSOLE, ACNH, SIZE_FILE, "size"),
                // Eden made this one with the two numbers the other way round, and nothing in it.
                ("00000000000000010000000000000000", FIFA, SIZE_FILE, "size"),
            ] {
                let saves = eden.join(EDEN_SAVES).join(CONSOLE.get(..16).unwrap());
                write(&saves.join(user).join(format!("{title:016X}")).join(file), text.as_bytes());
            }
            Self { folder, ryujinx, eden }
        }

        fn copy_from(&self, from: &Path, deadline: &Deadline, running: &[&str]) -> Result<Vec<Note>> {
            let running = || Ok(running.iter().map(|app| (*app).to_owned()).collect());
            copy_saves(&self.ryujinx, from, &self.eden.join(EDEN_USERS), deadline, &running)
        }

        fn copy(&self) -> Vec<Note> {
            self.copy_from(&self.eden.join(EDEN_SAVES), &soon(), &["org.other.App"]).unwrap()
        }

        fn titles(&self) -> Vec<(u64, u8)> {
            by_title(&self.ryujinx).into_iter().map(|(title, _)| title).collect()
        }

        fn save(&self, title: u64, kind: u8) -> PathBuf {
            by_title(&self.ryujinx).into_iter().find(|(key, _)| *key == (title, kind)).unwrap().1
        }
    }

    fn soon() -> Deadline {
        Deadline::after(Duration::from_secs(60))
    }

    /// Every file of a folder, and what is in it.
    fn tree(folder: &Path) -> Vec<(PathBuf, Vec<u8>)> {
        let mut files = Vec::new();
        for entry in fs::read_dir(folder).unwrap().flatten() {
            if entry.path().is_dir() {
                files.extend(tree(&entry.path()));
            } else {
                files.push((entry.path(), fs::read(entry.path()).unwrap()));
            }
        }
        files.sort();
        files
    }

    fn copies(notes: &[Note]) -> usize {
        notes.iter().filter(|note| note.is_copy).count()
    }

    #[test]
    fn every_save_is_copied_once_as_ryujinx_makes_them_and_eden_stays_as_it_is() {
        let pc = Pc::new(&[user_of(1, 0)]);
        let eden = tree(&pc.eden);
        let notes = pc.copy();
        assert_eq!(copies(&notes), 4);
        assert!(notes.iter().any(|note| note.text.contains("not a player of Eden")));
        assert_eq!(pc.titles(), [(MK8, ACCOUNT), (MK8, DEVICE), (FIFA, ACCOUNT), (ACNH, DEVICE)]);

        let fifa = pc.save(FIFA, ACCOUNT);
        assert_eq!(fs::read(fifa.join("0/sub/Settings")).unwrap(), b"s");
        assert_eq!(fs::read(pc.save(MK8, DEVICE).join("0/ghosts.dat")).unwrap(), b"of the console");
        assert!(!pc.save(ACNH, DEVICE).join("0").join(SIZE_FILE).exists());
        let extra = fs::read(fifa.join("ExtraData0")).unwrap();
        assert_eq!(extra, fs::read(fifa.join("ExtraData1")).unwrap());
        assert_eq!((extra.len(), &extra[..8]), (0x200, &FIFA.to_le_bytes()[..]));
        assert_eq!((&extra[8..24], extra[0x20]), (&user_of(1, 0)[..], ACCOUNT));
        assert_eq!(extra[0x40..0x48], FIFA.to_le_bytes(), "the owner");
        assert_eq!(fs::read(pc.ryujinx.join(INDEX).join("0/lastPublishedId")).unwrap(), 4_u64.to_le_bytes());

        let ryujinx = tree(&pc.ryujinx);
        assert!(pc.copy().is_empty());
        assert!(tree(&pc.ryujinx) == ryujinx, "the second start changes nothing");
        assert!(tree(&pc.eden) == eden);

        // The player deletes one in Ryujinx.
        forget(&pc.ryujinx, ACNH);
        assert_eq!(copies(&pc.copy()), 0);
        assert!(!pc.titles().contains(&(ACNH, DEVICE)));
    }

    #[test]
    fn a_save_of_ryujinx_is_never_replaced() {
        let pc = Pc::new(&[user_of(1, 0)]);
        let own = pc.ryujinx.join(SAVES).join("0000000000000001");
        write(&own.join("0/SaveData"), b"played in Ryujinx");
        Index::read(&pc.ryujinx).unwrap().add(key(FIFA, &user_of(1, 0), ACCOUNT), 1).unwrap();
        let notes = pc.copy();
        assert_eq!((copies(&notes), pc.save(FIFA, ACCOUNT)), (3, own.clone()));
        assert_eq!(fs::read(own.join("0/SaveData")).unwrap(), b"played in Ryujinx");
        assert!(notes.iter().any(|note| note.text.contains("has its own save")));
        assert!(pc.copy().is_empty(), "it is said once");
    }

    #[test]
    fn a_save_goes_to_the_player_of_ryujinx_and_to_nobody_when_eden_has_several() {
        let pc = Pc::new(&[user_of(1, 0)]);
        let profiles = json!({"profiles": [], "last_opened": "00000000000000020000000000000003"});
        write(&pc.ryujinx.join("system/Profiles.json"), profiles.to_string().as_bytes());
        pc.copy();
        let extra = fs::read(pc.save(FIFA, ACCOUNT).join("ExtraData0")).unwrap();
        assert_eq!(extra[8..24], user_of(2, 3));

        let pc = Pc::new(&[user_of(1, 0), user_of(7, 9)]);
        assert!(pc.copy().iter().any(|note| note.text.contains("several players")));
        assert_eq!(pc.titles(), [(MK8, DEVICE), (ACNH, DEVICE)]);
    }

    #[test]
    fn nothing_is_written_too_late_while_an_emulator_runs_or_over_what_cannot_be_read() {
        let pc = Pc::new(&[user_of(1, 0)]);
        let from = pc.eden.join(EDEN_SAVES);
        let late = pc.copy_from(&from, &Deadline::after(Duration::ZERO), &[]).unwrap();
        assert_eq!(late.last().unwrap().text, TOO_LATE);
        for app in EMULATORS {
            let error = pc.copy_from(&from, &soon(), &[app]).err().unwrap();
            assert!(error.words().ends_with(" is running"));
        }
        let unknown = || Err(Error::conflict("Flatpak does not answer"));
        assert!(copy_saves(&pc.ryujinx, &from, &pc.eden.join(EDEN_USERS), &soon(), &unknown).is_err());
        assert!(!pc.ryujinx.exists());

        for (file, text) in [("system/Profiles.json", "{"), ("system/Profiles.json", "{}")] {
            write(&pc.ryujinx.join(file), text.as_bytes());
            assert!(pc.copy_from(&from, &soon(), &[]).is_err(), "{text}");
        }
        fs::remove_dir_all(&pc.ryujinx).unwrap();
        write(&pc.ryujinx.join(INDEX).join("0/imkvdb.arc"), b"garbage");
        assert!(pc.copy_from(&from, &soon(), &[]).is_err());
        assert!(!pc.ryujinx.join(SAVES).exists());
    }

    /// An install copies for minutes and refuses no launch.
    #[test]
    fn a_game_that_starts_during_the_copy_loses_nothing() {
        use std::cell::Cell;
        let start = |during: &dyn Fn(&Pc) -> Vec<String>| {
            let (pc, asked) = (Pc::new(&[user_of(1, 0)]), Cell::new(0));
            // Asked first before the copy, then before each save is put in place.
            let running = || {
                asked.set(asked.get() + 1);
                Ok(if asked.get() == 3 { during(&pc) } else { vec![] })
            };
            let (from, users) = (pc.eden.join(EDEN_SAVES), pc.eden.join(EDEN_USERS));
            let copied =
                copy_saves(&pc.ryujinx, &from, &users, &soon(), &running).map(|notes| copies(&notes));
            (pc, copied)
        };
        const OTHER: u64 = 0x0100_0000_0001_0000;
        // Played and closed between two saves.
        let (pc, copied) = start(&|pc| {
            let mut index = Index::read(&pc.ryujinx).unwrap();
            let id = index.next_id().unwrap();
            write(&index.saves.join(format!("{id:016x}/0/SaveData")), b"new");
            index.add(key(OTHER, &user_of(1, 0), ACCOUNT), id).unwrap();
            vec![]
        });
        assert_eq!(copied.unwrap(), 4);
        assert_eq!(pc.titles().len(), 5);
        assert_eq!(fs::read(pc.save(OTHER, ACCOUNT).join("0/SaveData")).unwrap(), b"new");

        // Still played.
        let (pc, copied) = start(&|_| vec!["io.github.ryubing.Ryujinx".into()]);
        assert!(copied.is_err());
        assert_eq!(pc.titles().len(), 1);
        assert_eq!(copies(&pc.copy()), 3, "the rest comes later");

        // By another player, whose folders are there now.
        let (pc, copied) = start(&|pc| {
            for place in [SAVES, INDEX] {
                let (place, louis) = (pc.ryujinx.join(place), pc.folder.path().join("louis").join(place));
                files::replace_file(&place, &place.with_extension("first")).unwrap();
                fs::create_dir_all(&louis).unwrap();
                files::link_dir(&place, &louis).unwrap();
            }
            vec![]
        });
        assert!(copied.is_err());
        assert!(tree(&pc.folder.path().join("louis")).is_empty());

        // Two at once.
        let pc = Pc::new(&[user_of(1, 0)]);
        fs::create_dir_all(pc.ryujinx.join("bis")).unwrap();
        let other = files::open_lock(&pc.ryujinx.join(LOCK)).unwrap();
        other.try_lock().unwrap();
        assert!(pc.copy_from(&pc.eden.join(EDEN_SAVES), &soon(), &[]).is_err());
    }

    #[test]
    fn each_profile_gets_the_saves_it_had() {
        let pc = Pc::new(&[user_of(1, 0)]);
        let profiles = pc.folder.path().join("profile-saves");
        let from = |pc: &Pc| saves_of_player(&pc.ryujinx, &pc.eden, &profiles);
        let own = pc.eden.join(EDEN_SAVES);
        assert_eq!(from(&pc).unwrap(), own, "the first player");

        // Louis plays: his folders are in the place of those of Ryujinx.
        let louis = profiles.join("b40883f1e311c269/switch");
        write(
            &louis.join("save").join(&CONSOLE[..16]).join(PLAYER).join(format!("{FIFA:016X}/SaveData")),
            b"louis",
        );
        for (name, place) in [("user-save", SAVES), ("save-index", INDEX)] {
            fs::create_dir_all(louis.join(name)).unwrap();
            fs::create_dir_all(pc.ryujinx.join(place).parent().unwrap()).unwrap();
            files::link_dir(&pc.ryujinx.join(place), &louis.join(name)).unwrap();
        }
        assert_eq!(from(&pc).unwrap(), louis.join("save"));
        assert_eq!(copies(&pc.copy_from(&louis.join("save"), &soon(), &[]).unwrap()), 1);
        assert_eq!(fs::read(louis.join("user-save/0000000000000001/0/SaveData")).unwrap(), b"louis");
        assert!(louis.join("save-index/0/imkvdb.arc").is_file());
        for place in [SAVES, INDEX] {
            files::unlink_dir(&pc.ryujinx.join(place)).unwrap();
        }

        // Eden was cut while another player was in it.
        let aside = own.with_file_name(PUT_ASIDE);
        files::replace_file(&own, &aside).unwrap();
        files::link_dir(&own, &louis).unwrap();
        assert_eq!(from(&pc).unwrap(), aside);
        files::replace_file(&aside, &pc.folder.path().join("lost")).unwrap();
        assert!(from(&pc).is_err());
    }
}
