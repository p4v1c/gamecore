//! L3 switches between both screens and the top one alone. Azahar does it itself since version 2126, with a
//! button of any pad: it is only asked to, here for the settings older than that.

use crate::{
    App,
    foundation::{errors::Result, worker::Deadline},
    packs::{LaunchPlan, hooks::PackHooks, ini, pads},
};

/// The section, the key, its value. The seeds have them too.
const WANTED: [(&str, &str, &str); 3] = [
    // Both screens, the top one: Azahar's own list has seven layouts.
    ("Layout", "layouts_to_cycle", "0, 1"),
    // The top one alone then fills the TV.
    ("Layout", "screen_top_stretch", "true"),
    // 7: the left stick pressed, by SDL's names of the buttons.
    (
        "UI",
        r"Shortcuts\Main%20Window\Toggle%20Screen%20Layout\controller_keyseq",
        "\"api:controller,button:7,engine:sdl,maptype:all\"",
    ),
];

pub struct Hooks;

impl PackHooks for Hooks {
    fn prepare(&self, app: &App, plan: &LaunchPlan, deadline: &Deadline) -> Result<Option<String>> {
        let Some(pack) = &plan.pack else { return Ok(None) };
        pads::edit(app, pack, deadline, |settings| {
            let target = settings.target()?;
            settings.change(&target, |text| Ok(with_the_switch(text))).map(drop)
        })?;
        Ok(None)
    }
}

/// What the player chose himself stays: Azahar then writes `false` in the `\default` of the key.
fn with_the_switch(text: &str) -> String {
    let end = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let mut text = text.to_owned();
    for (section, key, value) in WANTED {
        let flag = format!(r"{key}\default");
        if ini::value(&text, section, &flag) == Some("false") {
            continue;
        }
        let is_ours = |line: &&str| {
            line.split_once('=').is_some_and(|(name, _)| name.trim() == key || name.trim() == flag)
        };
        let body = ini::body(&text, section).unwrap_or_default();
        let others: String = body.split_inclusive('\n').filter(|line| !is_ours(line)).collect();
        text = ini::set_body(&text, section, &format!("{key}={value}{end}{flag}=false{end}{others}"));
    }
    text
}

#[cfg(test)]
mod tests {
    use std::fs;

    use platform::Os;

    use super::*;
    use crate::packs::testing::catalog;

    #[test]
    fn the_seeds_have_it_and_an_older_file_gets_it() {
        for system in ["linux", "windows"] {
            let file = catalog().join("azahar/seed").join(system).join("qt-config.ini");
            let seed = fs::read_to_string(file).unwrap();
            assert_eq!(with_the_switch(&seed), seed, "{system}");
        }
        let old = "[UI]\nShortcuts\\Main%20Window\\Toggle%20Screen%20Layout\\controller_keyseq=\nShortcuts\\Main%20Window\\Toggle%20Screen%20Layout\\controller_keyseq\\default=true\ntheme=x\n";
        let new = with_the_switch(old);
        assert!(new.contains("button:7") && new.contains("theme=x") && !new.contains("default=true"));
        assert!(new.contains("[Layout]\nscreen_top_stretch=true\n"));
        assert_eq!(with_the_switch(&new), new);
    }

    #[test]
    fn a_layout_the_player_chose_stays() {
        let mine = "[Layout]\nlayouts_to_cycle=0, 3\nlayouts_to_cycle\\default=false\n";
        let new = with_the_switch(mine);
        assert!(new.contains("layouts_to_cycle=0, 3\n") && !new.contains("0, 1"));
    }

    // It is played as it is at a launch: through the deadline, with one copy of the file before.
    #[test]
    fn it_is_written_before_a_game() {
        let server = crate::packs::testing::shipped(Os::Linux);
        let app = &server.app;
        let pack = crate::packs::pack(app, &crate::packs::testing::id("azahar")).unwrap();
        let folder = crate::packs::config_folder(app, &pack).unwrap();
        fs::create_dir_all(&folder).unwrap();
        platform::files::write_atomically(&folder.join("qt-config.ini"), b"[UI]\nx=1\n").unwrap();
        crate::emulators::testing::pretend_installed(app, &pack.id);
        let tile = crate::packs::Tile::of_pack(&pack, crate::packs::catalogue::launcher_here(app, &pack));
        let plan = crate::packs::launch_plan(app, &tile, Some(std::path::Path::new("/roms/a.3ds"))).unwrap();
        assert!(plan.args.iter().any(|word| word == "-f"));
        Hooks.prepare(app, &plan, &Deadline::after(std::time::Duration::from_secs(60))).unwrap();
        assert!(fs::read_to_string(folder.join("qt-config.ini")).unwrap().contains("button:7"));
        assert_eq!(fs::read_to_string(folder.join("qt-config.ini.bak-ctrlmodel")).unwrap(), "[UI]\nx=1\n");
    }
}
