//! Who may write in the player's folder: the player, and no other account of this PC. What is in it runs with
//! every right, and `config\` holds the key of the web sign-in.

use std::{path::Path, time::Duration};

use anyhow::Result;

use super::values::to_note;
use crate::{
    record::Record,
    settings::{Settings, is_inside},
    system::{Say, Step},
    windows::{
        access,
        folders::{give, root_of},
        steps::tool,
        win32::{
            accounts,
            registry::{self, Data},
            rights,
        },
        windows_account::{Profile, qualified},
    },
};

const RIGHTS: &str = "rights";
const ONEDRIVE: &str = r"HKLM:\SOFTWARE\Policies\Microsoft\OneDrive";
/// Its offer to back up the folders of the player would upload every game and move the folder.
const NO_BACKUP: &str = "KFMBlockOptIn";
const LONG: Duration = Duration::from_secs(1800);

pub struct DataRights;

fn is_shared(folder: &Path) -> Result<bool> {
    Ok(folder.exists()
        && rights::are_kept_on(&root_of(folder))
        && access::is_shared(&rights::access(folder)?))
}

fn is_granted(settings: &Settings) -> Result<bool> {
    if !settings.data.exists() || !rights::are_kept_on(&root_of(&settings.data)) {
        // `data-folder` makes it and gives it to the player.
        return Ok(true);
    }
    let sid = accounts::sid_of(&qualified(&settings.player))?;
    Ok(access::may_modify(&rights::access(&settings.data)?, &sid))
}

fn onedrive_may_take_it(settings: &Settings) -> Result<bool> {
    let documents = Profile::of(&settings.player).ok().and_then(|profile| profile.documents());
    let policy = registry::read(ONEDRIVE, NO_BACKUP)?;
    Ok(documents.is_some_and(|documents| may_be_moved(&settings.data, &documents, policy.as_ref())))
}

fn may_be_moved(data: &Path, documents: &Path, policy: Option<&Data>) -> bool {
    is_inside(platform::Os::Windows, data, documents) && policy != Some(&1.into())
}

impl Step for DataRights {
    fn name(&self) -> &'static str {
        "create-data-root"
    }

    fn label(&self) -> &'static str {
        "Rights on the folder of the games"
    }

    fn plan(&self, settings: &Settings, _record: &Record) -> Result<Vec<String>> {
        let folder = settings.data.display();
        let mut changes = Vec::new();
        if !is_granted(settings)? {
            changes.push(format!("let {} write in {folder}", settings.player));
        }
        if is_shared(&settings.data)? {
            changes.push(format!("keep the other accounts of this PC out of {folder}"));
        }
        if onedrive_may_take_it(settings)? {
            changes.push("keep OneDrive from taking Documents, where the games are".to_owned());
        }
        Ok(changes)
    }

    fn apply(&self, settings: &Settings, record: &mut Record, _say: Say) -> Result<()> {
        let was_shared = is_shared(&settings.data)?;
        if was_shared {
            record.note(self.name(), RIGHTS, rights::access(&settings.data)?)?;
        }
        // Before the others lose theirs: the player may have had it as one of them only.
        give(&settings.data, &qualified(&settings.player))?;
        if was_shared {
            let folder = settings.data.to_string_lossy();
            tool("icacls.exe", &[&folder, "/inheritance:d", "/Q"], LONG)?;
            tool(
                "icacls.exe",
                &[&folder, "/remove:g", "*S-1-1-0", "*S-1-5-11", "*S-1-5-32-545", "/Q"],
                LONG,
            )?;
        }
        if onedrive_may_take_it(settings)? {
            record.note(self.name(), NO_BACKUP, to_note(registry::read(ONEDRIVE, NO_BACKUP)?))?;
            registry::write(ONEDRIVE, NO_BACKUP, &1.into())?;
        }
        Ok(())
    }

    fn undo(&self, record: &Record, _say: Say) -> Result<()> {
        let Some(noted) = super::noted(record, self.name()) else { return Ok(()) };
        if let Some(before) = noted.get(NO_BACKUP) {
            registry::put_back(ONEDRIVE, NO_BACKUP, before)?;
        }
        let folder = record.setting("DataRoot").map(Path::new).filter(|folder| folder.exists());
        if let (Some(before), Some(folder)) = (noted.get(RIGHTS).and_then(|it| it.as_str()), folder) {
            rights::set(folder, before)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec 11 R31
    #[test]
    fn onedrive_makes_no_offer_when_the_games_are_in_documents() {
        let documents = Path::new(r"C:\Users\player\Documents");
        let games = Path::new(r"C:\Users\player\Documents\GameCore");
        assert!(may_be_moved(games, documents, None));
        assert!(may_be_moved(games, documents, Some(&0.into())));
        assert!(!may_be_moved(games, documents, Some(&1.into())));
        assert!(!may_be_moved(Path::new(r"D:\Games"), documents, None));
    }
}
