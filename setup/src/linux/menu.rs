//! GameCore in the menu of the desktop, for every account, and what goes in the player's own folder.

use std::time::Duration;

use anyhow::Result;
use serde_json::Value;

use super::{
    account,
    file_steps::{FileStep, text},
    pc::Pc,
    written::Wanted,
};
use crate::{
    command::command,
    record::Record,
    settings::{Mode, Settings},
    system::{Say, Step},
};

const ICON: &str = "/usr/local/share/icons/hicolor/256x256/apps/gamecore.png";

pub fn menu(pc: &Pc) -> FileStep {
    FileStep {
        pc: pc.clone(),
        name: "menu",
        label: "Menu",
        is_core: false,
        is_console_only: false,
        files: |_, _| {
            Ok(vec![
                Wanted::new("/usr/local/share/applications/gamecore.desktop", text!("gamecore.desktop")),
                Wanted::new(ICON, include_bytes!("../../../frontend/src/assets/logo.png").as_slice()),
            ])
        },
        // The desktops look at these folders by themselves.
        tell: |_, _| Ok(()),
    }
}

/// The one the edition before wrote in the player's menu would win over ours.
const PUT_ICON: &str = r#"cd "$HOME" || exit 1
rm -f .local/share/applications/gamecore.desktop
desktop=$(xdg-user-dir DESKTOP 2>/dev/null)
[ -n "$desktop" ] || desktop=$HOME/Desktop
# Its answer when the account wants none.
[ "$desktop" != "$HOME" ] || exit 0
mkdir -p "$desktop" && cp /usr/local/share/applications/gamecore.desktop "$desktop/GameCore.desktop" || exit 1
chmod 755 "$desktop/GameCore.desktop"
gio set "$desktop/GameCore.desktop" metadata::trusted true 2>/dev/null || true"#;

/// The package starts it with every desktop, where KWin draws already.
const HIDE_PICOM: &str = r#"file=$HOME/.config/autostart/picom.desktop
[ ! -e "$file" ] || exit 0
mkdir -p "$HOME/.config/autostart" || exit 1
printf '[Desktop Entry]\nType=Application\nName=Picom\nComment=Switched off by GameCore\nHidden=true\n' > "$file""#;

/// spec 11 R105: these names, which only GameCore uses. A pack and the edition before keep the file they
/// replaced beside theirs.
const TAKE_BACK: &str = r#"cd "$HOME" || exit 1
rm -f .local/share/applications/gamecore.desktop
desktop=$(xdg-user-dir DESKTOP 2>/dev/null)
[ -n "$desktop" ] || desktop=$HOME/Desktop
if grep -qs gamecore "$desktop/GameCore.desktop"; then rm -f "$desktop/GameCore.desktop"; fi
if grep -qs GameCore .config/autostart/picom.desktop; then rm -f .config/autostart/picom.desktop; fi
for profile in electron browser portal discord youtube twitch wizard; do rm -rf ".config/gamecore-$profile"; done
for mark in bak-multids4 bak-preinstall; do
    for folder in .config .local/share .var/app; do
        [ -d "$folder" ] || continue
        find "$folder" -xdev -type f -name "*.$mark" -exec sh -c '
            mark=$1; shift
            for kept; do mv -f -- "$kept" "${kept%."$mark"}"; done' sh "$mark" {} +
    done
done"#;

/// All in the player's account: root never writes in a folder somebody else can change under it.
pub struct PlayerFiles(pub Pc);

impl PlayerFiles {
    fn wanted(settings: &Settings, record: &Record) -> Vec<(&'static str, &'static str, &'static str)> {
        let mut all = vec![("icon", PUT_ICON, "an icon on the desktop")];
        if settings.mode == Mode::Console {
            all.push((
                "picom",
                HIDE_PICOM,
                "picom kept out of the desktop, for which GameCore did not bring it",
            ));
        }
        // Once: the player may throw the icon away.
        all.retain(|(name, ..)| record.step("player-files").is_none_or(|noted| !noted.contains_key(*name)));
        all
    }

    /// What a server that died still holds: the timers of the player's screen.
    fn give_power_back(&self, settings: &Settings) -> Result<()> {
        let program = settings.root.join("bin/gamecore");
        if !program.is_file() {
            return Ok(());
        }
        let mut gives = command(&program)?;
        gives.arg("release-power").env("GAMECORE_PATH", &settings.root).env("GAMECORE_DATA", &settings.data);
        let mut gives = self.0.system.as_player(settings, gives);
        // Refused by one that cannot start any more: the rest of the uninstall goes on.
        self.0.system.run(&mut gives, Duration::from_secs(30), &mut |_| {}).map(drop)
    }
}

