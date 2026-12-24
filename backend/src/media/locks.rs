//! One lock for each game: two games never wait for each other, two questions about one do.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
};

use tokio::sync::{Mutex as AsyncMutex, OwnedMutexGuard};

#[derive(Default)]
pub struct Locks(Mutex<HashMap<PathBuf, Arc<AsyncMutex<()>>>>);

impl Locks {
    /// `folder` is where the media of the game are.
    pub async fn lock(&self, folder: &Path) -> OwnedMutexGuard<()> {
        let lock = {
            let mut locks = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            // Those nobody holds nor waits for.
            locks.retain(|_, lock| Arc::strong_count(lock) > 1);
            Arc::clone(locks.entry(folder.to_owned()).or_default())
        };
        lock.lock_owned().await
    }
}
