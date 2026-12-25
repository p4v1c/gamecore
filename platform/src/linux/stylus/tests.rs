use std::fs;

use super::*;

#[test]
fn a_keyboard_with_a_pointer_is_no_mouse() {
    let folder = tempfile::tempdir().unwrap();
    let device = |name: &str, called: &str, rel: &str, key: &str| {
        let device = folder.path().join(name).join("device");
        fs::create_dir_all(device.join("capabilities")).unwrap();
        fs::write(device.join("name"), called).unwrap();
        fs::write(device.join("capabilities/rel"), rel).unwrap();
        fs::write(device.join("capabilities/key"), key).unwrap();
    };
    // As the kernel lists a real mouse.
    device("event3", "USB Mouse\n", "943\n", "1f0000 0 0 0 0\n");
    device("event4", "Keyboard\n", "943\n", "1f0000 0 0 0 40000000\n");
    device("event5", "gc-touch-p1\n", "943\n", "1f0000 0 0 0 0\n");
    device("event6", "A pad\n", "0\n", "7cdb000000000000 0 0 0 0\n");
    assert_eq!(mice_in(folder.path()), [(3, PathBuf::from("/dev/input/event3"))]);
}

#[test]
fn moves_and_clicks_are_read() {
    let event = |kind: u16, code: u16, value: i32| {
        [vec![0; 16], kind.to_ne_bytes().into(), code.to_ne_bytes().into(), value.to_ne_bytes().into()]
            .concat()
    };
    let bytes = [event(EV_REL, REL_X, -3), event(EV_KEY, BTN_LEFT, 1), event(EV_SYN, 0, 0)].concat();
    let none = MouseEvent { mouse: 7, ..MouseEvent::default() };
    assert_eq!(
        events_of(7, &bytes),
        [MouseEvent { dx: -3, ..none }, MouseEvent { left: Some(true), ..none }]
    );
}

#[test]
fn a_touch_screen_is_described_as_the_kernel_reads_it() {
    let bytes = description(2, Place { left: 0, top: 0, right: 1920, bottom: 1080 });
    // name, id, ff_effects_max, absmax, absmin, absfuzz, absflat
    assert_eq!(bytes.len(), 80 + 8 + 4 + 4 * 64 * 4);
    assert!(bytes.starts_with(b"gc-touch-p2\0"));
    let of_axis = |axis: u16| {
        let at = 92 + usize::from(axis) * 4;
        i32::from_ne_bytes(bytes[at..at + 4].try_into().unwrap())
    };
    assert_eq!((of_axis(ABS_X), of_axis(ABS_MT_POSITION_Y), of_axis(3)), (1919, 1079, 0));
}
