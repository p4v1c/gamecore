//! Listens to every pad: gestures, somebody there, and the mapping wizard. Spec 06 §1.4, §1.5.

use std::time::{Duration, Instant};

use platform::{DeviceId, PadButton, PadEvent};
use tokio::sync::{broadcast, mpsc};

use super::{
    activity::Activity,
    gestures::{Gestures, Scene},
    leave,
};
use crate::{App, foundation::errors::Result, launch, power};

/// The reader itself waits 10 s for SDL.
const START: Duration = Duration::from_secs(12);
/// Joins two files of 600 KB.
const MAPPINGS: Duration = Duration::from_secs(10);

pub async fn watch(app: App) {
    let mut events = match start(&app).await {
        Ok(events) => events,
        Err(error) => {
            let why = error.words();
            log::error!("no controller can be read, so there are no players and no way out of a game: {why}");
            app.controllers.first_look.cancel();
            return;
        }
    };
    if let Err(error) = load_mappings(&app).await {
        log::warn!("the owner's controller mappings are not read: {}", error.words());
    }
    app.controllers.reader_started.cancel();
    let mut news = app.events.subscribe();
    let (mut gestures, mut activity) = (Gestures::default(), Activity::default());
    let mut is_dark = false;
    loop {
        let ring = gestures.next_ring();
        let at = ring.map_or_else(tokio::time::Instant::now, tokio::time::Instant::from_std);
        tokio::select! {
            // In this order: what the last press did to the screen comes before the next press.
            biased;
            frame = news.recv() => match frame {
                Ok(frame) => is_dark = is_dark_after(&frame).unwrap_or(is_dark),
                Err(broadcast::error::RecvError::Lagged(_)) => {}
                Err(broadcast::error::RecvError::Closed) => return,
            },
            event = events.recv() => {
                let Some((device, event)) = event else { return };
                handle(&app, &mut gestures, &mut activity, &device, &event, is_dark);
            }
            () = tokio::time::sleep_until(at), if ring.is_some() => {
                for gesture in gestures.ring(Instant::now()) {
                    tokio::spawn(leave::answer(app.clone(), gesture));
                }
            }
        }
    }
}

fn handle(
    app: &App,
    gestures: &mut Gestures,
    activity: &mut Activity,
    device: &DeviceId,
    event: &PadEvent,
    is_dark: bool,
) {
    let now = Instant::now();
    if let PadEvent::Button { button, is_down } = *event {
        let scene = || Scene { is_in_game: launch::screen_taken(app), is_dark };
        if button == PadButton::Guide && is_down {
            log::info!("guide button on {}", device.0);
        }
        if let Some(gesture) = gestures.on_button(device, button, is_down, now, scene) {
            tokio::spawn(leave::answer(app.clone(), gesture));
        }
    }
    // After the gesture: it must know that this press found the screen dark.
    if activity.is_somebody_there(device, event) {
        power::on_input(app);
    }
    match event {
        PadEvent::Added => app.controllers.is_changed.notify_one(),
        PadEvent::Gone => {
            gestures.on_gone(device);
            app.controllers.is_changed.notify_one();
            app.controllers.capture.hear(device, event);
        }
        PadEvent::Raw(_) => app.controllers.capture.hear(device, event),
        _ => {}
    }
}

/// The events of the reader, on a channel that can be waited for.
async fn start(app: &App) -> Result<mpsc::UnboundedReceiver<(DeviceId, PadEvent)>> {
    let (reader, facts) = (app.machine.pad_reader.clone(), app.machine.pad_facts.clone());
    let from_reader = app.workers.run("the controllers", START, move || reader.start(facts)).await?;
    let (sender, receiver) = mpsc::unbounded_channel();
    // A thread of its own, which waits for as long as the server lives: one of the workers would hold a place
    // for ever, and the stop of the server.
    std::thread::Builder::new().name("pad-events".to_owned()).spawn(move || {
        while let Ok(event) = from_reader.recv() {
            if sender.send(event).is_err() {
                return;
            }
        }
    })?;
    Ok(receiver)
}

/// Tells the reader what the emulators are told: a pad the owner has mapped has a guide button here too.
pub async fn load_mappings(app: &App) -> Result<()> {
    let of_work = app.clone();
    let work = move || match super::mapping_file(&of_work) {
        Some(file) => of_work.machine.pad_reader.load_mappings(&file),
        None => Ok(()),
    };
    app.workers.run("the controllers", MAPPINGS, work).await
}

/// `None`: this event says nothing of the screen.
fn is_dark_after(frame: &str) -> Option<bool> {
    let name = frame.strip_prefix(r#"{"event":"standby:"#)?;
    Some(!name.starts_with("exit"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::foundation::Event;

    #[test]
    fn the_screen_is_dark_from_the_first_standby_event_to_the_exit() {
        let after = |event: &Event| is_dark_after(&event.to_frame());
        assert_eq!(after(&Event::StandbyScreensaver {}), Some(true));
        assert_eq!(after(&Event::StandbySleep {}), Some(true));
        assert_eq!(after(&Event::StandbyExit {}), Some(false));
        assert_eq!(after(&Event::PowerSleeping {}), None);
    }
}
