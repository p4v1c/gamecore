//! The tasks the addons made for themselves, in `\GameCore\Addons`. On a console they start at the sign-in; an
//! application starts and ends them with itself.

use anyhow::Result;

use super::win32::tasks;
use crate::settings::Mode;

const FOLDER: &str = r"\GameCore\Addons";

/// The definition with the trigger this mode wants. `None`: it has it.
fn rewritten(xml: &str, mode: Mode) -> Option<String> {
    let has_trigger = xml.contains("</LogonTrigger>") || xml.contains("</BootTrigger>");
    if has_trigger == (mode == Mode::Console) {
        return None;
    }
    let triggers = match mode {
        Mode::Application => "<Triggers />".to_owned(),
        Mode::Console => {
            let (_, principals) = xml.split_once("<Principals>")?;
            let user = super::task_xml::element(principals, "UserId")?;
            let user = super::task_xml::escape(&user);
            format!(
                "<Triggers><LogonTrigger><Enabled>true</Enabled><UserId>{user}</UserId></LogonTrigger></Triggers>"
            )
        }
    };
    // Windows writes them in one of these ways, or not at all.
    if let Some((before, rest)) = xml.split_once("<Triggers>") {
        let (_, after) = rest.split_once("</Triggers>")?;
        return Some(format!("{before}{triggers}{after}"));
    }
    if xml.contains("<Triggers />") {
        return Some(xml.replacen("<Triggers />", &triggers, 1));
    }
    Some(xml.replacen("<Principals>", &format!("{triggers}<Principals>"), 1))
}

pub fn wrong(mode: Mode) -> Result<Vec<String>> {
    let mut wrong = tasks::list(FOLDER)?;
    wrong.retain(|path| {
        tasks::definition(path).ok().flatten().is_some_and(|xml| rewritten(&xml, mode).is_some())
    });
    Ok(wrong)
}

/// What runs goes on: only the start changes.
pub fn follow(mode: Mode) -> Result<()> {
    for path in tasks::list(FOLDER)? {
        if let Some(xml) = tasks::definition(&path)?.and_then(|xml| rewritten(&xml, mode)) {
            tasks::register(&path, &xml)?;
        }
    }
    Ok(())
}

pub fn start() -> Result<()> {
    each(|path| tasks::run(path).map(drop))
}

/// After an update, which ended them all: those of an application wait for it.
pub fn start_those_of_a_console() -> Result<()> {
    each(|path| {
        let starts = tasks::definition(path)?.is_some_and(|xml| rewritten(&xml, Mode::Console).is_none());
        if starts { tasks::run(path).map(drop) } else { Ok(()) }
    })
}

pub fn stop() -> Result<()> {
    each(|path| if tasks::is_running(path)? { tasks::stop(path) } else { Ok(()) })
}

/// Those of addons whose own uninstall failed.
pub fn remove() -> Result<()> {
    each(tasks::delete)?;
    tasks::delete_folder(FOLDER)
}

/// One that fails does not keep the others.
fn each(action: impl Fn(&str) -> Result<()>) -> Result<()> {
    for path in tasks::list(FOLDER)? {
        if let Err(error) = action(&path) {
            log::warn!("{error:#}");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const AT_SIGN_IN: &str = "<Task><Triggers><LogonTrigger><UserId>PC\\player</UserId></LogonTrigger></Triggers><Principals><Principal><UserId>S-1-5-21-1-2-3-1001</UserId></Principal></Principals></Task>";

    // spec 11 R77
    #[test]
    fn the_addons_of_an_application_wait_for_it() {
        let waiting = rewritten(AT_SIGN_IN, Mode::Application).unwrap();
        assert!(!waiting.contains("LogonTrigger") && waiting.contains("<Principals>"));
        assert_eq!(rewritten(&waiting, Mode::Application), None);
        let back = rewritten(&waiting, Mode::Console).unwrap();
        assert!(back.contains("<LogonTrigger><Enabled>true</Enabled><UserId>S-1-5-21-1-2-3-1001</UserId>"));
        assert_eq!(rewritten(AT_SIGN_IN, Mode::Console), None);
    }

    #[test]
    fn a_definition_without_triggers_gets_one() {
        let bare = "<Task><Principals><Principal><UserId>S-1-5-18</UserId></Principal></Principals></Task>";
        assert!(rewritten(bare, Mode::Console).unwrap().contains("<Triggers><LogonTrigger>"));
    }
}
