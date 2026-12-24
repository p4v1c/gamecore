//! What a pad is called: by SDL3, for the emulators that find a pad by its name, and by a person.
//! Spec 06 §1.10.

use platform::{Os, PadInfo, SdlVersion};

use crate::App;

/// Names measured in SDL3, for a pad that went back to sleep before SDL3 was asked.
const MEASURED: [(u16, u16, &str); 5] = [
    (0x054c, 0x05c4, "PS4 Controller"),
    (0x054c, 0x09cc, "PS4 Controller"),
    (0x054c, 0x0ba0, "PS4 Controller"),
    (0x054c, 0x0ce6, "DualSense Wireless Controller"),
    (0x054c, 0x0df2, "DualSense Edge Wireless Controller"),
];
const MEASURED_ON_WINDOWS: (u16, u16, &str) = (0x057e, 0x2009, "Nintendo Switch Pro Controller");
const MICROSOFT: u16 = 0x045e;
const XINPUT: &str = "XInput Controller";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameSource {
    /// SDL3 lists the pad now.
    Sdl3,
    /// Measured before.
    Table,
    /// Nobody knows: the name is the system's, and an emulator that finds pads by name would never see it.
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PadName {
    pub text: String,
    pub source: NameSource,
}

/// The name SDL3 emulators will show for this pad. Blocks while SDL3 is asked.
pub fn resolve(app: &App, pad: &PadInfo) -> PadName {
    let live = app.controllers.sdl.find(app, SdlVersion::Sdl3, pad).unwrap_or_else(|error| {
        log::warn!("SDL3 did not name {}: {}", pad.name, error.words());
        None
    });
    if let Some(text) = live.map(|found| found.name).filter(|name| !name.is_empty()) {
        return PadName { text, source: NameSource::Sdl3 };
    }
    without_sdl(app, pad)
}

/// The same when SDL3 has no answer.
pub fn without_sdl(app: &App, pad: &PadInfo) -> PadName {
    match measured(app.machine.capabilities.system, pad.vendor, pad.product) {
        Some(text) => PadName { text: text.to_owned(), source: NameSource::Table },
        None => PadName { text: pad.name.clone(), source: NameSource::Unknown },
    }
}

fn measured(system: Os, vendor: u16, product: u16) -> Option<&'static str> {
    if system == Os::Windows && vendor == MICROSOFT {
        return Some(XINPUT);
    }
    let on_windows = (system == Os::Windows).then_some(MEASURED_ON_WINDOWS);
    let known = MEASURED.into_iter().chain(on_windows);
    known.into_iter().find(|known| (known.0, known.1) == (vendor, product)).map(|known| known.2)
}

/// The name for a person: "Horipad Mini 4" says which pad is in their hands, even if no emulator says so.
pub fn for_a_person(app: &App, pad: &PadInfo, resolved: &PadName) -> String {
    if resolved.source != NameSource::Unknown {
        return resolved.text.clone();
    }
    let (vendor, product) = (hex(pad.vendor), hex(pad.product));
    app.controllers.mappings.community_name(&vendor, &product).unwrap_or_else(|| pad.name.clone())
}

/// `054c`.
pub fn hex(id: u16) -> String {
    format!("{id:04x}")
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::server::testing::TestServer;

    // spec 06 R54, R55
    #[test]
    fn a_name_of_the_community_is_for_people_only() {
        let server = TestServer::start();
        let app = &server.app;
        std::fs::create_dir_all(app.paths.shipped_data()).unwrap();
        let line = "030000000df000000100000000000000,Horipad Mini 4,a:b0,platform:Linux,";
        std::fs::write(app.paths.shipped_data().join("gamecontrollerdb.txt"), line).unwrap();
        let pad = app.machine.pad_reader.pads().remove(1);

        let name = resolve(app, &pad);
        assert_eq!(name, PadName { text: "Invented USB Pad".into(), source: NameSource::Unknown });
        assert_eq!(for_a_person(app, &pad, &name), "Horipad Mini 4");
    }

    #[test]
    fn sdl3_comes_before_the_table() {
        let server = TestServer::on(Os::Windows);
        let pad = server.app.machine.pad_reader.pads().remove(0);
        assert_eq!(resolve(&server.app, &pad).source, NameSource::Table);
        let named = json!({"version": "sdl3", "pads": [{"vendor": 0x054c, "product": 0x0ce6, "guid": "",
            "name": "PS5 Controller", "path": "", "address": null, "axes": 0, "mapping": ""}]});
        server.pc().happen("sdl-answers", &named).unwrap();
        let name = resolve(&server.app, &pad);
        assert_eq!((name.text.as_str(), name.source), ("PS5 Controller", NameSource::Sdl3));
        assert_eq!(for_a_person(&server.app, &pad, &name), "PS5 Controller");
    }

    #[test]
    fn every_xbox_pad_has_one_name_on_windows() {
        assert_eq!(measured(Os::Windows, 0x045e, 0x0b13), Some("XInput Controller"));
        assert_eq!(measured(Os::Linux, 0x045e, 0x0b13), None);
        assert_eq!(measured(Os::Linux, 0x057e, 0x2009), None);
        assert_eq!(measured(Os::Linux, 0x054c, 0x0ba0), Some("PS4 Controller"));
    }
}
