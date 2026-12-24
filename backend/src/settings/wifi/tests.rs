use std::{sync::Arc, time::Instant};

use axum::http::Method;
use platform::{Os, Wifi};
use serde_json::{Value, json};

use super::*;
use crate::{foundation::config::Config, server::testing::TestServer};

async fn connect(server: &TestServer, body: Value) -> Value {
    server.post("/api/settings/wifi/connect", body).await.json()
}

// spec 08 R77
#[tokio::test]
async fn a_typed_password_replaces_the_saved_one_and_a_refused_one_is_not_kept() {
    for system in [Os::Linux, Os::Windows] {
        let server = TestServer::on(system);
        let good = connect(&server, json!({"ssid": "Neighbour", "password": "right-password"})).await;
        assert_eq!(good, json!({"ok": true, "wrong_password": false}));
        let (forget, join) = ("wifi: forget Neighbour", "wifi: join Neighbour");
        assert_eq!(server.pc().calls(), [forget, join]);

        let bad = connect(&server, json!({"ssid": "Neighbour", "password": "wrong"})).await;
        assert_eq!(bad, json!({"ok": false, "wrong_password": true, "error": "Wrong password"}));
        assert_eq!(server.pc().calls()[2..], [forget, join, forget]);

        for body in [json!({"ssid": "Neighbour"}), json!({"ssid": "Neighbour", "password": ""})] {
            assert_eq!(connect(&server, body).await["ok"], true);
        }
        assert_eq!(server.pc().calls()[5..], [join, join], "what is saved stays");
    }
}

// spec 08 R79
#[tokio::test]
async fn an_ssid_travels_word_for_word() {
    let server = TestServer::start();
    let hostile = "Home: \\ \"$(id)\"; --ask \u{1F3E0}";
    let answer = connect(&server, json!({"ssid": hostile})).await;
    assert_eq!(answer["ok"], false);
    assert_eq!(server.pc().calls(), [format!("wifi: join {hostile}")]);
    let networks = server.get("/api/settings/wifi/networks").await.json();
    assert_eq!(networks[1]["ssid"], "Cafe: Free");
}

fn point(ssid: &str, signal: u8, is_connected: bool) -> AccessPoint {
    AccessPoint {
        ssid: ssid.to_owned(),
        signal,
        security: String::new(),
        channel: u32::from(signal),
        frequency_mhz: 2412,
        rate: String::new(),
        is_connected,
    }
}

#[test]
fn a_network_is_listed_once_with_the_access_point_that_counts() {
    let heard = vec![
        point("Far", 20, false),
        point("Home", 90, false),
        point("Home", 40, true),
        point("Near", 70, false),
        point("Near", 80, false),
    ];
    let listed: Vec<_> = one_per_ssid(heard).into_iter().map(|it| (it.ssid, it.signal)).collect();
    assert_eq!(listed, [("Home".to_owned(), 40), ("Near".to_owned(), 80), ("Far".to_owned(), 20)]);
    assert_eq!([2437, 5180, 5955, 900].map(band_of), ["2.4 GHz", "5 GHz", "6 GHz", ""]);
}

fn adapter(name: &str, kind: AdapterKind, last: u8) -> Adapter {
    Adapter {
        name: name.to_owned(),
        kind,
        is_connected: true,
        addresses: vec!["fe80::1".parse().unwrap(), IpAddr::from([192, 0, 2, last])],
        gateway: None,
        dns: Vec::new(),
        mac: String::new(),
        ssid: None,
    }
}

// spec 08 R80
#[test]
fn a_virtual_adapter_is_not_the_cable() {
    let status = status_of(&[
        adapter("vEthernet", AdapterKind::Virtual, 5),
        adapter("Ethernet", AdapterKind::Wired, 6),
    ]);
    let cable = Cable { connected: true, iface: "Ethernet".to_owned(), ip: "192.0.2.6".to_owned() };
    assert_eq!(status, Status { ethernet: cable, ..Status::default() });
}

