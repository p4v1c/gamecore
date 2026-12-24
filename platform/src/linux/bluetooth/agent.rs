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

/// Says yes: the player has just chosen this device on the screen.
struct Agent {
    is_pin_asked: Arc<AtomicBool>,
}

impl Agent {
    fn refuse<T>(&self) -> Result<T, Refusal> {
        self.is_pin_asked.store(true, Ordering::SeqCst);
        Err(Refusal::Rejected("a PIN cannot be typed here".to_owned()))
    }
}

#[zbus::interface(name = "org.bluez.Agent1")]
impl Agent {
    fn release(&self) {}

    fn cancel(&self) {}

    fn request_confirmation(&self, _device: OwnedObjectPath, _passkey: u32) {}

    fn request_authorization(&self, _device: OwnedObjectPath) {}

    fn authorize_service(&self, _device: OwnedObjectPath, _uuid: String) {}

    fn request_pin_code(&self, _device: OwnedObjectPath) -> Result<String, Refusal> {
        self.refuse()
    }

    fn request_passkey(&self, _device: OwnedObjectPath) -> Result<u32, Refusal> {
        self.refuse()
    }

    /// The device waits for this number to be typed on itself, and nobody sees it here.
    fn display_pin_code(&self, _device: OwnedObjectPath, _pin: String) -> Result<(), Refusal> {
        self.refuse()
    }

    fn display_passkey(&self, _device: OwnedObjectPath, _passkey: u32, _entered: u16) {
        self.is_pin_asked.store(true, Ordering::SeqCst);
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

pub async fn register(bus: &Connection) -> zbus::Result<Registered> {
    let is_pin_asked = Arc::<AtomicBool>::default();
    bus.object_server().at(PATH, Agent { is_pin_asked: is_pin_asked.clone() }).await?;
    let path = ObjectPath::try_from(PATH)?;
    call(bus, "/org/bluez", MANAGER, "RegisterAgent", &(&path, ABILITIES)).await?;
    // What a device asks by itself goes to the default one. The one of a desktop may keep the place.
    if let Err(error) = call(bus, "/org/bluez", MANAGER, "RequestDefaultAgent", &path).await {
        log::info!("{BLUEZ}: another agent stays the default one: {error}");
    }
    Ok(Registered { is_pin_asked })
}
