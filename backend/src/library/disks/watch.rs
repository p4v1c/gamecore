//! Notices the disks that come and go. Looked at every three seconds: the answer comes from the system's own
//! list, and a person who plugs a disk in waits that long without a doubt.

use std::{collections::HashMap, path::Path, time::Duration};

use platform::{Disk, files};

use super::{describe, links, mountpoint_text, words};
use crate::{
    App,
    foundation::{Error, Event, errors::Result},
    launch::{self, SessionView},
};

const EVERY: Duration = Duration::from_secs(3);

/// The disks seen last, by device.
pub type Seen = HashMap<String, Disk>;

pub async fn watch(app: App) {
    let mut seen: Option<Seen> = None;
    loop {
        // "Could not tell" is no departure: the disks seen last stay known.
        match super::list(&app).await {
            Ok(live) => {
                seen = match &seen {
                    Some(seen) => Some(pass(&app, seen, live).await),
                    None => start(&app, live).await,
                };
            }
            Err(error) => log::warn!("the disks cannot be listed: {}", error.words()),
        }
        tokio::time::sleep(EVERY).await;
    }
}

/// Links the disks that are already mounted, without a word: a message at every start teaches a player to
/// ignore the one that matters. A disk that is not mounted is left out, so that the first pass sees it arrive.
/// `None`: not done, to be asked again. An empty answer would announce every disk.
pub async fn start(app: &App, live: Vec<Disk>) -> Option<Seen> {
    let of_worker = app.clone();
    let link = move || {
        links::drop_leftovers(&of_worker.paths, &live);
        for disk in &live {
            links::link(&of_worker.paths, disk, &live);
        }
        Ok::<_, Error>(live)
    };
    let live = match on_worker(app, link).await {
        Ok(live) => live,
        Err(error) => {
            log::warn!("the links of the disks are not made: {}", error.words());
            return None;
        }
    };
    app.library.lists.forget_all();
    Some(index(live.into_iter().filter(|disk| disk.mountpoint.is_some())))
}

fn index(disks: impl IntoIterator<Item = Disk>) -> Seen {
    disks.into_iter().map(|disk| (disk.device.clone(), disk)).collect()
}

/// One comparison. Gives what is seen now.
pub async fn pass(app: &App, seen: &Seen, live: Vec<Disk>) -> Seen {
    let mut now = index(live);
    let has_left = |disk: &&Disk| {
        // Another disk on the same letter, between two looks, has another serial.
        let is_there = |now: &Disk| now.uuid == disk.uuid && now.mountpoint == disk.mountpoint;
        disk.mountpoint.is_some() && !now.get(&disk.device).is_some_and(is_there)
    };
    let gone: Vec<Disk> = seen.values().filter(has_left).cloned().collect();
    let is_new = |disk: &&Disk| match seen.get(&disk.device) {
        None => true,
        // Mounted by hand counts. One that could not be mounted is not tried again.
        Some(before) => {
            before.uuid != disk.uuid || (disk.mountpoint.is_some() && before.mountpoint != disk.mountpoint)
        }
    };
    let came: Vec<Disk> = now.values().filter(is_new).cloned().collect();

    // The ones that left first: their name may be wanted by one that came.
    for disk in &gone {
        depart(app, disk).await;
    }
    for disk in came {
        let device = disk.device.clone();
        match arrive(app, disk).await {
            Ok(Some(mounted)) => {
                now.insert(device, mounted);
            }
            Ok(None) => {}
            Err(error) => {
                // Not seen yet: the next look finds it again.
                log::warn!("{device} has no link yet: {}", error.words());
                now.remove(&device);
            }
        }
    }
    if !gone.is_empty() || now != *seen {
        app.library.lists.forget_all();
    }
    now
}

/// Mounts it, links it, says it. Gives it as it is then, or `None` for one that is not mounted: that is said,
/// and not tried again.
async fn arrive(app: &App, disk: Disk) -> Result<Option<Disk>> {
    let failed = |detail: String| {
        log::warn!("{} is not mounted: {detail}", disk.device);
        let (device, label) = (disk.device.clone(), disk.label.clone());
        app.events.send(&Event::StorageFailed { device, label, detail });
    };
    if disk.mountpoint.is_none() {
        let disks = app.machine.disks.clone();
        let device = disk.device.clone();
        match on_worker(app, move || Ok::<_, Error>(disks.mount(&device))).await {
            Ok(Ok(_)) => {}
            Ok(Err(error)) => {
                failed(words(&error, &disk.device));
                return Ok(None);
            }
            Err(error) => {
                failed(error.words());
                return Ok(None);
            }
        }
    }
    let of_worker = app.clone();
    let (device, uuid) = (disk.device.clone(), disk.uuid.clone());
    let link = move || {
        // The mount point is the system's choice.
        let live = of_worker.machine.disks.list()?;
        let is_it = |disk: &&Disk| disk.device == device && disk.uuid == uuid && disk.mountpoint.is_some();
        let Some(disk) = live.iter().find(is_it) else { return Ok(None) };
        let link = links::link(&of_worker.paths, disk, &live);
        let mut row = describe(&of_worker, disk, &live);
        if let Some(path) = row.get_mut("stable_path") {
            *path = link.map(|link| link.display().to_string()).unwrap_or_default().into();
        }
        Ok::<_, Error>(Some((disk.clone(), row)))
    };
    let Some((disk, row)) = on_worker(app, link).await? else { return Ok(None) };
    log::info!("{} is mounted at {}", disk.device, mountpoint_text(&disk));
    app.events.send(&Event::StorageMounted(row));
    Ok(Some(disk))
}

