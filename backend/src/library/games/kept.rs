//! The lists in memory. One serves again while nothing it was made from has changed: that costs a look at the
//! folder instead of one at every file in it.

use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant, SystemTime},
};

use super::scan::PortAnswer;
use crate::{foundation::SystemId, library::Game};

/// The size of a game still being copied, or the title inside a folder, change no date of the ROM folder.
const LONGEST: Duration = Duration::from_secs(60);
/// The dates of exFAT and of network disks miss changes.
const LONGEST_ELSEWHERE: Duration = Duration::from_secs(10);
/// Two changes this close may leave one date, on FAT.
const UNSURE: Duration = Duration::from_secs(2);

type Stamps = Vec<(PathBuf, Option<(SystemTime, u64)>)>;

#[derive(Default)]
pub struct Lists(Mutex<HashMap<SystemId, Arc<Kept>>>);

pub struct Kept {
    /// What the tile and its pack said, as text: another answer makes another list.
    made_for: String,
    made_at: Instant,
    longest: Duration,
    stamps: Stamps,
    ports: Vec<(PathBuf, PortAnswer)>,
    pub games: Arc<[Game]>,
}

/// What a list is about to be made from. Taken before the folder is read: a change meanwhile is then seen.
pub struct Draft {
    made_for: String,
    longest: Duration,
    folder: Stamps,
}

impl Draft {
    pub fn new(made_for: String, folder: &Path, is_on_our_disk: bool) -> Self {
        let folder = stamps(vec![folder.to_owned()]);
        let changed = folder.first().and_then(|(_, stamp)| *stamp).map(|(changed, _)| changed.elapsed());
        let longest = match changed {
            // No folder, a date in the future, or one too young to tell the next change.
            None | Some(Err(_)) => Duration::ZERO,
            Some(Ok(age)) if age < UNSURE => Duration::ZERO,
            _ if is_on_our_disk => LONGEST,
            _ => LONGEST_ELSEWHERE,
        };
        Self { made_for, longest, folder }
    }
}

fn stamps(paths: Vec<PathBuf>) -> Stamps {
    let stamp = |path: &Path| fs::metadata(path).and_then(|found| Ok((found.modified()?, found.len()))).ok();
    paths.into_iter().map(|path| (path.clone(), stamp(&path))).collect()
}

impl Lists {
    /// The list of this system, when it still says what the disk says.
    pub fn fresh(
        &self,
        system: &SystemId,
        made_for: &str,
        ask_port: impl Fn(&Path) -> Option<PortAnswer>,
    ) -> Option<Arc<[Game]>> {
        let kept = self.0.lock().unwrap_or_else(PoisonError::into_inner).get(system)?.clone();
        let is_same = kept.made_for == made_for
            && kept.made_at.elapsed() < kept.longest
            && stamps(kept.stamps.iter().map(|(path, _)| path.clone()).collect()) == kept.stamps
            // A permission given or taken away changes no date of the folder.
            && kept.ports.iter().all(|(path, answer)| ask_port(path) == Some(*answer));
        is_same.then(|| kept.games.clone())
    }

    /// Whether other games are shown than the last time.
    pub fn keep(
        &self,
        system: &SystemId,
        draft: Draft,
        descriptors: Vec<PathBuf>,
        ports: Vec<(PathBuf, PortAnswer)>,
        games: Arc<[Game]>,
    ) -> bool {
        let Draft { made_for, longest, mut folder } = draft;
        folder.extend(stamps(descriptors));
        let names = |games: &[Game]| games.iter().map(|game| game.filename.clone()).collect::<Vec<_>>();
        let shown = names(&games);
        let kept = Kept { made_for, made_at: Instant::now(), longest, stamps: folder, ports, games };
        let before =
            self.0.lock().unwrap_or_else(PoisonError::into_inner).insert(system.clone(), Arc::new(kept));
        before.is_none_or(|before| names(&before.games) != shown)
    }

    pub fn forget(&self, system: &SystemId) {
        // The games stay known, so that only a real change is a change.
        let mut lists = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(kept) = lists.get_mut(system) {
            *kept = Arc::new(kept.forgotten());
        }
    }

    pub fn forget_all(&self) {
        let mut lists = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        lists.values_mut().for_each(|kept| *kept = Arc::new(kept.forgotten()));
    }
}

impl Kept {
    fn forgotten(&self) -> Self {
        Self {
            made_for: self.made_for.clone(),
            made_at: self.made_at,
            longest: Duration::ZERO,
            stamps: Vec::new(),
            ports: Vec::new(),
            games: self.games.clone(),
        }
    }
}
