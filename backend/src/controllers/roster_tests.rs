use super::*;
use crate::server::testing::TestServer;

/// A pad with an address of its own.
fn pad(number: u8) -> PadInfo {
    let model = TestServer::start().app.machine.pad_reader.pads().remove(0);
    PadInfo {
        device: platform::DeviceId(format!("/dev/input/event{number}")),
        address: Some(format!("02:00:00:00:00:{number:02x}")),
        ..model
    }
}

/// One whole pass, as `reconcile.rs` makes it. Gives who was set up: `player:twin`.
fn pass(roster: &mut Roster, present: &[PadInfo], may_move: bool, is_complete: bool) -> Vec<String> {
    roster.watch = Watch::On;
    if roster.look(present.to_vec()).is_none() {
        return Vec::new();
    }
    roster.seat(may_move);
    let name = |pad: &PadInfo| {
        let text = if pad.vendor == 0x054c { "PS4 Controller" } else { &pad.name };
        PadName { text: text.to_owned(), source: NameSource::Table }
    };
    let names: Vec<_> = present.iter().map(|pad| (pad.clone(), name(pad))).collect();
    roster.name(&names);
    let due = roster.due();
    if is_complete {
        due.iter().for_each(|due| roster.settle(due));
    }
    due.iter().map(|due| format!("{}:{}", due.pad.player.unwrap(), due.pad.twin)).collect()
}

fn players(roster: &Roster) -> Vec<(u8, &str)> {
    let number = |pad: &ConnectedPad| pad.device.device.0.clone();
    roster.pads().iter().map(|pad| (pad.player.unwrap(), number(pad).leak() as &str)).collect()
}

// spec 06 R1
#[test]
fn a_pad_without_a_guide_button_takes_a_place() {
    let mut roster = Roster::default();
    assert_eq!(pass(&mut roster, &[PadInfo { has_guide: false, ..pad(1) }], true, true), ["1:0"]);
}

// spec 06 R5, R8
#[test]
fn a_wheel_and_a_pad_without_ids_take_none() {
    let mut roster = Roster::default();
    let wheel = PadInfo { is_pad: false, ..pad(1) };
    let unfilled = PadInfo { vendor: 0, product: 0, ..pad(2) };
    assert_eq!(pass(&mut roster, &[wheel, unfilled.clone()], true, true), [""; 0]);
    let filled = PadInfo { vendor: 0x054c, product: 0x09cc, ..unfilled };
    assert_eq!(pass(&mut roster, &[filled], true, true), ["1:0"]);
}

// spec 06 R6, R9
#[test]
fn an_address_is_one_pad_and_keeps_its_place() {
    let mut roster = Roster::default();
    let second_node = PadInfo { device: platform::DeviceId("/dev/input/event9".into()), ..pad(1) };
    pass(&mut roster, &[pad(1), second_node.clone(), pad(2)], true, true);
    assert_eq!(players(&roster), [(1, "/dev/input/event1"), (2, "/dev/input/event2")]);
    assert_eq!(roster.look(vec![second_node, pad(2)]), None, "the other node is still there");
    // Gone and back under another number, while a game runs.
    pass(&mut roster, &[pad(2)], false, true);
    let back = PadInfo { device: platform::DeviceId("/dev/input/event7".into()), ..pad(1) };
    pass(&mut roster, &[pad(2), back], false, true);
    assert_eq!(players(&roster), [(1, "/dev/input/event7"), (2, "/dev/input/event2")]);
}

// spec 06 R11, R12, R13, R61
#[test]
fn places_are_closed_up_only_between_games_and_the_survivor_is_set_up_again() {
    let mut roster = Roster::default();
    assert_eq!(pass(&mut roster, &[pad(1), pad(2)], true, true), ["1:0", "2:1"]);
    // Equal pads are numbered by name: without the first, the second is the only one of its name.
    assert_eq!(pass(&mut roster, &[pad(2)], false, true), ["2:0"], "in a game it keeps its place");
    roster.redo();
    assert_eq!(pass(&mut roster, &[pad(2)], true, true), ["1:0"]);
}

// spec 06 R14, R61
#[test]
fn twins_are_counted_by_name_not_by_model() {
    let mut roster = Roster::default();
    let other_model = PadInfo { product: 0x09cc, ..pad(2) };
    let stranger = PadInfo { vendor: 0x045e, name: "Xbox".into(), ..pad(3) };
    assert_eq!(pass(&mut roster, &[pad(1), other_model, stranger], true, true), ["1:0", "2:1", "3:0"]);
}

// spec 06 R15
#[test]
fn another_bus_is_another_setup() {
    let mut roster = Roster::default();
    pass(&mut roster, &[pad(1)], true, true);
    assert_eq!(pass(&mut roster, &[PadInfo { bus: Bus::Usb, ..pad(1) }], true, true), ["1:0"]);
}

// spec 06 R16
#[test]
fn an_unchanged_roster_does_nothing() {
    let mut roster = Roster::default();
    assert_eq!(pass(&mut roster, &[pad(1)], true, true), ["1:0"]);
    let charged = PadInfo { battery: None, ..pad(1) };
    assert_eq!(roster.look(vec![charged]), None, "a battery is no change");
    pass(&mut roster, &[pad(1), pad(2)], true, true);
    assert_eq!(
        pass(&mut roster, &[pad(1), pad(2), PadInfo { is_pad: false, ..pad(3) }], true, true),
        [""; 0]
    );
}

// spec 06 R17
#[test]
fn a_failed_setup_is_tried_five_times_and_again_after_a_reconnection() {
    let mut roster = Roster::default();
    let count =
        |roster: &mut Roster| (0..9).map(|_| pass(roster, &[pad(1)], true, false).len()).sum::<usize>();
    assert_eq!(count(&mut roster), 5);
    assert_eq!(roster.unsettled(), [""; 0], "given up: nobody waits for it");
    pass(&mut roster, &[], true, true);
    assert_eq!(count(&mut roster), 5);
}

// spec 06 R20
#[test]
fn a_setup_asked_for_is_done_once_also_beside_another_change() {
    let mut roster = Roster::default();
    pass(&mut roster, &[pad(1)], true, true);
    roster.redo();
    assert_eq!(pass(&mut roster, &[pad(1), pad(2)], true, true).len(), 2);
    assert_eq!(roster.look(vec![pad(1), pad(2)]), None);
    // Asked for while a pass was writing: that pass does not settle it.
    let mut other = Roster { watch: Watch::On, ..Roster::default() };
    other.look(vec![pad(1)]);
    other.seat(true);
    let due = other.due();
    other.redo();
    due.iter().for_each(|due| other.settle(due));
    assert_eq!(other.unsettled().len(), 1);
}

// spec 06 R22, R24
#[test]
fn a_launch_waits_for_a_pad_that_is_not_ready_and_for_nothing_else() {
    let mut roster = Roster::default();
    assert_eq!(roster.unsettled(), [""; 0], "nobody looks: nothing will come");
    roster.watch = Watch::Starting;
    assert_eq!(roster.unsettled(), ["the first controller scan"]);
    roster.watch = Watch::On;
    roster.look(vec![pad(1)]);
    assert_eq!(roster.unsettled(), ["DualSense Wireless Controller"]);
    roster.redo();
    pass(&mut roster, &[pad(1)], true, true);
    assert_eq!(roster.unsettled(), [""; 0]);
}
