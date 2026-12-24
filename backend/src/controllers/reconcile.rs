//! The task that keeps places and emulators in step with the pads that are there. Spec 06 §1.3.
//!
//! What an emulator stores of a pad depends on the others: its number, and how many have the same name. So
//! every change of the roster is worked through from the start, always in the order below.

use std::{collections::HashMap, time::Duration};

use platform::{DeviceId, PadInfo};

use super::{
    ConnectedPad,
    names::{self, NameSource, PadName},
    profiling::{self, PLAYERS, SetUp},
    roster::{Due, Watch},
    sdl_answers,
};
use crate::{
    App,
    foundation::{Event, PackId, errors::Result, worker::Deadline},
    launch,
};

const FAMILY: &str = "the controllers";
/// The pads announce themselves: this is for what failed the last time, and for refused devices.
const LOOK_EVERY: Duration = Duration::from_secs(3);
/// A pad that has just come is not there yet for the SDL of the questions.
const SETTLE: Duration = Duration::from_millis(500);
/// SDL3 is asked once for all pads, and once more when one of them is not in the answer.
const NAME_LIMIT: Duration = Duration::from_secs(2 * sdl_answers::ASK.as_secs() + 2);
/// Every emulator, each with its questions to an SDL.
const SET_UP_LIMIT: Duration = Duration::from_secs(120);
/// Files only.
const RELEASE_LIMIT: Duration = Duration::from_secs(20);

pub async fn watch(app: App) {
    let controllers = &app.controllers;
    controllers.reader_started.cancelled().await;
    controllers.roster().watch = Watch::Starting;
    let mut refused = None;
    let mut is_first = true;
    loop {
        // Those that are there at the start have been for long.
        if !is_first {
            tokio::time::sleep(SETTLE).await;
        }
        tell_refused(&app, &mut refused).await;
        let gone = controllers.roster().look(app.machine.pad_reader.pads());
        if let Some(gone) = gone {
            reconcile(&app, gone, is_first).await;
        }
        controllers.roster().watch = Watch::On;
        controllers.first_look.cancel();
        is_first = false;
        let _ = tokio::time::timeout(LOOK_EVERY, controllers.is_changed.notified()).await;
    }
}

async fn reconcile(app: &App, gone: Vec<(u8, String)>, is_first: bool) {
    for (player, label) in gone {
        log::info!("controller {player} disconnected ({label})");
        app.events.send(&Event::PadDisconnected { player: Some(player), label });
    }
    let sessions = launch::session(app);
    let is_game_there = sessions.front.is_some() || !sessions.background.is_empty();
    let arrived = app.controllers.roster().seat(!is_game_there);
    app.controllers.first_look.cancel();
    let present: Vec<PadInfo> =
        app.controllers.roster().pads().iter().map(|pad| pad.device.clone()).collect();
    let names = resolve(app, present).await;
    app.controllers.roster().name(&names);

    // At every change, and not only at a departure: pads that were unplugged while the PC was off have left
    // without a word. Before the setup, so that a place is free when somebody takes it.
    free_places(app, None, RELEASE_LIMIT).await;
    let due = app.controllers.roster().due();
    let mut done = HashMap::new();
    for due in due {
        if let Some(set_up) = set_up(app, &due).await {
            done.insert(due.pad.device.device.clone(), set_up);
        }
    }
    if !is_first {
        announce(app, &arrived, &names, &done).await;
    }
}

/// The names SDL3 gives. A question that hangs leaves the measured ones.
async fn resolve(app: &App, pads: Vec<PadInfo>) -> Vec<(PadInfo, PadName)> {
    let (of_work, asked) = (app.clone(), pads.clone());
    let work = move || {
        let named = |pad: PadInfo| {
            let name = names::resolve(&of_work, &pad);
            (pad, name)
        };
        Ok::<_, crate::foundation::Error>(asked.into_iter().map(named).collect())
    };
    app.workers.run(FAMILY, NAME_LIMIT, work).await.unwrap_or_else(|error| {
        log::warn!("SDL3 did not name the controllers: {}", error.words());
        let measured = |pad: PadInfo| {
            let name = names::without_sdl(app, &pad);
            (pad, name)
        };
        pads.into_iter().map(measured).collect()
    })
}

