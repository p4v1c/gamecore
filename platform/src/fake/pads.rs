//! One pad is connected. `/api/dev/pad-plugged` and `/api/dev/pad-gone` take `{"pad": n}`, and
//! `/api/dev/pad-button` takes `{"pad": n, "button": "south", "down": true}`.

use std::{
    path::Path,
    sync::{
        Arc, Mutex,
        mpsc::{Receiver, SyncSender, sync_channel},
    },
};

use serde_json::Value;

use super::controls::{Controls, lock};
use crate::{
    Battery, Bus, Counts, DeviceId, Error, Os, PadButton, PadEvent, PadFacts, PadInfo, PadReader, Result,
};

/// More events than a test sends without reading.
const QUEUE: usize = 256;

#[derive(Default)]
struct State {
    pads: Vec<PadInfo>,
    sender: Option<SyncSender<(DeviceId, PadEvent)>>,
}

impl State {
    fn send(&self, device: DeviceId, event: PadEvent) -> Result<()> {
        match &self.sender {
            Some(sender) => sender.try_send((device, event)).map_err(Error::other),
            None => Ok(()),
        }
    }
}

pub struct FakePads {
    controls: Arc<Controls>,
    state: Arc<Mutex<State>>,
}

fn device_of(body: &Value) -> DeviceId {
    DeviceId(format!("pad{}", body["pad"].as_u64().unwrap_or(1)))
}

/// A Bluetooth DualShock 4.
fn pad(device: DeviceId) -> PadInfo {
    let number = device.0.trim_start_matches("pad").parse::<u8>().unwrap_or(1);
    PadInfo {
        name: "Wireless Controller".to_owned(),
        vendor: 0x054c,
        product: 0x09cc,
        address: Some(format!("02:00:00:00:00:{number:02x}")),
        bus: Bus::Bluetooth,
        is_pad: true,
        has_guide: true,
        guid: "050000004c050000cc09000000810000".to_owned(),
        counts: Counts { buttons: 13, axes: 6, hats: 1 },
        rest: vec![0, 0, i16::MIN, 0, 0, i16::MIN],
        path: format!("/fake/{}", device.0),
        xinput_slot: None,
        battery: Some(Battery { percent: 80, charging: Some(false) }),
        device,
    }
}

impl FakePads {
    pub fn new(controls: &Arc<Controls>) -> Self {
        let state =
            Arc::new(Mutex::new(State { pads: vec![pad(DeviceId("pad1".to_owned()))], sender: None }));

        let plugged = state.clone();
        controls.on("pad-plugged", serde_json::json!({"pad": 2}), move |body| {
            let device = device_of(body);
            let mut state = lock(&plugged);
            state.pads.retain(|pad| pad.device != device);
            state.pads.push(pad(device.clone()));
            state.send(device, PadEvent::Added)
        });
        let gone = state.clone();
        controls.on("pad-gone", serde_json::json!({"pad": 1}), move |body| {
            let device = device_of(body);
            let mut state = lock(&gone);
            state.pads.retain(|pad| pad.device != device);
            state.send(device, PadEvent::Gone)
        });
        let pressed = state.clone();
        controls.on(
            "pad-button",
            serde_json::json!({"pad": 1, "button": "south", "down": true}),
            move |body| {
                let button: PadButton =
                    serde_json::from_value(body["button"].clone()).map_err(Error::other)?;
                let is_down = body["down"] != false;
                lock(&pressed).send(device_of(body), PadEvent::Button { button, is_down })
            },
        );
        Self { controls: controls.clone(), state }
    }
}

impl PadReader for FakePads {
    fn start(&self, _facts: Arc<dyn PadFacts>) -> Result<Receiver<(DeviceId, PadEvent)>> {
        self.controls.check("pads")?;
        let (sender, receiver) = sync_channel(QUEUE);
        lock(&self.state).sender = Some(sender);
        Ok(receiver)
    }

    fn pads(&self) -> Vec<PadInfo> {
        lock(&self.state).pads.clone()
    }

    fn load_mappings(&self, file: &Path) -> Result<()> {
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        self.controls.act("pads", format!("load {name}"))
    }
}

pub struct FakePadFacts {
    controls: Arc<Controls>,
}

impl FakePadFacts {
    pub fn new(controls: &Arc<Controls>) -> Self {
        Self { controls: controls.clone() }
    }
}

impl PadFacts for FakePadFacts {
    fn battery_of(&self, pad: &PadInfo) -> Option<Battery> {
        (self.controls.system == Os::Linux).then_some(pad.battery).flatten()
    }

    fn is_ignored(&self, pad: &PadInfo) -> bool {
        pad.name == "gamecore-virtual-pad"
    }

    fn sdl_hints(&self) -> &'static [(&'static str, &'static str)] {
        &[]
    }
}
