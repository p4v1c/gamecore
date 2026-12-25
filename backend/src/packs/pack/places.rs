//! The folders a pack may name: one of an emulator, and nothing the system runs files from.

use platform::Os;

/// Folders of a player that hold programs of the start menu and scripts of PowerShell, with the names older
/// versions of Windows gave them, which still lead there.
const LOADED_BY_WINDOWS: [&str; 13] = [
    "appdata",
    "application data",
    "cookies",
    "desktop",
    "documents",
    "local settings",
    "my documents",
    "nethood",
    "printhood",
    "recent",
    "sendto",
    "start menu",
    "templates",
];
/// The same on Linux, in the home itself.
const LOADED_BY_LINUX: [&str; 2] = ["bin", "Desktop"];
/// Folders of the player's where a program may keep its settings.
const SETTINGS_OF_HOME: [&str; 2] = [".config/", ".local/share/"];
/// Names in them whose files are run or loaded by the session, by Flatpak or by a shell. No list is whole: it
/// stops a pack that aims badly, and the owner reads what he copies.
const RUN_BY_THE_SESSION: [&str; 17] = [
    "applications",
    "autostart",
    "autostart-scripts",
    "dbus-1",
    "environment.d",
    "fish",
    "flatpak",
    "git",
    "kservices5",
    "kservices6",
    "kwin",
    "pipewire",
    "plasma",
    "plasma-workspace",
    "systemd",
    "wireplumber",
    "xdg-desktop-portal",
];

/// Relative, and never above its folder, by the rules of both systems. Windows drops a dot or a space at the
/// end of a name, and `~` is in the short ones: another spelling of a folder that is refused.
pub(in crate::packs) fn is_inside(name: &str) -> bool {
    !name.is_empty()
        && !name.contains(['\\', ':', '~'])
        && !name.split('/').any(|part| part.is_empty() || part.ends_with(['.', ' ']))
}

/// `name` from the folder `base`, its `..` taken as text: `../SAVEDATA` is beside the settings of PPSSPP.
/// `None`: above the token `base` starts with.
pub(super) fn beside(base: &str, name: &str) -> Option<String> {
    let mut parts: Vec<&str> = base.split('/').collect();
    for part in name.split('/') {
        if part == ".." {
            parts.pop();
        } else {
            parts.push(part);
        }
        if parts.len() < 2 {
            return None;
        }
    }
    Some(parts.join("/"))
}

/// Whether a folder of the home, relative to it, is one the system or the session runs files from.
pub(in crate::packs) fn is_run_by_the_system(folder: &str, system: Os) -> bool {
    let first = folder.split('/').next().unwrap_or_default();
    match system {
        Os::Windows => LOADED_BY_WINDOWS.contains(&first.to_lowercase().as_str()),
        Os::Linux => {
            let of_settings = SETTINGS_OF_HOME.iter().filter_map(|start| folder.strip_prefix(start));
            LOADED_BY_LINUX.contains(&first)
                || of_settings
                    .filter_map(|rest| rest.split('/').next())
                    .any(|name| RUN_BY_THE_SESSION.contains(&name))
        }
    }
}

/// A folder, or a file, that belongs to one emulator.
pub(super) fn is_place(text: &str, system: Os) -> bool {
    let after = |start: &str| text.strip_prefix(start).filter(|rest| is_inside(rest));
    if let Some(rest) = after("@HOME@/") {
        // One of its own beside those of the player, in plain sight, or its settings.
        let is_settings = || SETTINGS_OF_HOME.iter().any(|start| rest.starts_with(start));
        return !is_run_by_the_system(rest, system)
            && (!rest.starts_with('.') || (system == Os::Linux && is_settings()));
    }
    let of_emulators = ["@EMULATORS@/", "@GAMECORE_DATA@/emulators/"];
    let of_flatpak = ["@FLATPAK_CONFIG@/", "@FLATPAK_DATA@/", "@FLATPAK_CACHE@/"];
    of_emulators.iter().any(|start| after(start).is_some())
        || (system == Os::Linux && of_flatpak.iter().any(|start| after(start).is_some()))
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec 07 section 8: any absolute path was accepted.
    #[test]
    fn a_pack_writes_in_the_folders_of_an_emulator_only() {
        let is_refused = |dest: &str, system| !is_place(dest, system);
        for dest in
            ["@FLATPAK_CONFIG@/ppsspp/PSP/SYSTEM", "@HOME@/.config/mgba", "@HOME@/.local/share/duckstation"]
        {
            assert!(!is_refused(dest, Os::Linux), "{dest}");
            assert!(is_refused(dest, Os::Windows), "{dest}");
        }
        assert!(!is_refused("@EMULATORS@/retroarch/gamecore", Os::Windows));
        assert!(!is_refused("@HOME@/demostation/bios", Os::Linux));
        assert!(!is_refused("@HOME@/demostation/bios", Os::Windows));
        // Every spelling of them.
        for dest in [
            "@HOME@/AppData/Roaming/x",
            "@HOME@/AppData./Roaming/x",
            "@HOME@/AppData /Roaming/x",
            "@HOME@/APPDAT~1/x",
            "@HOME@/Application Data/x",
            "@HOME@/Start Menu/Programs/Startup",
            "@HOME@/My Documents/WindowsPowerShell",
        ] {
            assert!(is_refused(dest, Os::Windows), "{dest}");
        }
        for dest in [
            "@HOME@/.config/fish/conf.d",
            "@HOME@/.config/wireplumber/scripts",
            "@HOME@/.local/share/kwin",
            "@HOME@/bin",
            "@HOME@/Desktop",
        ] {
            assert!(is_refused(dest, Os::Linux), "{dest}");
        }
        for dest in [
            "/etc",
            "/home/x/.config/y",
            "@HOME@",
            "@HOME@/.ssh",
            "@HOME@/.config",
            "@HOME@/.config/../.ssh",
            "@HOME@/.config/autostart",
            "@HOME@/.config/./autostart",
            "@HOME@/.config//autostart",
            "@HOME@/.config/systemd/user",
            "@GAMECORE_DATA@/config",
            "@GAMECORE_PATH@/x",
            "@EMULATORS@/..",
            "C:/Windows",
            r"@EMULATORS@\..\x",
            "",
        ] {
            assert!(is_refused(dest, Os::Linux) && is_refused(dest, Os::Windows), "{dest}");
        }
    }
}
