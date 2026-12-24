//! SDL, loaded at run time: the pad reader of the server, and the questions asked to an emulator's own SDL.
//! The same code on both systems; what differs is in `PadFacts`. Spec 06 §5.3 to §5.5, §1.11.

mod events;
mod library;
mod probe;
mod reader;

use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        mpsc::{Receiver, Sender, channel, sync_channel},
    },
    thread,
    time::Duration,
};

use crate::{Bus, DeviceId, Error, PadEvent, PadFacts, PadInfo, PadReader, Result, SdlPad, SdlQuestion};

pub use probe::probe;

/// SDL opens every pad as it starts; a Bluetooth one that sleeps may take seconds.
const START: Duration = Duration::from_secs(10);

/// What the thread of SDL and the rest of the server both touch.
#[derive(Default)]
struct Shared {
    pads: Mutex<Vec<PadInfo>>,
    listener: Mutex<Option<Sender<(DeviceId, PadEvent)>>>,
    /// A mapping file the thread has not read yet.
    new_mappings: Mutex<Option<PathBuf>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Shared {
    fn send(&self, device: DeviceId, event: PadEvent) {
        if let Some(listener) = &*lock(&self.listener) {
            // Nobody listens any more: the server is stopping.
            let _ = listener.send((device, event));
        }
    }

    fn snapshot(&self) -> Vec<PadInfo> {
        lock(&self.pads).clone()
    }

    /// `false`: it was there already, and is only described anew.
    fn keep(&self, pad: PadInfo) -> bool {
        let mut pads = lock(&self.pads);
        match pads.iter_mut().find(|known| known.device == pad.device) {
            Some(known) => {
                *known = pad;
                false
            }
            None => {
                pads.push(pad);
                pads.sort_by_key(|pad| pad.device.number());
                true
            }
        }
    }

    fn forget(&self, device: &DeviceId) {
        lock(&self.pads).retain(|pad| pad.device != *device);
    }
}

/// The pads of this PC.
#[derive(Default)]
pub struct SdlPads {
    shared: Arc<Shared>,
    /// Kept for the questions. `None`: not started, or SDL did not start.
    facts: Mutex<Option<Arc<dyn PadFacts>>>,
}

impl PadReader for SdlPads {
    fn start(&self, facts: Arc<dyn PadFacts>) -> Result<Receiver<(DeviceId, PadEvent)>> {
        let (sender, receiver) = channel();
        *lock(&self.shared.listener) = Some(sender);
        let mut running = lock(&self.facts);
        if running.is_some() {
            return Ok(receiver);
        }
        let (started, answer) = sync_channel(1);
        let (of_thread, shared) = (facts.clone(), self.shared.clone());
        thread::Builder::new()
            .name("sdl-pads".to_owned())
            .spawn(move || reader::run(of_thread, shared, &started))?;
        answer.recv_timeout(START).map_err(|_| Error::TimedOut)??;
        *running = Some(facts);
        Ok(receiver)
    }

    fn pads(&self) -> Vec<PadInfo> {
        self.shared.snapshot()
    }

    fn load_mappings(&self, file: &Path) -> Result<()> {
        *lock(&self.shared.new_mappings) = Some(file.to_owned());
        Ok(())
    }

    fn ask_sdl(&self, question: &SdlQuestion) -> Result<Vec<SdlPad>> {
        let facts = lock(&self.facts).clone().ok_or(Error::Unavailable)?;
        probe::ask(facts.as_ref(), question)
    }
}

/// `40-1b-5f-b9-ea-8d` and `401b5fb9ea8d` are `40:1b:5f:b9:ea:8d`. Anything else is no address.
/// spec 06 R9
pub(crate) fn normalize_address(text: &str) -> Option<String> {
    let digits: String = text.chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_lowercase();
    if digits.len() != 12 || !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) || digits == "000000000000"
    {
        return None;
    }
    let pairs: Vec<&str> = (0..12).step_by(2).filter_map(|at| digits.get(at..at + 2)).collect();
    Some(pairs.join(":"))
}

/// The first two bytes of a GUID, little endian. spec 06 R15
fn bus_of(guid: [u8; 16]) -> Bus {
    match u16::from_le_bytes([guid[0], guid[1]]) {
        3 => Bus::Usb,
        5 => Bus::Bluetooth,
        _ => Bus::Other,
    }
}

/// A GUID, or a mapping line that begins with one, without the checksum of the pad's name in bytes 2 and 3.
///
/// SDL2 puts it there since 2.26; the SDL of RetroArch has none and SDL3 gives some pads another name. Both
/// ignore a line that carries it, and every SDL takes one that does not.
pub fn without_checksum(guid: &str) -> String {
    match (guid.get(..4), guid.get(8..)) {
        (Some(bus), Some(rest)) => format!("{bus}0000{rest}"),
        _ => guid.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec 06 R9
    #[test]
    fn a_serial_that_is_an_address_is_written_as_one() {
        for serial in ["40-1b-5f-b9-ea-8d", "401B5FB9EA8D", "40:1b:5f:b9:ea:8d"] {
            assert_eq!(normalize_address(serial).as_deref(), Some("40:1b:5f:b9:ea:8d"), "{serial}");
        }
        for other in ["", "usb-0000:00:14.0", "SN1234567890", "00:00:00:00:00:00"] {
            assert_eq!(normalize_address(other), None, "{other}");
        }
    }

    // spec 06 R15
    #[test]
    fn the_bus_is_read_from_the_guid() {
        let mut guid = [0; 16];
        assert_eq!(bus_of(guid), Bus::Other);
        guid[0] = 5;
        assert_eq!(bus_of(guid), Bus::Bluetooth);
        guid[0] = 3;
        assert_eq!(bus_of(guid), Bus::Usb);
    }

    // spec 06 R52
    #[test]
    fn a_guid_is_kept_without_the_checksum_of_the_name() {
        assert_eq!(without_checksum("05008fe54c050000cc09000000006800"), "050000004c050000cc09000000006800");
        assert_eq!(without_checksum("0500"), "0500");
    }
}
