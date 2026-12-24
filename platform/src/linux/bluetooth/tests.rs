//! An invented BlueZ on a bus of our own.

use std::{
    io::{BufRead, BufReader},
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex},
};

use zbus::{ObjectPath, OwnedObjectPath, OwnedVariant, message::Header};

use super::*;

const PATH: &str = "/org/bluez/hci1/dev_02_00_00_00_00_03";
const ADDRESS: &str = "02:00:00:00:00:03";

type Notes = Arc<Mutex<Vec<String>>>;

fn note(notes: &Notes, what: impl Into<String>) {
    notes.lock().unwrap().push(what.into());
}

struct Root;

#[zbus::interface(name = "org.freedesktop.DBus.ObjectManager")]
impl Root {
    fn get_managed_objects(
        &self,
    ) -> HashMap<OwnedObjectPath, HashMap<String, HashMap<String, OwnedVariant>>> {
        let text = |text: &str| OwnedVariant::try_from(Variant::from(text)).unwrap();
        let flag = |flag: bool| OwnedVariant::try_from(Variant::from(flag)).unwrap();
        let path = |path: &str| OwnedObjectPath::try_from(path).unwrap();
        let device = |address: &str, name: Option<&str>, is_paired: bool| {
            let mut properties = HashMap::from([
                ("Address".to_owned(), text(address)),
                ("Alias".to_owned(), text(name.unwrap_or("02-00-00-00-00-04"))),
                ("Paired".to_owned(), flag(is_paired)),
                ("Connected".to_owned(), flag(is_paired)),
            ]);
            // What the device calls itself, whatever its owner called it.
            properties.extend(name.map(|_| ("Name".to_owned(), text("Wireless Controller"))));
            HashMap::from([(DEVICE.to_owned(), properties)])
        };
        let adapter = |is_on| {
            HashMap::from([(ADAPTER.to_owned(), HashMap::from([("Powered".to_owned(), flag(is_on))]))])
        };
        HashMap::from([
            (path("/org/bluez/hci0"), adapter(false)),
            (path("/org/bluez/hci1"), adapter(true)),
            (path("/org/bluez/hci1/dev_1"), device("02:00:00:00:00:01", Some("A pad"), true)),
            (path(PATH), device(ADDRESS, Some("A speaker"), false)),
            (path("/org/bluez/hci1/dev_4"), device("02:00:00:00:00:04", None, false)),
        ])
    }
}

/// Keeps who registered an agent, to ask it while a device is paired.
struct Agents(Notes, Arc<Mutex<String>>);

#[zbus::interface(name = "org.bluez.AgentManager1")]
impl Agents {
    fn register_agent(&self, _path: OwnedObjectPath, abilities: &str, #[zbus(header)] header: Header<'_>) {
        *self.1.lock().unwrap() = header.sender().unwrap().to_string();
        note(&self.0, format!("agent {abilities}"));
    }

    fn request_default_agent(&self, _path: OwnedObjectPath) {
        note(&self.0, "default agent");
    }
}

/// `hci0` is off and has no device: a dongle beside the radio in use.
struct Adapter {
    notes: Notes,
    is_on: bool,
}

impl Adapter {
    fn answer(&self, what: impl Into<String>) -> std::result::Result<(), Refusal> {
        if !self.is_on {
            return Err(Refusal::Failed("Resource Not Ready".to_owned()));
        }
        note(&self.notes, what);
        Ok(())
    }
}

#[zbus::interface(name = "org.bluez.Adapter1")]
impl Adapter {
    fn start_discovery(&self) -> std::result::Result<(), Refusal> {
        self.answer("search")
    }

    fn stop_discovery(&self) -> std::result::Result<(), Refusal> {
        self.answer("end of the search")
    }

    fn remove_device(&self, device: OwnedObjectPath) -> std::result::Result<(), Refusal> {
        self.answer(format!("remove {}", device.as_str()))
    }
}

