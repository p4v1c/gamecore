//! The accessory a console needs, such as the adapter of its pads. Spec 08 §1.13.

use std::collections::HashMap;

use crate::{App, foundation::paths::Paths, packs::Pack, server::Task};

#[derive(Default)]
pub struct State {}

impl State {
    pub fn new(_paths: &Paths) -> Self {
        Self::default()
    }
}

pub fn background() -> Vec<Task> {
    Vec::new()
}

/// The remark of a launch: what this pack asks for and is not plugged in. Never a refusal, also when the list
/// cannot be read. Blocks.
pub fn notice(app: &App, pack: &Pack) -> Option<String> {
    if pack.usb.is_empty() {
        return None;
    }
    match app.machine.usb.inventory() {
        Ok(present) => missing(pack, &present),
        Err(error) => {
            log::warn!("the USB devices cannot be read: {error}");
            None
        }
    }
}

/// `present`: by `vvvv:pppp`, in lower case.
fn missing(pack: &Pack, present: &HashMap<String, String>) -> Option<String> {
    let sentences: Vec<_> = pack
        .usb
        .iter()
        .map(|device| (device, device.vid_pid.to_lowercase()))
        .filter(|(_, id)| !present.contains_key(id))
        .map(|(device, id)| {
            let label = device.label.as_ref().filter(|label| !label.is_empty()).unwrap_or(&device.vid_pid);
            format!("{label} ({id}) is not plugged in. {}", device.note)
        })
        .collect();
    (!sentences.is_empty()).then(|| format!("{}: {}", pack.label, sentences.join(" ")))
}

#[cfg(test)]
mod tests {
    use platform::Os;
    use serde_json::json;

    use super::*;
    use crate::server::testing::TestServer;

    fn pack(usb: serde_json::Value) -> Pack {
        let json = json!({"id": "cube", "kind": "emulator", "label": "Cube", "platform": "Cube", "color": "#000000", "usb": usb});
        Pack::read(json, Os::Linux).unwrap().unwrap()
    }

    // spec 08 R84
    #[test]
    fn a_missing_accessory_is_a_remark_and_case_does_not_matter() {
        let server = TestServer::start();
        let adapter = json!({"vidPid": "057E:0337", "class": "adapter", "label": "Adapter", "note": "Switch it to PC."});
        let wheel = json!({"vidPid": "F00D:0009", "class": "wheel", "note": "Hold its button."});
        assert_eq!(notice(&server.app, &pack(json!([adapter]))), None);
        let remark = "Cube: F00D:0009 (f00d:0009) is not plugged in. Hold its button.";
        assert_eq!(notice(&server.app, &pack(json!([adapter, wheel]))).unwrap(), remark);
        server.pc().refuse("usb", true);
        assert_eq!(
            notice(&server.app, &pack(json!([wheel]))),
            None,
            "a list that cannot be read costs the remark"
        );
    }
}
