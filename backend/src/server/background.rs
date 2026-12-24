//! What runs beside the requests: the table of every feature's watchers, and what happens when one falls.

use std::{pin::Pin, sync::Arc, time::Duration};

use tokio::task::JoinSet;

use crate::{
    App, addons, auth, bezels, bios, controllers, discord, emulators, foundation::log_files, launch, library,
    logs, media, packs, ports, power, profiles, settings, themes, update,
};

type Run = Arc<dyn Fn(App) -> Pin<Box<dyn Future<Output = ()> + Send>> + Send + Sync>;

/// One watcher. It may end by itself; it is dropped at its next `await` when the server stops.
#[derive(Clone)]
pub struct Task {
    name: &'static str,
    run: Run,
}

impl Task {
    /// `Task::new("battery", battery::watch)`, with `async fn watch(app: App)`.
    pub fn new<F, Fut>(name: &'static str, run: F) -> Self
    where
        F: Fn(App) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = ()> + Send + 'static,
    {
        Self { name, run: Arc::new(move |app| Box::pin(run(app))) }
    }
}

fn every_task() -> Vec<Task> {
    let mut tasks = vec![Task::new("log files", cap_logs)];
    for feature in [
        addons::background,
        auth::background,
        bezels::background,
        bios::background,
        controllers::background,
        discord::background,
        emulators::background,
        launch::background,
        library::background,
        logs::background,
        media::background,
        packs::background,
        ports::background,
        power::background,
        profiles::background,
        settings::background,
        themes::background,
        update::background,
    ] {
        tasks.extend(feature());
    }
    tasks
}

/// Runs them all. Dropping it stops them.
pub async fn run_tasks(app: &App) {
    let mut running = JoinSet::new();
    for task in every_task() {
        running.spawn(keep_running(task, app.clone()));
    }
    while running.join_next().await.is_some() {}
}

/// One that panics is started again, later each time: the pads must not stay dead until the next boot.
async fn keep_running(task: Task, app: App) {
    let mut waits = [1, 5].into_iter().map(Duration::from_secs);
    loop {
        // A set, so that dropping this ends the task too.
        let mut alone = JoinSet::new();
        alone.spawn((task.run)(app.clone()));
        match alone.join_next().await {
            Some(Err(fault)) if fault.is_panic() => {
                let wait = waits.next().unwrap_or(Duration::from_secs(60));
                log::error!("{} fell, started again in {wait:?}: {fault}", task.name);
                tokio::time::sleep(wait).await;
            }
            _ => return,
        }
    }
}

async fn cap_logs(app: App) {
    loop {
        tokio::time::sleep(log_files::CAP_EVERY).await;
        let logs = app.paths.logs();
        let capped = app.workers.run("logs", log_files::CAP_EVERY, move || {
            log_files::cap(&logs);
            Ok::<_, crate::foundation::Error>(())
        });
        if let Err(error) = capped.await {
            log::warn!("the logs were not looked at: {}", error.words());
        }
    }
}
