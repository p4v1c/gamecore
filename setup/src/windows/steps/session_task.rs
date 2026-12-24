//! What starts GameCore: two tasks and the shortcuts. Spec 11 §1.10.
//!
//! `\GameCore\Session` runs the supervisor with every right of the player, in the player's sign-in: a task asks no
//! question of UAC, which a pad cannot answer. On a console it starts at the sign-in; as an application, when the
//! shortcut asks. `\GameCore\Shell` starts the console's own shell again after an update, without those rights,
//! as Winlogon does at a sign-in.

use std::{
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use platform::Os;

use crate::{
    record::Record,
    settings::{Mode, Settings, is_inside},
    system::{Said, Say, Step},
    update::plan,
    windows::{
        addon_tasks, folders, running,
        task_xml::{Account, TaskXml, Trigger},
        update,
        win32::{
            accounts,
            shell::{Shortcut, public_desktop, write_shortcut},
            tasks,
        },
        windows_account::qualified,
    },
};

pub const SESSION: &str = r"\GameCore\Session";
pub const SHELL: &str = r"\GameCore\Shell";
const FOLDER: &str = r"\GameCore";

pub struct SessionTask;

/// Its short name in the record, its path and what it is.
struct Task<'a> {
    noted_as: &'static str,
    path: &'static str,
    xml: TaskXml<'a>,
}

pub fn session_program(root: &Path) -> PathBuf {
    root.join(r"bin\gamecore-session.exe")
}

fn wanted<'a>(settings: &'a Settings, sid: &'a str, program: &'a Path) -> Vec<Task<'a>> {
    let is_console = settings.mode == Mode::Console;
    let mut all = vec![Task {
        noted_as: "Session",
        path: SESSION,
        xml: TaskXml {
            description: "GameCore: the server and the interface, in the sign-in of the player",
            account: Account::Player { sid, is_elevated: true },
            trigger: is_console.then_some(Trigger::SignIn),
            program,
            arguments: "run",
            folder: &settings.root,
        },
    }];
    if is_console && settings.kiosk {
        all.push(Task {
            noted_as: "Shell",
            path: SHELL,
            xml: TaskXml {
                description: "GameCore: the shell of the console, started again after an update",
                account: Account::Player { sid, is_elevated: false },
                trigger: None,
                program,
                arguments: "shell",
                folder: &settings.root,
            },
        });
    }
    all
}

fn is_there(task: &Task) -> Result<bool> {
    Ok(tasks::definition(task.path)?.is_some_and(|present| task.xml.is(&present)))
}

/// The way back from the desktop, and the way in of an application. Last, what allows a new game of the PC: only
/// a person at the PC can, never the interface.
fn shortcuts() -> [PathBuf; 3] {
    let menu =
        std::env::var_os("ProgramData").map_or_else(|| PathBuf::from(r"C:\ProgramData"), PathBuf::from);
    [
        public_desktop().join("GameCore.lnk"),
        menu.join(r"Microsoft\Windows\Start Menu\Programs\GameCore.lnk"),
        public_desktop().join("GameCore - Games to allow.lnk"),
    ]
}

fn write(path: &Path, root: &Path) -> Result<()> {
    let is_to_allow = path.ends_with("GameCore - Games to allow.lnk");
    let (target, description) = if is_to_allow {
        (root.join(r"install\windows\gamecore-port.cmd"), "Choose which new PC games GameCore may start")
    } else {
        (session_program(root), "Open GameCore")
    };
    let shortcut = Shortcut {
        target: &target,
        arguments: "",
        folder: root,
        icon: &root.join(r"shell\GameCore.exe"),
        description,
    };
    write_shortcut(path, &shortcut)
}

