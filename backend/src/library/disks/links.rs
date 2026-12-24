//! `<DATA>/volumes/<slug>`: a link GameCore owns, to wherever a disk was mounted today. A tile names its ROM
//! folder through it, because the system may call the second mount `LABEL 1`, or give another letter.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use platform::{Disk, files};

use crate::foundation::paths::Paths;

/// `My ROMs/2` gives `my-roms-2`: one folder, that a person can type.
fn slug_of(text: &str) -> String {
    let mark = |letter: char| if letter.is_ascii_alphanumeric() { letter } else { ' ' };
    let plain: String = text.to_lowercase().chars().map(mark).collect();
    plain.split_whitespace().collect::<Vec<_>>().join("-")
}

/// The usual name of the disk, then the one it takes when another disk has the first.
fn slugs(disk: &Disk) -> [String; 2] {
    let (label, uuid) = (slug_of(&disk.label), slug_of(&disk.uuid));
    let usual = match (label.is_empty(), uuid.is_empty()) {
        (false, _) => label,
        (true, false) => format!("disk-{uuid}"),
        (true, true) => return Default::default(),
    };
    let second = if uuid.is_empty() { String::new() } else { format!("{usual}-{uuid}") };
    [usual, second]
}

/// Empty for a disk with neither a label nor a serial. `live`: every disk that is there now.
pub fn slug(paths: &Paths, disk: &Disk, live: &[Disk]) -> String {
    let [usual, second] = slugs(disk);
    let leads_to = |name: &str, place: &Path| leads_to(&paths.volumes().join(name), place);
    let is_mine = |name: &str| disk.mountpoint.as_deref().is_some_and(|place| leads_to(name, place));
    if usual.is_empty() || is_mine(&usual) {
        return usual;
    }
    let others = live.iter().filter(|other| (&other.device, &other.uuid) != (&disk.device, &disk.uuid));
    let is_taken =
        others.filter_map(|other| other.mountpoint.as_deref()).any(|place| leads_to(&usual, place));
    if is_taken || (!second.is_empty() && is_mine(&second)) { second } else { usual }
}

fn leads_to(link: &Path, place: &Path) -> bool {
    files::link_target(link).is_ok_and(|target| is_same_place(&target, place))
}

fn is_same_place(a: &Path, b: &Path) -> bool {
    // As text: the disk may be gone. Components, for `R:` and `R:\` are written both ways.
    Path::new(&files::path_identity(a)).components().eq(Path::new(&files::path_identity(b)).components())
}

/// Points the link of a mounted disk at it. `None`, with a line in the log: it has none.
pub fn link(paths: &Paths, disk: &Disk, live: &[Disk]) -> Option<PathBuf> {
    let place = disk.mountpoint.as_deref()?;
    let slug = slug(paths, disk, live);
    if slug.is_empty() {
        log::warn!("{}: no label and no serial of its own, so no stable path", disk.device);
        return None;
    }
    let link = paths.volumes().join(slug);
    match make_link(&link, place) {
        Ok(()) => Some(link),
        Err(error) => {
            log::warn!("{} does not lead to {}: {error}", link.display(), place.display());
            None
        }
    }
}

fn make_link(link: &Path, place: &Path) -> io::Result<()> {
    if leads_to(link, place) {
        return Ok(());
    }
    if let Some(folder) = link.parent()
        && !folder.is_dir()
    {
        fs::create_dir(folder)?;
    }
    if files::is_link(link) {
        files::unlink_dir(link)?;
    }
    // Refused over a real folder or file: it is the owner's.
    files::link_dir(link, place)
}

/// Drops the link of a disk that has gone, and only one that leads to it.
pub fn unlink(paths: &Paths, disk: &Disk) {
    let Some(place) = disk.mountpoint.as_deref() else { return };
    for slug in slugs(disk).iter().filter(|slug| !slug.is_empty()) {
        let link = paths.volumes().join(slug);
        if leads_to(&link, place) {
            remove(&link);
        }
    }
}

/// Drops what the last session left: links that lead nowhere, links to a whole disk that is not one of `live`,
/// and links to one of `live` under a name that is not its own. Windows gives the letter of an absent disk to
/// another one, whose files would then be listed.
pub fn drop_leftovers(paths: &Paths, live: &[Disk]) {
    for entry in fs::read_dir(paths.volumes()).into_iter().flatten().flatten() {
        let link = entry.path();
        // A real folder is the owner's, and so is a link to a folder that is there.
        let Ok(target) = files::link_target(&link) else { continue };
        let is_here = |disk: &&Disk| disk.mountpoint.as_deref().is_some_and(|at| is_same_place(at, &target));
        let is_left = match live.iter().find(is_here) {
            Some(disk) => !slugs(disk).iter().any(|slug| entry.file_name() == slug.as_str()),
            None => target.parent().is_none() || !target.is_dir(),
        };
        if is_left {
            remove(&link);
        }
    }
}

fn remove(link: &Path) {
    match files::unlink_dir(link) {
        Ok(()) => log::info!("{}: no more the link of a disk, dropped", link.display()),
        Err(error) => log::warn!("{} could not be dropped: {error}", link.display()),
    }
}

#[cfg(test)]
mod tests {
    use platform::roots::Roots;
    use tempfile::TempDir;

    use super::*;

    struct Place {
        folder: TempDir,
        paths: Paths,
    }

    fn place() -> Place {
        let folder = tempfile::tempdir().unwrap();
        let roots = Roots {
            root: folder.path().join("program"),
            data: folder.path().to_owned(),
            state: folder.path().join("state"),
            home: folder.path().join("home"),
        };
        Place { paths: Paths::new(roots), folder }
    }