/// The game first: a player whose disk has just gone needs to know what it cost.
async fn depart(app: &App, disk: &Disk) {
    for event in lost_games(disk, &launch::session(app)) {
        app.events.send(&event);
    }
    let (of_worker, gone) = (app.clone(), disk.clone());
    let unlink = move || {
        links::unlink(&of_worker.paths, &gone);
        Ok::<_, Error>(())
    };
    if let Err(error) = on_worker(app, unlink).await {
        log::warn!("the link of {} stays: {}", disk.device, error.words());
    }
    log::info!("{} is gone", disk.device);
    app.events.send(&Event::StorageRemoved {
        device: disk.device.clone(),
        label: disk.label.clone(),
        mountpoint: mountpoint_text(disk),
    });
}

/// A suspended game holds its disc open too, and a disk is pulled more easily when nothing seems to play.
fn lost_games(disk: &Disk, session: &SessionView) -> Vec<Event> {
    let Some(place) = disk.mountpoint.as_deref() else { return Vec::new() };
    let name = if disk.label.is_empty() { &disk.device } else { &disk.label };
    let games = session.front.iter().chain(&session.background);
    let lost = games.filter(|row| is_under(Path::new(&row.rom_path), place));
    lost.map(|row| {
        log::error!("{} was removed while {} ran from it", place.display(), row.game.game_key);
        Event::StorageLost {
            device: disk.device.clone(),
            label: disk.label.clone(),
            mountpoint: mountpoint_text(disk),
            game: row.game.clone(),
            detail: format!(
                "{name} was removed while a game was running from it. Progress since the last save is very likely lost. Plug the disk back in before saving again."
            ),
        }
    })
    .collect()
}

/// On the text alone: the disk is gone.
fn is_under(path: &Path, place: &Path) -> bool {
    Path::new(&files::path_identity(path)).starts_with(files::path_identity(place))
}

