//! Who answers BlueZ while a device is paired. Without an agent every pairing is refused.

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use zbus::{Connection, ObjectPath, OwnedObjectPath};

use super::{BLUEZ, call};

const PATH: &str = "/org/gamecore/agent";
const MANAGER: &str = "org.bluez.AgentManager1";
/// "Just works", as pads and headsets do: nobody here can type a number.
const ABILITIES: &str = "NoInputNoOutput";

#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "org.bluez.Error")]
enum Refusal {
    #[zbus(error)]
    ZBus(zbus::Error),
    Rejected(String),
}

/// Says yes to one device, which the player has just chosen on the screen, and no to a stranger in range.
struct Agent {
    chosen: OwnedObjectPath,
    is_pin_asked: Arc<AtomicBool>,
}

impl Agent {
    fn check(&self, device: &OwnedObjectPath) -> Result<(), Refusal> {
        if *device == self.chosen {
            return Ok(());
        }
        Err(Refusal::Rejected("nobody chose this device".to_owned()))
    }

    fn refuse<T>(&self, device: &OwnedObjectPath) -> Result<T, Refusal> {
        self.check(device)?;
        self.is_pin_asked.store(true, Ordering::SeqCst);
        Err(Refusal::Rejected("a PIN cannot be typed here".to_owned()))
    }
}

#[zbus::interface(name = "org.bluez.Agent1")]
impl Agent {
    fn release(&self) {}

    fn cancel(&self) {}

    fn request_confirmation(&self, device: OwnedObjectPath, _passkey: u32) -> Result<(), Refusal> {
        self.check(&device)
    }

    fn request_authorization(&self, device: OwnedObjectPath) -> Result<(), Refusal> {
        self.check(&device)
    }

    fn authorize_service(&self, device: OwnedObjectPath, _uuid: String) -> Result<(), Refusal> {
        self.check(&device)
    }

    fn request_pin_code(&self, device: OwnedObjectPath) -> Result<String, Refusal> {
        self.refuse(&device)
    }

    fn request_passkey(&self, device: OwnedObjectPath) -> Result<u32, Refusal> {
        self.refuse(&device)
    }

    /// The device waits for this number to be typed on itself, and nobody sees it here.
    fn display_pin_code(&self, device: OwnedObjectPath, _pin: String) -> Result<(), Refusal> {
        self.refuse(&device)
    }

    fn display_passkey(&self, device: OwnedObjectPath, _passkey: u32, _entered: u16) {
        let _ = self.refuse::<()>(&device);
    }
}

/// Registered until its connection is closed.
pub struct Registered {
    is_pin_asked: Arc<AtomicBool>,
}

impl Registered {
    pub fn was_asked_for_a_pin(&self) -> bool {
        self.is_pin_asked.load(Ordering::SeqCst)
    }
}

/// `chosen`: the path of the device to pair.
pub async fn register(bus: &Connection, chosen: &str) -> zbus::Result<Registered> {
    let is_pin_asked = Arc::<AtomicBool>::default();
    let chosen = ObjectPath::try_from(chosen)?.into();
    let agent = Agent { chosen, is_pin_asked: is_pin_asked.clone() };
    bus.object_server().at(PATH, agent).await?;
    let path = ObjectPath::try_from(PATH)?;
    call(bus, "/org/bluez", MANAGER, "RegisterAgent", &(&path, ABILITIES)).await?;
    // What a device asks by itself goes to the default one. The one of a desktop may keep the place.
    if let Err(error) = call(bus, "/org/bluez", MANAGER, "RequestDefaultAgent", &path).await {
        log::info!("{BLUEZ}: another agent stays the default one: {error}");
    }
    Ok(Registered { is_pin_asked })
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec 08 R74
    #[test]
    fn a_stranger_in_range_is_refused_while_a_pad_is_paired() {
        let device = |name: &str| OwnedObjectPath::try_from(format!("/org/bluez/hci0/{name}")).unwrap();
        let agent = Agent { chosen: device("dev_1"), is_pin_asked: Arc::default() };
        assert!(agent.request_confirmation(device("dev_1"), 1).is_ok());
        assert!(agent.request_confirmation(device("dev_2"), 1).is_err());
        assert!(agent.request_authorization(device("dev_2")).is_err());
        assert!(agent.request_pin_code(device("dev_2")).is_err());
        assert!(!agent.is_pin_asked.load(Ordering::SeqCst), "the pad did not ask for one");
        assert!(agent.request_pin_code(device("dev_1")).is_err());
        assert!(agent.is_pin_asked.load(Ordering::SeqCst));
    }
}