// spec 08 R80
#[tokio::test]
async fn the_status_has_every_key_when_nothing_is_connected() {
    let server = TestServer::start();
    server.ask(Method::DELETE, "/api/settings/wifi/connect", &[], Vec::new()).await;
    let cable = json!({"connected": false, "iface": "", "ip": ""});
    let status = json!({"connected": false, "ssid": "", "ip": "", "iface": "", "ethernet": cable, "radio": true,
        "scan": true, "gateway": "", "dns": [], "mac": "02:00:00:00:00:10"});
    assert_eq!(server.get("/api/settings/wifi/status").await.json(), status);
    server.pc().refuse("wifi", true);
    let blind = server.get("/api/settings/wifi/status").await.json();
    assert_eq!(blind.as_object().unwrap().len(), status.as_object().unwrap().len());
    assert_eq!((&blind["radio"], &blind["mac"]), (&Value::Null, &json!("")));
}

/// A radio under a switch that is off: every order is taken and changes nothing.
struct Switched;

/// Joins after a moment.
struct Slow;

impl Wifi for Switched {
    fn access_points(&self, _rescan: bool) -> platform::Result<Vec<AccessPoint>> {
        Ok(Vec::new())
    }
    fn join(&self, _ssid: &str, _password: Option<&str>) -> std::result::Result<(), JoinError> {
        Err(JoinError::TimedOut)
    }
    fn forget(&self, _ssid: &str) -> platform::Result<()> {
        Ok(())
    }
    fn leave(&self) -> platform::Result<()> {
        Err(platform::Error::Unavailable)
    }
    fn radio(&self) -> platform::Result<Option<bool>> {
        Ok(None)
    }
    fn set_radio(&self, _on: bool) -> std::result::Result<Option<bool>, RadioError> {
        Ok(Some(false))
    }
    fn adapters(&self) -> platform::Result<Vec<Adapter>> {
        Ok(Vec::new())
    }
    fn trust_network(&self, _ssid: &str) -> platform::Result<Option<String>> {
        Ok(None)
    }
}

impl Wifi for Slow {
    fn join(&self, _ssid: &str, _password: Option<&str>) -> std::result::Result<(), JoinError> {
        std::thread::sleep(Duration::from_millis(200));
        Ok(())
    }
    fn access_points(&self, _rescan: bool) -> platform::Result<Vec<AccessPoint>> {
        Ok(Vec::new())
    }
    fn forget(&self, _ssid: &str) -> platform::Result<()> {
        Ok(())
    }
    fn leave(&self) -> platform::Result<()> {
        Ok(())
    }
    fn radio(&self) -> platform::Result<Option<bool>> {
        Ok(None)
    }
    fn set_radio(&self, _on: bool) -> std::result::Result<Option<bool>, RadioError> {
        Ok(None)
    }
    fn adapters(&self) -> platform::Result<Vec<Adapter>> {
        Ok(Vec::new())
    }
    fn probe_internet(&self) -> platform::Result<platform::ProbeAnswer> {
        Ok(platform::ProbeAnswer { status: 302, location: None })
    }
    fn trust_network(&self, _ssid: &str) -> platform::Result<Option<String>> {
        Ok(None)
    }
}

// spec 08 R82
#[tokio::test]
async fn a_page_that_leaves_during_a_join_does_not_lose_the_sign_in_page() {
    let server = TestServer::start();
    let app = app_with(&server, Slow);
    let mut events = app.events.subscribe();
    let join = join(&app, "Hotel".to_owned(), String::new());
    assert!(tokio::time::timeout(Duration::from_millis(50), join).await.is_err(), "dropped too late");
    let event = tokio::time::timeout(SETTLE * 3, events.recv()).await.expect("no event").unwrap();
    assert!(event.contains("wifi:portal"), "{event}");
}