async fn on_worker<T: Send + 'static>(
    app: &App,
    work: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T> {
    app.workers.run("disks", super::ACT_LIMIT, work).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        foundation::{GameKey, RunId, SystemId},
        launch::{SessionKind, SessionRow, SessionState},
        server::testing::TestServer,
    };

    // spec 02 R52; spec 05 R32
    #[test]
    fn a_disk_pulled_under_a_game_names_it_even_suspended() {
        let row = |game: &str, path: &str| SessionRow {
            game: GameKey { game_key: game.into(), system_id: SystemId::parse("nes").unwrap() },
            rom_path: path.into(),
            session: RunId(1),
            state: SessionState::Background,
            kind: SessionKind::Game,
        };
        let session = SessionView {
            front: Some(row("front.nes", "/mnt/ROMS/nes/front.nes")),
            background: vec![
                row("behind.nes", "/mnt/ROMS/behind.nes"),
                row("other.nes", "/mnt/ROMS 1/other.nes"),
            ],
        };
        let disk = Disk {
            name: "sdb1".into(),
            device: "/dev/sdb1".into(),
            label: "ROMS".into(),
            uuid: "1".into(),
            fstype: "exfat".into(),
            size: "1G".into(),
            mountpoint: Some("/mnt/ROMS".into()),
        };
        let lost = lost_games(&disk, &session);
        let named: Vec<_> = lost
            .iter()
            .map(|event| match event {
                Event::StorageLost { game, detail, .. } => {
                    assert!(detail.starts_with("ROMS was removed while a game was running from it."));
                    game.game_key.as_str()
                }
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(named, ["front.nes", "behind.nes"]);
        assert!(lost_games(&disk, &SessionView::default()).is_empty());
    }

    /// The events since the last question.
    fn news(client: &mut tokio::sync::broadcast::Receiver<std::sync::Arc<str>>) -> Vec<String> {
        std::iter::from_fn(|| client.try_recv().ok())
            .map(|frame| {
                serde_json::from_str::<serde_json::Value>(&frame).unwrap()["event"].as_str().unwrap().into()
            })
            .collect()
    }

    fn names(server: &TestServer) -> Vec<String> {
        let entries = std::fs::read_dir(server.app.paths.volumes()).into_iter().flatten();
        let mut names: Vec<_> =
            entries.map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        names
    }

    // spec 02 R50, R51
    #[tokio::test]
    async fn each_change_is_said_once() {
        let server = TestServer::start();
        let app = &server.app;
        let mut client = app.events.subscribe();
        let live = || app.machine.disks.list().unwrap();

        let seen = start(app, live()).await.unwrap();
        assert_eq!(news(&mut client), Vec::<String>::new(), "a start says nothing");
        assert_eq!(names(&server), ["roms-disk"]);

        // The second disk is not mounted at the start: it is, by the first pass.
        let seen = pass(app, &seen, live()).await;
        assert_eq!(news(&mut client), ["storage:mounted"]);
        assert_eq!(names(&server), ["disk-11112222-3333", "roms-disk"]);
        let seen = pass(app, &seen, live()).await;
        assert_eq!(news(&mut client), Vec::<String>::new());

        app.machine.disks.eject("/dev/sdx1").unwrap();
        let seen = pass(app, &seen, live()).await;
        assert_eq!(news(&mut client), ["storage:removed"], "ejected from a page is a departure");
        assert_eq!(names(&server), ["disk-11112222-3333"]);
        // Mounted again by hand.
        app.machine.disks.mount("/dev/sdx1").unwrap();
        let seen = pass(app, &seen, live()).await;
        assert_eq!(news(&mut client), ["storage:mounted"]);
        let seen = pass(app, &seen, Vec::new()).await;
        assert_eq!(news(&mut client), ["storage:removed", "storage:removed"]);
        assert!(names(&server).is_empty() && seen.is_empty());
    }

    // spec 02 R51
    #[tokio::test]
    async fn a_disk_that_cannot_be_mounted_is_said_once_and_leaves_in_silence() {
        let server = TestServer::start();
        let app = &server.app;
        let mut client = app.events.subscribe();
        let mut live = app.machine.disks.list().unwrap();
        live.retain(|disk| disk.mountpoint.is_none());
        server.pc().refuse("disks", true);
        let seen = pass(app, &Seen::new(), live.clone()).await;
        assert_eq!(news(&mut client), ["storage:failed"]);
        let seen = pass(app, &seen, live).await;
        pass(app, &seen, Vec::new()).await;
        assert_eq!(news(&mut client), Vec::<String>::new());
    }

    // spec 02 §4.5, open defect
    #[tokio::test]
    async fn another_disk_on_the_same_letter_is_noticed() {
        let server = TestServer::on(platform::Os::Windows);
        let app = &server.app;
        let live = app.machine.disks.list().unwrap();
        let other = Disk { uuid: "FFFF-0000".into(), ..live[0].clone() };
        let seen = Seen::from([(other.device.clone(), other)]);
        let mut client = app.events.subscribe();
        pass(app, &seen, live).await;
        assert_eq!(news(&mut client), ["storage:removed", "storage:mounted"]);
    }

    // spec 02 R53
    #[tokio::test]
    async fn a_pc_that_does_not_answer_for_a_while_does_not_stop_the_watch() {
        let server = TestServer::start();
        let app = server.app.clone();
        server.pc().refuse("disks", true);
        let mut client = app.events.subscribe();
        let watching = tokio::spawn(watch(app.clone()));
        tokio::time::sleep(Duration::from_millis(200)).await;
        server.pc().refuse("disks", false);
        let heard = tokio::time::timeout(EVERY * 4, client.recv()).await;
        assert!(heard.unwrap().unwrap().contains("storage:mounted"));
        watching.abort();
    }

    #[tokio::test]
    async fn a_list_that_fails_while_a_disk_arrives_is_asked_again() {
        let server = TestServer::start();
        let app = &server.app;
        let mut client = app.events.subscribe();
        let mut live = app.machine.disks.list().unwrap();
        live.retain(|disk| disk.mountpoint.is_some());
        server.pc().refuse("disks", true);
        let seen = pass(app, &Seen::new(), live.clone()).await;
        server.pc().refuse("disks", false);
        pass(app, &seen, live).await;
        assert_eq!(names(&server), ["roms-disk"]);
        assert_eq!(news(&mut client), ["storage:mounted"]);
    }

    #[tokio::test]
    async fn a_start_that_could_not_link_is_done_again() {
        let server = TestServer::start();
        let app = &server.app;
        for _ in 0..3 {
            let hang = || {
                std::thread::sleep(Duration::from_secs(1));
                Ok::<_, Error>(())
            };
            app.workers.run("disks", Duration::from_millis(50), hang).await.unwrap_err();
        }
        assert!(start(app, app.machine.disks.list().unwrap()).await.is_none());
    }
}
