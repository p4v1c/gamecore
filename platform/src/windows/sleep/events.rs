//! What Windows says of a sleep and a wake, on a thread of its own. A Modern Standby PC promises neither: its
//! screen going off and on is then what tells.

use std::{
    ffi::c_void,
    sync::mpsc::{Receiver, SyncSender, sync_channel},
    time::Duration,
};

use windows::Win32::{
    Foundation::{HANDLE, WIN32_ERROR},
    System::{
        Power::{
            DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS, POWERBROADCAST_SETTING,
            PowerRegisterSuspendResumeNotification, PowerSettingRegisterNotification,
        },
        SystemServices::GUID_CONSOLE_DISPLAY_STATE,
    },
    UI::WindowsAndMessaging::{
        DEVICE_NOTIFY_CALLBACK, PBT_APMRESUMEAUTOMATIC, PBT_APMSUSPEND, PBT_POWERSETTINGCHANGE,
    },
};

use super::refused;
use crate::{Result, SleepHold, SystemEvent};

const QUEUE: usize = 32;
/// Windows sleeps anyway about 2 s after it said so.
const LONGEST_HOLD: Duration = Duration::from_millis(1800);

/// Until the program ends: Windows is never told to stop, so what it calls and hands over is never freed.
pub fn follow() -> Result<Receiver<SystemEvent>> {
    let (sender, receiver) = sync_channel(QUEUE);
    let context: &'static SyncSender<SystemEvent> = Box::leak(Box::new(sender));
    let subscription: &'static mut DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS =
        Box::leak(Box::new(DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS {
            Callback: Some(on_power),
            Context: std::ptr::from_ref(context).cast_mut().cast(),
        }));
    let recipient = HANDLE(std::ptr::from_mut(subscription).cast());
    let mut registration = std::ptr::null_mut();
    // SAFETY: the subscription and what it leads to live as long as the program.
    let code = unsafe {
        PowerRegisterSuspendResumeNotification(DEVICE_NOTIFY_CALLBACK, recipient, &raw mut registration)
    };
    done(code)?;
    // SAFETY: as above, and the GUID is a constant.
    let code = unsafe {
        PowerSettingRegisterNotification(
            &GUID_CONSOLE_DISPLAY_STATE,
            DEVICE_NOTIFY_CALLBACK,
            recipient,
            &raw mut registration,
        )
    };
    done(code)?;
    Ok(receiver)
}

fn done(code: WIN32_ERROR) -> Result<()> {
    code.ok().map_err(refused)
}

unsafe extern "system" fn on_power(context: *const c_void, kind: u32, setting: *const c_void) -> u32 {
    // SAFETY: the context given by `follow`, which lives as long as the program.
    let events = unsafe { &*context.cast::<SyncSender<SystemEvent>>() };
    match kind {
        PBT_APMSUSPEND => announce_sleep(events),
        PBT_APMRESUMEAUTOMATIC => send(events, SystemEvent::Woke),
        PBT_POWERSETTINGCHANGE if !setting.is_null() => {
            // SAFETY: Windows gives this structure with this kind, and the state follows its head.
            let [state] = unsafe { (*setting.cast::<POWERBROADCAST_SETTING>()).Data };
            if let Some(event) = screen_event(state) {
                send(events, event);
            }
        }
        _ => {}
    }
    0
}

/// The state is a number of four bytes, the lowest first, and never above 2. 2 is dimmed: still lit.
fn screen_event(state: u8) -> Option<SystemEvent> {
    match state {
        0 => Some(SystemEvent::ScreenOff),
        1 => Some(SystemEvent::ScreenOn),
        _ => None,
    }
}

/// Windows waits for this function to end: it does once the hold is dropped.
fn announce_sleep(events: &SyncSender<SystemEvent>) {
    let (guard, released) = sync_channel::<()>(1);
    send(events, SystemEvent::GoingToSleep(SleepHold::new(guard)));
    let _ = released.recv_timeout(LONGEST_HOLD);
}

/// Never waits: this is a thread of Windows.
fn send(events: &SyncSender<SystemEvent>, event: SystemEvent) {
    if let Err(error) = events.try_send(event) {
        log::warn!("a sleep or a wake was not read: {error}");
    }
}

#[cfg(test)]
mod tests {
    use std::{thread, time::Instant};

    use super::*;

    // spec 08 R42, R49
    #[test]
    fn windows_waits_for_the_hold_and_no_longer_than_it_would() {
        let (sender, events) = sync_channel(1);
        let reader = thread::spawn(move || {
            let event = events.recv().unwrap();
            thread::sleep(Duration::from_millis(50));
            drop(event);
        });
        let start = Instant::now();
        announce_sleep(&sender);
        assert!((Duration::from_millis(50)..LONGEST_HOLD).contains(&start.elapsed()));
        reader.join().unwrap();
        let start = Instant::now();
        announce_sleep(&sender);
        assert!(start.elapsed() < LONGEST_HOLD, "nobody reads: nothing to wait for");
    }

    // spec 08 R43
    #[test]
    fn a_dimmed_screen_is_still_lit() {
        assert!(matches!(screen_event(0), Some(SystemEvent::ScreenOff)));
        assert!(matches!(screen_event(1), Some(SystemEvent::ScreenOn)));
        assert!(screen_event(2).is_none());
    }
}
