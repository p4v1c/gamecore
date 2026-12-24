use std::sync::Arc;

use axum::http::{Method, StatusCode};
use platform::Os;
use serde_json::json;

use super::*;
use crate::{
    foundation::config::Config,
    server::testing::{TestAnswer, TestServer},
};

const PAD: &str = "02:00:00:00:00:01";
const HEADSET: &str = "02:00:00:00:00:02";
const SPEAKER: &str = "02:00:00:00:00:03";

async fn ask_about(server: &TestServer, what: &str, mac: &str) -> TestAnswer {
    server.post(&format!("/api/settings/bluetooth/{what}"), json!({"mac": mac})).await
}

async fn remove(server: &TestServer, mac: &str) -> TestAnswer {
    let path = format!("/api/settings/bluetooth/devices/{mac}");
    server.ask(Method::DELETE, &path, &[], Vec::new()).await
}

// spec 08 R73
#[tokio::test]
async fn nothing_but_an_address_reaches_the_system() {
    for system in [Os::Linux, Os::Windows] {
        let server = TestServer::on(system);
        for word in ["--help", "02:00:00:00:00:01\nremove", ""] {
            for what in ["pair", "connect", "disconnect"] {
                let refused = ask_about(&server, what, word).await;
                assert_eq!(refused.status, StatusCode::BAD_REQUEST, "{what} {word:?}");
                assert_eq!(refused.json()["detail"], "Not a Bluetooth address");
            }
        }
        assert_eq!(remove(&server, "--help").await.status, StatusCode::BAD_REQUEST);
        assert!(server.pc().calls().is_empty());
    }
}

// spec 08 R72
#[tokio::test]
async fn a_device_is_forgotten_when_the_list_says_so() {
    let server = TestServer::start();
    let gone = json!({"ok": true, "message": "Forgotten. Pair it again to reconnect"});
    assert_eq!(remove(&server, "02:00:00:00:00:09").await.json(), gone, "unknown");
    assert_eq!(remove(&server, HEADSET).await.json(), gone);
    assert_eq!(paired(&server.app).await.len(), 1);
    server.pc().refuse("bluetooth", true);
    assert_eq!(remove(&server, PAD).await.json()["ok"], false);
}

/// Says that it removed the device, and keeps it. It has no adapter to search with.
struct Stubborn;

impl Bluetooth for Stubborn {
    fn paired(&self) -> platform::Result<Vec<BluetoothDevice>> {
        let (address, name) = (PAD.parse()?, "A pad".to_owned());
        Ok(vec![BluetoothDevice { address, name, is_connected: true, is_paired: true }])
    }
    fn scan(&self, _time: Duration) -> platform::Result<Vec<BluetoothDevice>> {
        Err(platform::Error::Unavailable)
    }
    fn pair(&self, _address: &Mac) -> std::result::Result<bool, PairError> {
        Err(PairError::TimedOut)
    }
    fn connect(&self, _address: &Mac) -> platform::Result<()> {
        Err(platform::Error::TimedOut)
    }
    fn disconnect(&self, _address: &Mac) -> platform::Result<bool> {
        Ok(false)
    }
    fn forget(&self, _address: &Mac) -> platform::Result<()> {
        Ok(())
    }
}

// spec 08 R72, R74
#[tokio::test]
async fn a_system_that_does_not_do_it_is_told_to_the_player() {
    let server = TestServer::start();
    let app = app_with(&server, Stubborn);
    let pad = || PAD.parse::<Mac>().unwrap();
    assert_eq!(forget(&app, pad()).await, Err("The device is still paired".to_owned()));
    assert_eq!(pair(&app, pad()).await, Err(NO_ANSWER.to_owned()));
    assert_eq!(connect(&app, pad()).await, Err(NO_ANSWER.to_owned()));
    let kept = "Windows keeps it connected: switch the device off.";
    assert_eq!(disconnect(&app, pad()).await, Err(kept.to_owned()));
    assert_eq!(scan(&app).await, None);
}

fn app_with(server: &TestServer, bluetooth: impl Bluetooth + 'static) -> App {
    let roots = server.app.paths.roots().clone();
    let mut machine = platform::fake(&roots.data, Os::Linux);
    machine.bluetooth = Arc::new(bluetooth);
    App::new(roots, Config::from(|_| None, "v1.2.3"), machine)
}

// spec 08 R72
#[tokio::test]
async fn a_lower_case_address_is_the_same_device() {
    let server = TestServer::start();
    ask_about(&server, "pair", "02:00:00:00:00:0a").await;
    assert_eq!(server.pc().calls(), ["bluetooth: pair 02:00:00:00:00:0A"]);
}

// spec 08 R74
#[tokio::test]
async fn a_pairing_says_what_to_do_next() {
    let server = TestServer::start();
    let asleep = ask_about(&server, "pair", SPEAKER).await.json();
    assert_eq!(asleep, json!({"ok": true, "message": "Paired. Switch the device on to connect it"}));
    server.pc().happen("bluetooth-awake", &json!({"awake": true})).unwrap();
    let awake = ask_about(&server, "pair", "02:00:00:00:00:04").await.json();
    assert_eq!(awake, json!({"ok": true, "message": "Paired and connected"}));
    server.pc().happen("bluetooth-pin", &json!(null)).unwrap();
    let pin = ask_about(&server, "pair", SPEAKER).await.json();
    let why = "This device asks for a PIN, which the box cannot type";
    assert_eq!(pin, json!({"ok": false, "message": why}));
}

// spec 08 R75
#[test]
fn a_name_comes_before_a_bare_address() {
    let device = |last: u8, name: &str| BluetoothDevice {
        address: format!("02:00:00:00:00:{last:02X}").parse().unwrap(),
        name: name.to_owned(),
        is_connected: false,
        is_paired: true,
    };
    let devices =
        vec![device(9, ""), device(4, "02-00-00-00-00-04"), device(3, "speaker"), device(2, "Headset")];
    let names: Vec<_> = listed(Ok(devices)).into_iter().map(|device| device.name).collect();
    assert_eq!(names, ["Headset", "speaker", "02-00-00-00-00-04", "02:00:00:00:00:09"]);
    assert!(listed(Err(Error::unavailable("no Bluetooth"))).is_empty());
}

#[tokio::test]
async fn windows_connects_by_itself() {
    let server = TestServer::on(Os::Windows);
    let connected = json!({"ok": true, "message": "Connected"});
    assert_eq!(ask_about(&server, "connect", PAD).await.json(), connected);
    let asleep = ask_about(&server, "connect", HEADSET).await.json();
    assert_eq!(asleep["ok"], false);
    assert!(asleep["message"].as_str().unwrap().starts_with("Windows connects it by itself"));
}