/// Those that are not there, and those the Python edition made, whose target is gone with it.
fn missing_shortcuts(root: &Path) -> Vec<PathBuf> {
    // A shortcut keeps its target in UTF-16 or in one byte for a letter; the name of ours is in both.
    let is_ours = |path: &Path| {
        let name = if path.ends_with("GameCore - Games to allow.lnk") {
            "gamecore-port.cmd"
        } else {
            "gamecore-session.exe"
        };
        let folder = if name.ends_with("cmd") { r"install\windows\" } else { r"bin\" };
        let target = root.join(folder).join(name).to_string_lossy().into_owned();
        let wide: Vec<u8> = target.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let content = fs::read(path).unwrap_or_default();
        contains(&content, &wide) || contains(&content, target.as_bytes())
    };
    shortcuts().into_iter().filter(|path| !is_ours(path)).collect()
}

fn contains(content: &[u8], part: &[u8]) -> bool {
    content.windows(part.len()).any(|window| window == part)
}

/// Read and run, for an account that starts the task without the rights the task has.
fn with_run_right(access: &str, sid: &str) -> Option<String> {
    (!access.contains(&format!(";{sid})"))).then(|| format!("{access}(A;;FRFX;;;{sid})"))
}

pub fn may_run_session(player: &str) -> Result<bool> {
    let sid = accounts::sid_of(&qualified(player))?;
    Ok(tasks::access(SESSION)?.is_some_and(|access| with_run_right(&access, &sid).is_none()))
}

pub fn let_run_session(player: &str) -> Result<()> {
    let sid = accounts::sid_of(&qualified(player))?;
    let access = tasks::access(SESSION)?.with_context(|| format!("there is no task {SESSION}"))?;
    with_run_right(&access, &sid).map_or(Ok(()), |access| tasks::set_access(SESSION, &access))
}

/// Its folder is ours when it made it. Two of its names may be the player's in another install, so no list of a
/// release has them; its updates kept whole versions beside.
fn remove_what_the_python_edition_left(root: &Path, record: &Record) -> Result<()> {
    let made =
        record.step("copy-code-root").and_then(|noted| noted.get("created")).and_then(|it| it.as_str());
    let is_theirs = made.is_some_and(|made| made.eq_ignore_ascii_case(&root.to_string_lossy()));
    let has_games =
        record.setting("DataRoot").is_none_or(|data| is_inside(Os::Windows, Path::new(data), root));
    let (Some(beside), Some(name)) = (root.parent(), root.file_name()) else { return Ok(()) };
    if !is_theirs || has_games {
        return Ok(());
    }
    let name = name.to_string_lossy();
    let is_kept_version = |other: &str| {
        let rest = other.strip_prefix(&*name).unwrap_or_default();
        rest == ".prev" || rest == ".new" || rest.starts_with(".prev-") || rest.starts_with(".failed")
    };
    for entry in fs::read_dir(beside).with_context(|| beside.display().to_string())? {
        let entry = entry?;
        if is_kept_version(&entry.file_name().to_string_lossy()) {
            plan::remove(&entry.path())?;
        }
    }
    plan::remove(&root.join("assets"))?;
    plan::remove(&root.join("config"))
}

impl Step for SessionTask {
    fn name(&self) -> &'static str {
        "register-session-task"
    }

    fn label(&self) -> &'static str {
        "Start of GameCore"
    }

    fn plan(&self, settings: &Settings, _record: &Record) -> Result<Vec<String>> {
        let sid = accounts::sid_of(&qualified(&settings.player))?;
        let program = session_program(&settings.root);
        let mut changes = Vec::new();
        let release = std::env::current_exe().unwrap_or_default().ancestors().nth(2).map(Path::to_owned);
        if [Some(settings.root.clone()), release].iter().flatten().any(|it| folders::has_download_mark(it)) {
            changes.push(format!("remove the download mark from {}", settings.root.display()));
        }
        for task in wanted(settings, &sid, &program) {
            if !is_there(&task)? {
                let when = if task.xml.trigger.is_some() { "at the sign-in" } else { "on demand" };
                changes.push(format!("make the task {} for {}, {when}", task.path, settings.player));
            }
        }
        if settings.mode == Mode::Application {
            if tasks::definition(SHELL)?.is_some() {
                changes.push(format!("remove the task {SHELL}"));
            }
            if !may_run_session(&settings.player)? {
                changes.push(format!("let {} start the task {SESSION}", settings.player));
            }
        }
        for path in addon_tasks::wrong(settings.mode)? {
            changes.push(format!("start the task {path} with GameCore's own"));
        }
        let missing = missing_shortcuts(&settings.root);
        changes.extend(missing.iter().map(|path| format!("make the shortcut {}", path.display())));
        Ok(changes)
    }

    fn apply(&self, settings: &Settings, record: &mut Record, say: Say) -> Result<()> {
        let program = session_program(&settings.root);
        super::need(&program)?;
        let sid = accounts::sid_of(&qualified(&settings.player))?;
        if folders::has_download_mark(&settings.root)
            && let Err(error) = folders::remove_download_mark(&settings.root)
        {
            say(Said::Warning(format!("Windows may question GameCore at its first start: {error:#}")));
        }
        for task in wanted(settings, &sid, &program) {
            if !is_there(&task)? {
                record.note(self.name(), task.noted_as, true)?;
                tasks::register(task.path, &task.xml.text())?;
            }
        }
        if settings.mode == Mode::Application {
            tasks::delete(SHELL)?;
            let_run_session(&settings.player)?;
        }
        addon_tasks::follow(settings.mode)?;
        for path in missing_shortcuts(&settings.root) {
            record.note(self.name(), &path.to_string_lossy(), true)?;
            write(&path, &settings.root)?;
        }
        Ok(())
    }

    fn undo(&self, record: &Record, _say: Say) -> Result<()> {
        update::let_winlogon_restart_the_shell()?;
        if let Some(noted) = super::noted(record, self.name()) {
            for path in shortcuts() {
                if noted.contains_key(&*path.to_string_lossy()) && path.exists() {
                    fs::remove_file(&path).with_context(|| path.display().to_string())?;
                }
            }
        }
        // The last one is of an update whose way back failed.
        for path in [SHELL, SESSION, update::GUARD_TASK] {
            tasks::delete(path)?;
        }
        addon_tasks::remove()?;
        if let Some(root) = record.setting("CodeRoot") {
            running::end_all(Path::new(root))?;
            remove_what_the_python_edition_left(Path::new(root), record)?;
        }
        let _ = tasks::delete_folder(FOLDER);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::windows::tests::{record_of, settings};

    const SID: &str = "S-1-5-21-1-2-3-1001";

    // spec 11 R77
    #[test]
    fn an_application_starts_when_asked_and_a_console_at_the_sign_in() {
        let mut settings = settings();
        let program = session_program(&settings.root);
        let tasks = wanted(&settings, SID, &program);
        assert_eq!(tasks.iter().map(|task| task.noted_as).collect::<Vec<_>>(), ["Session", "Shell"]);
        assert!(tasks[0].xml.trigger.is_some() && tasks[1].xml.trigger.is_none());
        settings.mode = Mode::Application;
        let tasks = wanted(&settings, SID, &program);
        assert!(tasks.len() == 1 && tasks[0].xml.trigger.is_none());
    }

    #[test]
    fn the_right_to_run_is_given_once() {
        let access = "D:P(A;;FA;;;BA)(A;;FA;;;SY)";
        let given = with_run_right(access, SID).unwrap();
        assert_eq!(given, format!("{access}(A;;FRFX;;;{SID})"));
        assert_eq!(with_run_right(&given, SID), None);
    }

    // spec 11 R101
    #[test]
    fn nothing_of_the_python_edition_outlives_the_uninstall() {
        let place = tempfile::tempdir().unwrap();
        let root = place.path().join("GameCore");
        let ours = ["GameCore/config/themes", "GameCore/assets", "GameCore.prev", "GameCore.failed-2026"];
        let kept = ["GameCore/mine", "GameCore Curtain", "GameCore.backup"];
        for folder in ours.iter().chain(&kept) {
            fs::create_dir_all(place.path().join(folder)).unwrap();
        }
        let record = |made: &Path, data: &Path| {
            let noted = serde_json::json!({
                "copy-code-root": { "created": made }, "settings": { "CodeRoot": root, "DataRoot": data }
            });
            record_of(place.path(), &noted.to_string())
        };
        let there = |folder: &&str| place.path().join(folder).exists();
        // The folder of somebody else, and one that holds the games.
        for (made, data) in [(place.path(), place.path()), (&root, &root)] {
            remove_what_the_python_edition_left(&root, &record(made, data)).unwrap();
            assert!(ours.iter().all(&there));
        }
        remove_what_the_python_edition_left(&root, &record(&root, place.path())).unwrap();
        assert!(!ours.iter().any(&there) && kept.iter().all(there));
    }
}