#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "org.bluez.Error")]
enum Refusal {
    #[zbus(error)]
    ZBus(zbus::Error),
    Failed(String),
}

struct Device {
    notes: Notes,
    agent: Arc<Mutex<String>>,
    /// What the device asks of the agent: a method of `Agent1`.
    asks: &'static str,
}

#[zbus::interface(name = "org.bluez.Device1")]
impl Device {
    async fn pair(&self, #[zbus(connection)] bus: &Connection) -> zbus::fdo::Result<()> {
        let agent = self.agent.lock().unwrap().clone();
        let path = ObjectPath::try_from(PATH).unwrap();
        let to = Some(agent.as_str());
        let (place, interface) = ("/org/gamecore/agent", Some("org.bluez.Agent1"));
        let answer = match self.asks {
            "RequestConfirmation" => {
                bus.call_method(to, place, interface, self.asks, &(path, 123_456_u32)).await
            }
            method => bus.call_method(to, place, interface, method, &path).await,
        };
        note(&self.notes, format!("pair: {} {}", self.asks, if answer.is_ok() { "yes" } else { "no" }));
        answer.map(|_| ()).map_err(|_| zbus::fdo::Error::Failed("Authentication Failed".to_owned()))
    }

    fn cancel_pairing(&self) {}

    fn connect(&self) -> std::result::Result<(), Refusal> {
        note(&self.notes, "connect");
        Err(Refusal::Failed("br-connection-page-timeout".to_owned()))
    }

    fn disconnect(&self) {
        note(&self.notes, "disconnect");
    }

    #[zbus(property)]
    fn trusted(&self) -> bool {
        false
    }

    #[zbus(property)]
    fn set_trusted(&mut self, is_trusted: bool) {
        note(&self.notes, format!("trusted {is_trusted}"));
    }
}

struct Bus {
    child: Child,
    address: String,
    notes: Notes,
    service: Option<Connection>,
    _folder: tempfile::TempDir,
}

impl Bus {
    fn start(asks: &'static str) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let mut child = Command::new("dbus-daemon")
            .args(["--session", "--nofork", "--print-address"])
            .arg(format!("--address=unix:dir={}", folder.path().display()))
            .stdout(Stdio::piped())
            .spawn()
            .expect("these tests need dbus-daemon");
        let mut address = String::new();
        BufReader::new(child.stdout.take().unwrap()).read_line(&mut address).unwrap();
        let (notes, agent) = (Notes::default(), Arc::<Mutex<String>>::default());
        let device = Device { notes: notes.clone(), agent: agent.clone(), asks };
        let service = Builder::address(address.trim())
            .serve_at("/", Root)
            .serve_at("/org/bluez", Agents(notes.clone(), agent))
            .serve_at("/org/bluez/hci0", Adapter { notes: notes.clone(), is_on: false })
            .serve_at("/org/bluez/hci1", Adapter { notes: notes.clone(), is_on: true })
            .serve_at(PATH, device)
            .name(BLUEZ);
        let service = Some(zbus::block_on(service.build()).unwrap());
        Self { child, address: address.trim().to_owned(), notes, service, _folder: folder }
    }

    fn client(&self) -> Connection {
        zbus::block_on(connect(Builder::address(self.address.as_str()), LIMIT)).unwrap()
    }

    fn notes(&self) -> Vec<String> {
        self.notes.lock().unwrap().clone()
    }
}