/// Takes the players without a pad out of every emulator, or of `only`. After `limit` nothing is written any
/// more: a game may have started.
pub async fn free_places(app: &App, only: Option<PackId>, limit: Duration) {
    let occupied = app.controllers.roster().occupied();
    let deadline = Deadline::after(limit);
    let (of_work, of_deadline) = (app.clone(), deadline.clone());
    let work = move || {
        let mut freed = Vec::new();
        for player in (1..=PLAYERS).filter(|player| !occupied.contains(player)) {
            freed.extend(profiling::release(&of_work, player, &occupied, only.as_ref(), &of_deadline)?);
        }
        Ok::<_, crate::foundation::Error>(freed)
    };
    let freed = app.workers.run(FAMILY, limit, work).await;
    deadline.close();
    match freed {
        Ok(freed) if freed.is_empty() => {}
        Ok(freed) => log::info!("places of absent players freed: {}", freed.join("; ")),
        Err(error) => log::warn!("the places of absent players are not freed: {}", error.words()),
    }
}

async fn set_up(app: &App, due: &Due) -> Option<SetUp> {
    let deadline = Deadline::after(SET_UP_LIMIT);
    let (of_work, pad, of_deadline) = (app.clone(), due.pad.clone(), deadline.clone());
    let work = move || profiling::set_up(&of_work, &pad, &of_deadline);
    let done: Result<SetUp> = app.workers.run(FAMILY, SET_UP_LIMIT, work).await;
    deadline.close();
    let ConnectedPad { player, label, .. } = &due.pad;
    let player = player.unwrap_or_default();
    let (is_done, set_up) = match done {
        Ok(set_up) => {
            // Also when nothing was written: else it looks like a pass that never was.
            let written =
                if set_up.written.is_empty() { "no emulator".into() } else { set_up.written.join("; ") };
            log::info!("player {player} set up ({label}, {}): {written}", due.pad.identity());
            (set_up.given_up.is_empty(), Some(set_up))
        }
        Err(error) => {
            log::warn!("player {player} ({label}) is not set up: {}", error.words());
            (false, None)
        }
    };
    if is_done {
        app.controllers.roster().settle(due);
    } else if due.is_last_try {
        log::warn!("player {player} ({label}): given up until it connects again");
    }
    set_up
}

async fn announce(
    app: &App,
    arrived: &[PadInfo],
    names: &[(PadInfo, PadName)],
    done: &HashMap<DeviceId, SetUp>,
) {
    for pad in arrived {
        let Some(player) = app.controllers.roster().player_of(pad) else { continue };
        let name = names.iter().find(|(named, _)| named.device == pad.device).map(|(_, name)| name.source);
        let is_known = name.is_some_and(|source| source != NameSource::Unknown) || {
            // SDL3 may only have been too early, and "is not recognised" sends the player to the wizard.
            tokio::time::sleep(SETTLE).await;
            let again = resolve(app, vec![pad.clone()]).await;
            again.iter().any(|(_, name)| name.source != NameSource::Unknown)
        };
        let set_up = done.get(&pad.device);
        log::info!("controller {player} connected ({})", pad.name);
        app.events.send(&Event::PadConnected {
            player: Some(player),
            label: pad.name.clone(),
            vendor: names::hex(pad.vendor),
            product: names::hex(pad.product),
            unmapped: !is_known,
            unconfigured: set_up.map(|done| done.given_up.clone()).unwrap_or_default(),
            // One emulator the owner keeps is a choice they see in the settings. A pad that does nothing
            // anywhere has to be explained.
            autoconfig_off: set_up
                .filter(|done| done.written.is_empty())
                .map(|done| done.left_to_owner.clone())
                .unwrap_or_default(),
        });
    }
}

/// A pad the account may not read looks like no pad at all: said once at each change of their number.
async fn tell_refused(app: &App, told: &mut Option<usize>) {
    /// A folder of the kernel.
    const LIMIT: Duration = Duration::from_secs(5);
    let facts = app.machine.pad_facts.clone();
    let counted =
        app.workers.run(FAMILY, LIMIT, move || Ok::<_, crate::foundation::Error>(facts.refused_devices()));
    let Ok(Some((refused, of))) = counted.await else { return };
    if is_news(told, refused) {
        log::warn!(
            "{refused} of {of} input devices cannot be read: a controller among them does nothing. The \
             account of GameCore must be in the group `input`"
        );
    }
}

fn is_news(told: &mut Option<usize>, refused: usize) -> bool {
    told.replace(refused).unwrap_or(0) != refused && refused > 0
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec 06 R21
    #[test]
    fn refused_devices_are_said_once_per_change() {
        let mut told = None;
        let said = [0, 2, 2, 3, 0, 0, 2].map(|refused| is_news(&mut told, refused));
        assert_eq!(said, [false, true, false, true, false, false, true]);
    }
}
