//! Notices that a game ended by itself. One task for all of them, and for those a former server started.

use std::{collections::HashMap, time::Duration};

use platform::SavedTree;

use super::{ending, session_file};
use crate::{App, foundation::RunId};

const LOOK_EVERY: Duration = Duration::from_millis(500);

pub async fn watch(app: App) {
    let mut known: HashMap<RunId, SavedTree> = HashMap::new();
    loop {
        // Nothing runs: nothing to look at, and no reason to wake the processor.
        app.launch.sessions.wait_for_one().await;
        tokio::time::sleep(LOOK_EVERY).await;
        ending::finish_the_dead(&app).await;

        // Windows: a launcher may start the game and leave. The next server must look for the one that stays.
        let now: HashMap<_, _> =
            app.launch.sessions.all().iter().map(|session| (session.run, session.tree.saved())).collect();
        let has_moved = now.iter().any(|(run, tree)| known.get(run).is_some_and(|before| before != tree));
        known = now;
        if has_moved {
            session_file::save(&app).await;
        }
    }
}