    impl Place {
        fn disk(&self, label: &str, uuid: &str) -> Disk {
            let mountpoint = self.folder.path().join(format!("mount-{uuid}"));
            fs::create_dir_all(mountpoint.join("roms")).unwrap();
            Disk {
                name: format!("sd-{uuid}"),
                device: format!("/dev/sd-{uuid}"),
                label: label.into(),
                uuid: uuid.into(),
                fstype: "exfat".into(),
                size: "1G".into(),
                mountpoint: Some(mountpoint),
            }
        }

        fn names(&self) -> Vec<String> {
            let entries = fs::read_dir(self.paths.volumes()).into_iter().flatten();
            let mut names: Vec<_> =
                entries.map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();
            names.sort();
            names
        }
    }

    // spec 02 R43
    #[test]
    fn a_disk_is_named_after_its_label_then_its_serial() {
        let place = place();
        for (label, uuid, wanted) in [
            (" My ROMs/2 ", "A4E2-19F7", "my-roms-2"),
            ("///", "A4E2-19F7", "disk-a4e2-19f7"),
            ("Диск", "A4E2-19F7", "disk-a4e2-19f7"),
            ("", "", ""),
        ] {
            let disk = Disk { label: label.into(), uuid: uuid.into(), ..place.disk("", "x") };
            assert_eq!(slug(&place.paths, &disk, &[]), wanted, "{label:?}");
            assert_eq!(link(&place.paths, &disk, &[]).is_some(), !wanted.is_empty());
        }
    }

    // spec 02 R44, R47
    #[test]
    fn plugging_again_points_the_link_at_the_new_place() {
        let place = place();
        let first = place.disk("ROMS", "1");
        let again = Disk { mountpoint: place.disk("ROMS", "2").mountpoint, ..first.clone() };
        for disk in [first, again] {
            let link = link(&place.paths, &disk, std::slice::from_ref(&disk)).unwrap();
            assert_eq!(link, place.paths.volumes().join("roms"));
            fs::write(disk.mountpoint.unwrap().join("roms/a.nes"), "").unwrap();
            assert!(place.paths.resolve_data_path("volumes/roms/roms/a.nes").unwrap().is_file());
        }
    }

    // spec 02 R45
    #[test]
    fn a_real_folder_or_file_at_the_place_of_a_link_is_the_owner_s() {
        let place = place();
        let disk = place.disk("ROMS", "1");
        let own = place.paths.volumes().join("roms");
        fs::create_dir_all(&own).unwrap();
        fs::write(own.join("a.nes"), "mine").unwrap();
        assert_eq!(link(&place.paths, &disk, &[]), None);
        unlink(&place.paths, &disk);
        drop_leftovers(&place.paths, &[]);
        assert_eq!(fs::read_to_string(own.join("a.nes")).unwrap(), "mine");

        fs::remove_dir_all(&own).unwrap();
        fs::write(&own, "a file").unwrap();
        assert_eq!(link(&place.paths, &disk, &[]), None);
        assert_eq!(fs::read_to_string(&own).unwrap(), "a file");
    }

    // spec 02 §4.5, open defect
    #[test]
    fn two_disks_with_one_label_have_two_links() {
        let place = place();
        let live = [place.disk("ROMS", "1"), place.disk("ROMS", "2")];
        for disk in &live {
            link(&place.paths, disk, &live).unwrap();
        }
        assert_eq!(place.names(), ["roms", "roms-2"]);
        assert_eq!(slug(&place.paths, &live[0], &live), "roms");
        assert_eq!(slug(&place.paths, &live[1], &live), "roms-2");
        unlink(&place.paths, &live[1]);
        assert_eq!(place.names(), ["roms"], "the other disk keeps its link");
        // Alone, it does not lose the path its tiles may name.
        unlink(&place.paths, &live[0]);
        link(&place.paths, &live[1], &live).unwrap();
        assert_eq!(place.names(), ["roms"]);
    }

    // spec 02 R46, and the open defect of a letter given to another disk
    #[test]
    fn what_the_last_session_left_is_dropped() {
        let place = place();
        let (live, gone) = (place.disk("Here", "1"), place.disk("Gone", "2"));
        let own = place.folder.path().join("nas");
        fs::create_dir(&own).unwrap();
        for disk in [&live, &gone] {
            link(&place.paths, disk, &[]).unwrap();
        }
        files::link_dir(&place.paths.volumes().join("nas"), &own).unwrap();
        let whole_disk = place.folder.path().ancestors().last().unwrap();
        files::link_dir(&place.paths.volumes().join("letter"), whole_disk).unwrap();
        fs::remove_dir_all(gone.mountpoint.as_ref().unwrap()).unwrap();
        drop_leftovers(&place.paths, std::slice::from_ref(&live));
        assert_eq!(place.names(), ["here", "nas"]);
    }

    // spec 02 §4.5, the open defect of a letter given to another disk
    #[test]
    fn a_letter_that_is_now_of_another_external_disk_loses_its_old_link() {
        let place = place();
        // Last session the disk `Games` was at this place; today it holds the disk `Films`.
        let films = place.disk("Films", "2");
        let games = Disk { label: "Games".into(), uuid: "1".into(), ..films.clone() };
        link(&place.paths, &games, &[]).unwrap();
        let live = [films];
        drop_leftovers(&place.paths, &live);
        link(&place.paths, &live[0], &live).unwrap();
        assert_eq!(place.names(), ["films"]);
    }
}
