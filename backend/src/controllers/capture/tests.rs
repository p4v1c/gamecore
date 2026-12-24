use serde_json::json;

use super::*;
use crate::server::testing::TestServer;

/// A PC with one pad, which nothing knows.
pub fn with_one_pad(system: Os) -> TestServer {
    let server = TestServer::on(system);
    let pad = json!({"name": "Invented USB Pad", "vendor": "f00d", "product": "0001", "bus": 3, "mac": "",
        "guide": false, "battery": null, "charging": false});
    server.pc().happen("pads-connected", &json!({"pads": [pad]})).unwrap();
    server
}

fn presses(rest: &[i16]) -> Presses {
    let pad = with_one_pad(Os::Windows).app.machine.pad_reader.pads().remove(0);
    Presses::new(&PadInfo { rest: rest.to_vec(), ..pad })
}

fn told(presses: &mut Presses, input: &RawInput) -> Vec<(String, String, bool)> {
    presses.hear(input).into_iter().map(|press| (press.binding, press.signed, press.pressed)).collect()
}

fn edge(binding: &str, signed: &str, is_down: bool) -> (String, String, bool) {
    (binding.to_owned(), signed.to_owned(), is_down)
}

// spec 06 R47
#[test]
fn a_press_and_its_release_are_both_told() {
    let mut presses = presses(&[]);
    let button = |is_down| RawInput::Button { index: 3, is_down };
    assert_eq!(told(&mut presses, &button(false)), [], "never pressed");
    assert_eq!(told(&mut presses, &button(true)), [edge("b3", "b3", true)]);
    assert_eq!(told(&mut presses, &button(false)), [edge("b3", "b3", false)]);
    let hat = |value| RawInput::Hat { index: 0, value };
    assert_eq!(told(&mut presses, &hat(1)), [edge("h0.1", "h0.1", true)]);
    assert_eq!(told(&mut presses, &hat(3)), [], "two directions");
    assert_eq!(told(&mut presses, &hat(2)), [edge("h0.1", "h0.1", false), edge("h0.2", "h0.2", true)]);
    assert_eq!(told(&mut presses, &hat(0)), [edge("h0.2", "h0.2", false)]);
}

// spec 06 R43
#[test]
fn an_axis_counts_from_where_it_rests() {
    let mut presses = presses(&[0, i16::MIN, i16::MAX, 0]);
    let axis = |index, value| RawInput::Axis { index, value };
    assert_eq!(told(&mut presses, &axis(0, 900)), [], "a stick at rest");
    assert_eq!(told(&mut presses, &axis(1, i16::MIN)), [], "a trigger at rest");
    assert_eq!(told(&mut presses, &axis(0, 25_000)), [edge("a0", "+a0", true)]);
    assert_eq!(told(&mut presses, &axis(0, 15_000)), [], "between the two limits");
    assert_eq!(told(&mut presses, &axis(0, 5000)), [edge("a0", "+a0", false)]);
    assert_eq!(told(&mut presses, &axis(9, 30_000)), [], "an axis the pad does not declare");

    // The whole travel of a trigger with an axis of its own; halves only when two share one.
    assert_eq!(told(&mut presses, &axis(1, 20_000)), [edge("a1", "a1", true)]);
    assert_eq!(told(&mut presses, &axis(2, -20_000)), [edge("a2", "a2~", true)]);
    assert_eq!(told(&mut presses, &axis(3, -30_000)), [edge("a3", "-a3", true)]);
}

// spec 06 R45
#[test]
fn the_wizard_wants_one_pad_it_can_name() {
    let server = TestServer::start();
    let start = || start(&server.app).map(|session| session.name);
    assert_eq!(start().unwrap_err(), "2 controllers are connected. Leave only the one you want to map.");
    server.pc().happen("pads-connected", &json!({"pads": []})).unwrap();
    assert_eq!(start().unwrap_err(), "Connect the controller you want to map.");

    let server = with_one_pad(Os::Linux);
    server.pc().happen("sdl-answers", &json!({"version": "sdl2", "pads": []})).unwrap();
    let refusal = super::start(&server.app).unwrap_err();
    assert_eq!(refusal, "GameCore cannot identify this controller, so it cannot be mapped.");
    assert!(server.app.controllers.capture.present().is_none());
}

fn bindings(given: &[(&str, &str)]) -> BTreeMap<String, String> {
    given.iter().map(|(field, token)| ((*field).to_owned(), (*token).to_owned())).collect()
}

// spec 06 R48
#[test]
fn a_mapping_is_one_line_in_the_order_of_the_steps() {
    for (system, name) in [(Os::Linux, "Linux"), (Os::Windows, "Windows")] {
        let server = with_one_pad(system);
        let app = &server.app;
        let given = bindings(&[("leftx", "a0"), ("b", "b1"), ("a", "b0"), ("nonsense", "b9"), ("x", "")]);
        assert_eq!(commit(app, &given, "").unwrap(), Err(ENDED.to_owned()));
        start(app).unwrap();
        assert_eq!(commit(app, &bindings(&[]), "Pad").unwrap(), Err("No button was captured.".to_owned()));
        let saved = commit(app, &given, "My Pad, blue").unwrap().unwrap();
        let line =
            format!("030000000df000000100000000000000,My Pad  blue,a:b0,b:b1,leftx:a0,platform:{name},");
        assert_eq!((saved.lines, saved.served, saved.bindings), (vec![line], 1, 3));
        let missing = "back dpdown dpleft dpright dpup leftshoulder lefty rightshoulder start x y";
        assert_eq!(saved.missing.join(" "), missing);
        assert!(app.controllers.capture.present().is_none(), "the session is over");
    }
}

#[test]
fn nothing_but_tokens_reaches_the_file() {
    let server = with_one_pad(Os::Linux);
    start(&server.app).unwrap();
    let given =
        bindings(&[("a", "b0"), ("b", "b1\n050000004c050000cc09000000810000,Evil"), ("y", "b2,x:b3")]);
    let saved = commit(&server.app, &given, "Two\nlines").unwrap().unwrap();
    assert_eq!(saved.lines, ["030000000df000000100000000000000,Two lines,a:b0,platform:Linux,"]);
    assert_eq!(server.app.controllers.mappings.captures().unwrap().len(), 1);
}

/// A line without a name is no line: the mapping was said to be saved, and was lost.
#[test]
fn a_name_with_nothing_in_it_is_the_one_of_the_pad() {
    let server = with_one_pad(Os::Linux);
    for name in ["", " , ", "\u{1},"] {
        start(&server.app).unwrap();
        let saved = commit(&server.app, &bindings(&[("a", "b0")]), name).unwrap().unwrap();
        assert_eq!(saved.controller, "Invented USB Pad");
        assert_eq!(server.app.controllers.mappings.captures().unwrap().len(), 1, "{name:?}");
    }
}

// spec 06 R46
#[test]
fn a_session_that_is_replaced_cancelled_or_too_old_is_over() {
    let server = with_one_pad(Os::Linux);
    let capture = &server.app.controllers.capture;
    let first = start(&server.app).unwrap();
    let second = start(&server.app).unwrap();
    assert!(first.is_over.is_cancelled() && !second.is_over.is_cancelled());
    assert!(capture.cancel() && !capture.cancel());
    assert!(second.is_over.is_cancelled());

    let third = start(&server.app).unwrap();
    capture.lock().as_mut().unwrap().end = Instant::now();
    assert!(capture.present().is_none() && third.is_over.is_cancelled());
}