// spec 08 R79
#[tokio::test]
async fn an_ssid_that_cannot_be_joined_keeps_what_is_saved() {
    let server = TestServer::start();
    let answer = connect(&server, json!({"ssid": "-x", "password": "p"})).await;
    assert_eq!(answer["error"], "SSIDs starting with '-' are not supported");
    assert!(server.pc().calls().is_empty());
}

fn app_with(server: &TestServer, wifi: impl Wifi + 'static) -> App {
    let roots = server.app.paths.roots().clone();
    let mut machine = platform::fake(&roots.data, Os::Linux);
    machine.wifi = Arc::new(wifi);
    App::new(roots, Config::from(|_| None, "v1.2.3"), machine)
}

// spec 08 R81
#[tokio::test]
async fn a_radio_that_stays_off_is_an_error_and_no_radio_is_null() {
    let server = TestServer::start();
    let app = app_with(&server, Switched);
    let refused = set_radio(&app, true).await;
    assert!(matches!(refused, Err(Error::Refused { status: StatusCode::CONFLICT, .. })));
    assert_eq!(set_radio(&app, false).await.unwrap(), Some(false));
    assert_eq!(status(&app).await.radio, None);
    assert_eq!(leave(&app).await.unwrap_err().words(), "No Wi-Fi adapter");
    assert_eq!(join(&app, "Home".to_owned(), String::new()).await, Err(JoinError::TimedOut));
}

// spec 08 R81
#[tokio::test]
async fn the_radio_is_read_back() {
    let server = TestServer::start();
    let set = |on: bool| server.post("/api/settings/wifi/radio", json!({"enabled": on}));
    assert_eq!(set(false).await.json(), json!({"enabled": false}));
    assert_eq!(server.get("/api/settings/wifi/status").await.json()["radio"], false);
    let codes = [RadioError::Blocked, RadioError::TimedOut, RadioError::Refused("no".to_owned())];
    let codes = codes.map(|error| match why_not_switched(error) {
        Error::Refused { status, detail } => (status.as_u16(), detail.is_empty()),
        Error::Failed(_) => (0, true),
    });
    assert_eq!(codes, [(409, false), (504, false), (502, false)]);
}

// spec 08 R83
#[tokio::test]
async fn only_a_network_with_internet_becomes_private() {
    let yes = |name: &str| (name == "GAMECORE_TRUST_NETWORK").then(|| "1".to_owned());
    for (body, is_trusted) in [
        (json!({"status": 204}), true),
        (json!({"status": 302, "location": "http://192.0.2.1/login"}), false),
        (Value::Null, false),
    ] {
        let server = TestServer::on(Os::Windows);
        let roots = server.app.paths.roots().clone();
        let machine = platform::fake(&roots.data, Os::Windows);
        let app = App::new(roots, Config::from(yes, "v1.2.3"), machine);
        let pc = app.machine.fake.clone().unwrap();
        pc.happen("internet", &body).unwrap();
        after_join(app, "Invented Home".to_owned(), Duration::ZERO).await;
        assert_eq!(pc.calls().contains(&"wifi: trust Invented Home".to_owned()), is_trusted, "{body}");
    }
}

#[tokio::test]
async fn the_answer_to_a_join_does_not_wait_for_the_sign_in_page() {
    let server = TestServer::start();
    let start = Instant::now();
    connect(&server, json!({"ssid": "Cafe: Free"})).await;
    assert!(start.elapsed() < SETTLE);
}

#[tokio::test]
async fn an_application_leaves_the_networks_to_windows() {
    let server = TestServer::on(Os::Windows);
    let is_console = server.app.config.is_console;
    assert_eq!(server.get("/api/settings/wifi/status").await.json()["scan"], is_console);
    let networks = server.get("/api/settings/wifi/networks").await.json();
    assert_eq!(networks.as_array().unwrap().is_empty(), !is_console);
}