impl Step for PlayerFiles {
    fn name(&self) -> &'static str {
        "player-files"
    }

    fn label(&self) -> &'static str {
        "Icon of GameCore"
    }

    fn is_core(&self) -> bool {
        false
    }

    /// Also of the edition before, whose record names the player and nothing else of this.
    fn is_recorded(&self, record: &Record) -> bool {
        record.setting("ConsoleUser").is_some()
    }

    fn plan(&self, settings: &Settings, record: &Record) -> Result<Vec<String>> {
        let of = |what: &str| format!("write in the folder of {}: {what}", settings.player);
        Ok(Self::wanted(settings, record).into_iter().map(|(.., what)| of(what)).collect())
    }

    fn apply(&self, settings: &Settings, record: &mut Record, _say: Say) -> Result<()> {
        for (name, script, _) in Self::wanted(settings, record) {
            record.note(self.name(), name, Value::Null)?;
            let done = self.0.ask_as_player(settings, "sh", &["-c", script])?;
            if !done.is_success() {
                record.forget(self.name(), name)?;
                anyhow::bail!("{name}: {}", done.complaint());
            }
        }
        Ok(())
    }

    fn undo(&self, record: &Record, _say: Say) -> Result<()> {
        let Some(settings) = Settings::installed(record, &self.0.system.facts())? else { return Ok(()) };
        // spec 11 R104
        if account::find(&self.0, &settings.player)?.is_some() {
            self.0.ask_as_player(&settings, "sh", &["-c", TAKE_BACK])?;
            self.give_power_back(&settings)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, process::Command};

    use super::*;
    use crate::linux::testing::{install, pc, settings, settings_with};

    #[test]
    fn the_icon_is_put_once() {
        let (folder, pc, fake) = pc();
        let mut record = Record::open(folder.path()).unwrap();
        let application = settings_with(folder.path(), &[("CONSOLE_MODE", "0")]);
        assert_eq!(install(&PlayerFiles(pc.clone()), &application, &mut record).len(), 1);
        // A console later: only what is new.
        assert_eq!(install(&PlayerFiles(pc.clone()), &settings(folder.path()), &mut record).len(), 1);
        fake.behave(|pc| pc.failing.push("sh -c".into()));
        let mut record = Record::open(&folder.path().join("other")).unwrap();
        fs::create_dir(folder.path().join("other")).unwrap();
        let failed = PlayerFiles(pc).apply(&application, &mut record, &|_| {});
        assert!(failed.is_err() && record.step("player-files").is_none());
        install(&menu(&super::super::testing::pc().1), &application, &mut record);
    }

    // spec 11 R105; spec 09 R56
    #[test]
    fn only_our_profiles_go_and_the_players_settings_come_back() {
        let home = tempfile::tempdir().unwrap();
        let put = |path: &str, text: &str| {
            let file = home.path().join(path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, text).unwrap();
        };
        put(".config/gamecore-browser/Cookies", "x");
        put(".config/gamecore-wizard/Cookies", "x");
        put(".config/Electron/Cookies", "mine");
        put(".config/chromium/Cookies", "mine");
        put(".config/mgba/a b.ini", "GameCore's");
        put(".config/mgba/a b.ini.bak-multids4", "older");
        put(".config/mgba/a b.ini.bak-preinstall", "mine");
        put(".config/autostart/picom.desktop", "Comment=Switched off by GameCore");
        put("Desktop/GameCore.desktop", "Exec=/usr/local/bin/gamecore-app");
        put("Desktop/other.desktop", "x");
        let done = Command::new("/bin/sh")
            .args(["-c", TAKE_BACK])
            .env("HOME", home.path())
            .env_remove("XDG_CONFIG_HOME")
            .status()
            .unwrap();
        assert!(done.success());
        let has = |path: &str| home.path().join(path).exists();
        assert!(!has(".config/gamecore-browser") && !has(".config/gamecore-wizard"));
        assert!(!has(".config/autostart/picom.desktop"));
        assert!(!has("Desktop/GameCore.desktop") && has("Desktop/other.desktop"));
        assert!(has(".config/Electron/Cookies") && has(".config/chromium/Cookies"));
        assert_eq!(fs::read_to_string(home.path().join(".config/mgba/a b.ini")).unwrap(), "mine");
        assert_eq!(fs::read_dir(home.path().join(".config/mgba")).unwrap().count(), 1);
    }
}
