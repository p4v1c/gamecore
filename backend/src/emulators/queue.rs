//! One change of the catalogue at a time, asked by the page and told line by line.

use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

use super::commands::{self, Run};
use crate::{
    App,
    controllers,
    foundation::{Error, PackId, errors::Result, events::Event, worker::Slow},
    packs,
};

/// No hang: each step has a limit of its own, and a download may take two hours.
const LIMIT: Duration = Duration::from_secs(6 * 3600);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Install,
    Reconfigure,
    Remove,
}

impl Action {
    pub fn name(self) -> &'static str {
        match self {
            Self::Install => "install",
            Self::Reconfigure => "reconfigure",
            Self::Remove => "remove",
        }
    }
}

/// Whether one runs.
#[derive(Debug, Default)]
pub struct Queue(AtomicBool);

impl Queue {
    pub fn is_busy(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

/// Answers when it has begun. The rest is told by `catalog:log` and `catalog:done`.
pub async fn start(app: &App, action: Action, id: PackId) -> Result<()> {
    let (of_worker, wanted) = (app.clone(), id.clone());
    let find = move || Ok::<_, Error>(packs::pack(&of_worker, &wanted));
    let found = app.workers.run("the catalogue", Duration::from_secs(30), find).await?;
    let pack = found
        .filter(|pack| action != Action::Install || commands::is_offered(pack))
        .ok_or_else(|| Error::not_found(format!("no pack named '{id}'")))?;
    if app.emulators.queue.0.swap(true, Ordering::SeqCst) {
        return Err(Error::conflict("another catalogue operation is running"));
    }
    let app = app.clone();
    tokio::spawn(async move {
        let of_worker = app.clone();
        let work = move || {
            let mut say = |line: &str| {
                log::info!("emulators: {line}");
                of_worker.events.send(&Event::CatalogLog { line: line.to_owned() });
            };
            let mut run = Run::new(&of_worker, &mut say);
            let asked = [pack];
            let done = match action {
                Action::Install => commands::install(&mut run, &asked),
                Action::Reconfigure => commands::reconfigure(&mut run, &asked),
                Action::Remove => commands::remove(&mut run, &asked, false),
            };
            if let Err(error) = done {
                run.stop(&error);
            }
            Ok::<_, Error>(run.failure())
        };
        // A panic comes back as an error too: the place is always given back.
        let failure = match app.workers.run_slow(Slow::Installs, LIMIT, work).await {
            Ok(failure) => failure,
            Err(error) => {
                log::error!("emulators: {} {id}: {}", action.name(), error.words());
                Some(error.words())
            }
        };
        if action != Action::Remove {
            controllers::request_reprofile(&app);
        }
        // Before the news: a page may answer it with the next one.
        app.emulators.queue.0.store(false, Ordering::SeqCst);
        app.events.send(&Event::CatalogDone {
            action: action.name().to_owned(),
            id: id.as_str().to_owned(),
            success: failure.is_none(),
            message: failure.unwrap_or_default(),
        });
    });
    Ok(())
}
