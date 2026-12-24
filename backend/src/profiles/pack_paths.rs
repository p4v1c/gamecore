//! Where the files a pack names are on this PC.

use std::path::{Component, Path, PathBuf};

use platform::Places;

use crate::{
    App,
    foundation::errors::Result,
    packs::{Install, Pack},
};

/// The folders the tokens of this pack stand for.
pub fn places(app: &App, pack: &Pack) -> Places {
    let roots = app.paths.roots();
    let app_ids = match &pack.install {
        Some(Install::Flatpak { app_ids }) => app_ids.clone(),
        _ => Vec::new(),
    };
    Places { root: roots.root.clone(), data: roots.data.clone(), home: roots.home.clone(), app_ids }
}

/// A path as a pack writes it, tokens replaced. Refused when it does not say from where: a token nobody
/// knows would make folders in the one of the server.
pub fn expand(app: &App, pack: &Pack, written: &str) -> Result<PathBuf> {
    let path = PathBuf::from(app.machine.programs.expand(written, &places(app, pack)));
    if !path.is_absolute() {
        return Err(anyhow::anyhow!("{}: {written} leads nowhere on this PC", pack.id).into());
    }
    Ok(plain(&path))
}

/// The folder of the emulator's settings. `program`: what is started, which decides between the Flatpak's
/// and the one of a program the owner installed; both may be on the disk.
pub fn config_folder(app: &App, pack: &Pack, program: &Path) -> Result<PathBuf> {
    let Some(config) = &pack.config else {
        return Err(anyhow::anyhow!("{} names no folder of settings", pack.id).into());
    };
    let is_flatpak = program.file_name().is_some_and(|name| name == "flatpak");
    let written = config.native_dest.as_ref().filter(|_| !is_flatpak).unwrap_or(&config.dest);
    expand(app, pack, written)
}

/// Without `.` and `..`, by the text alone: these paths are keys in files made by the present edition.
pub fn plain(path: &Path) -> PathBuf {
    let mut plain = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                plain.pop();
            }
            part => plain.push(part),
        }
    }
    plain
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_is_made_plain_as_python_does() {
        for (written, wanted) in
            [("/h/PSP/SYSTEM/../SAVEDATA", "/h/PSP/SAVEDATA"), ("/h/./a//b/", "/h/a/b"), ("/../a", "/a")]
        {
            assert_eq!(plain(Path::new(written)), Path::new(wanted), "{written}");
        }
    }
}