impl Drop for Bus {
    fn drop(&mut self) {
        self.service = None;
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

// spec 08 R74, R87
#[test]
fn an_agent_says_yes_and_only_a_paired_device_is_trusted() {
    let bus = Bus::start("RequestConfirmation");
    let paired = zbus::block_on(pair(&bus.client(), &ADDRESS.parse().unwrap()));
    assert_eq!(paired, Ok(false), "paired, and not connected yet");
    let wanted = [
        "agent NoInputNoOutput",
        "default agent",
        "pair: RequestConfirmation yes",
        "trusted true",
        "connect",
    ];
    assert_eq!(bus.notes(), wanted);
}

// spec 08 R74, R87
#[test]
fn a_device_that_wants_a_pin_is_refused_with_the_reason_and_not_trusted() {
    let bus = Bus::start("RequestPinCode");
    let paired = zbus::block_on(pair(&bus.client(), &ADDRESS.parse().unwrap()));
    assert_eq!(paired, Err(PairError::NeedsPin));
    assert_eq!(bus.notes().last().unwrap(), "pair: RequestPinCode no");
}

// spec 08 R75
#[test]
fn one_question_gives_every_device_with_its_state() {
    let bus = Bus::start("RequestConfirmation");
    let mut found = zbus::block_on(scan(&bus.client(), Duration::ZERO)).unwrap();
    found.sort_by(|a, b| a.address.cmp(&b.address));
    let names: Vec<_> = found.iter().map(|device| device.name.as_str()).collect();
    assert_eq!(names, ["A speaker", "02-00-00-00-00-04"]);
    assert_eq!(bus.notes(), ["search", "end of the search"]);
    let known = zbus::block_on(Known::read(&bus.client())).unwrap();
    let pad = known.devices.iter().find(|(_, device)| device.is_paired).unwrap();
    assert!(pad.1.is_connected && pad.1.name == "A pad");
}

// spec 08 R72
#[test]
fn a_device_is_disconnected_then_removed_and_an_unknown_one_is_forgotten_already() {
    let bus = Bus::start("RequestConfirmation");
    let unknown = "02:00:00:00:00:09".parse().unwrap();
    assert_eq!(zbus::block_on(forget(&bus.client(), &unknown)), Ok(()));
    assert!(bus.notes().is_empty());
    assert_eq!(zbus::block_on(forget(&bus.client(), &ADDRESS.parse().unwrap())), Ok(()));
    assert_eq!(bus.notes(), ["disconnect".to_owned(), format!("remove {PATH}")]);
}

#[test]
fn a_refusal_keeps_the_words_of_bluez() {
    let bus = Bus::start("RequestConfirmation");
    let refused = zbus::block_on(trust_and_connect(&bus.client(), PATH));
    assert_eq!(refused, Err(Error::other("br-connection-page-timeout")));
}

#[test]
fn a_pc_without_bluez_says_so() {
    let mut bus = Bus::start("RequestConfirmation");
    drop(bus.service.take());
    // The bus learns by itself that BlueZ left, a moment later.
    let is_gone = Some(Error::other("Bluetooth is not running on this PC."));
    let end = std::time::Instant::now() + LIMIT;
    while zbus::block_on(Known::read(&bus.client())).err() != is_gone {
        assert!(std::time::Instant::now() < end);
    }
    // The page then says that this PC has nothing to search with.
    assert_eq!(zbus::block_on(scan(&bus.client(), Duration::ZERO)), Err(Error::Unavailable));
}

// Found on Manjaro, without an adapter: its bus tries to start BlueZ, which refuses, and answers with another
// name than the bus of these tests.
#[test]
fn a_bluez_that_does_not_start_is_not_running_either() {
    let answer = zbus::fdo::Error::NameHasNoOwner("Could not activate remote peer 'org.bluez'".to_owned());
    assert_eq!(words(answer), not_running());
}

// spec 08 R72
#[test]
fn a_second_adapter_that_is_off_changes_nothing() {
    let bus = Bus::start("RequestConfirmation");
    let client = bus.client();
    // The order of the answer of BlueZ is another one each time.
    for _ in 0..20 {
        assert_eq!(zbus::block_on(forget(&client, &ADDRESS.parse().unwrap())), Ok(()));
        assert_eq!(zbus::block_on(scan(&client, Duration::ZERO)).map(|found| found.len()), Ok(2));
    }
}
