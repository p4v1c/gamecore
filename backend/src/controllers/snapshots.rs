//! Settings of a pad the owner once made by hand and an old version of GameCore kept. Nothing makes new ones;
//! those there are given back when a pad of that model connects. Spec 06 §1.14.

use std::{io, path::PathBuf};

use platform::files;

use super::{mapping_line::model_of, names::hex};
use crate::{
    App,
    foundation::{PackId, errors::Result},
};

const FOLDER: &str = "controller-snapshots";
/// Where the Linux edition kept them.
const FORMER_FOLDER: &str = ".local/share/gamecore";
/// What an emulator writes for a player without a pad: it names no other one.
const NO_DEVICE: [&str; 2] = ["", "None"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Snapshot {
    Kept(String),
    /// It is of another pad: given back, it would undo what the owner set since, at every connection.
    OfAnotherPad(String),
}

/// What was kept for this model under the first of these ids that has something. Blocks.
pub fn find<'a>(
    app: &App,
    packs: impl IntoIterator<Item = &'a PackId>,
    vendor: u16,
    product: u16,
) -> Result<Option<Snapshot>> {
    let name = format!("{}_{}.snap", hex(vendor), hex(product));
    let folders: [PathBuf; 2] =
        [app.paths.config_file(FOLDER), app.paths.roots().home.join(FORMER_FOLDER).join(FOLDER)];
    let places = packs.into_iter().flat_map(|pack| folders.iter().map(|it| it.join(pack.as_str())));
    for folder in places {
        let block = match files::read_shared(&folder.join(&name)) {
            Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error.into()),
        };
        let expected = app.controllers.mappings.community_name(&hex(vendor), &hex(product));
        return Ok(Some(match other_pad_in(&block, vendor, product, expected.as_deref()) {
            Some(other) => Snapshot::OfAnotherPad(other),
            None => Snapshot::Kept(block),
        }));
    }
    Ok(None)
}

/// The first GUID or device name in `block` that is not this pad's.
fn other_pad_in(block: &str, vendor: u16, product: u16, expected: Option<&str>) -> Option<String> {
    // Azahar writes `:` and `,` as `$0` and `$1` inside a binding: that digit would hide the GUID after it.
    let plain = block.replace("$0", "  ").replace("$1", "  ");
    let ours = Some((hex(vendor), hex(product)));
    let mut words = plain.split(|letter: char| !letter.is_ascii_hexdigit());
    if let Some(guid) = words.find(|word| word.len() == 32 && model_of(word) != ours) {
        return Some(guid.to_owned());
    }
    // RMG names the pad instead. A model without a name in the community's file cannot disagree.
    let expected = expected?;
    let named =
        block.lines().filter(|line| line.starts_with("DeviceName")).filter_map(|line| line.split_once('='));
    let mut names = named.map(|(_, name)| name.trim().trim_matches('"'));
    names.find(|name| !NO_DEVICE.contains(name) && *name != expected).map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::server::testing::TestServer;

    #[test]
    fn a_block_of_another_pad_is_told() {
        let other = |block: &str, expected: Option<&str>| other_pad_in(block, 0x054c, 0x09cc, expected);
        let (ds4, xbox) = ("03008fe54c050000cc09000000006800", "050000005e040000fd02000003090000");
        assert_eq!(
            other(&format!("button_a=\"button:0,guid:{ds4},port:0\"\n<uuid>0_{ds4}</uuid>"), None),
            None
        );
        assert_eq!(other(&format!("<uuid>0_{xbox}</uuid>"), None).as_deref(), Some(xbox));
        assert_eq!(other(&format!("left:axis$00$1guid$0{xbox}$1port"), None).as_deref(), Some(xbox));
        let rmg = "DeviceName = \"PS4 Controller\"\nDeviceName = \"None\"\nDeviceName = \"\"";
        assert_eq!(other(rmg, Some("PS4 Controller")), None);
        assert_eq!(other(rmg, Some("Xbox")).as_deref(), Some("PS4 Controller"));
        assert_eq!(other(rmg, None), None);
    }

    #[test]
    fn both_places_are_read() {
        let server = TestServer::start();
        let (app, melonds) = (&server.app, PackId::parse("melonds").unwrap());
        let other = PackId::parse("other").unwrap();
        let write = |folder: PathBuf, text: &str| {
            std::fs::create_dir_all(folder.join("melonds")).unwrap();
            std::fs::write(folder.join("melonds/054c_0ce6.snap"), text).unwrap();
        };
        assert_eq!(find(app, [&other, &melonds], 0x054c, 0x0ce6).unwrap(), None);
        write(app.paths.roots().home.join(FORMER_FOLDER).join(FOLDER), "old");
        assert_eq!(
            find(app, [&other, &melonds], 0x054c, 0x0ce6).unwrap(),
            Some(Snapshot::Kept("old".into()))
        );
        write(app.paths.config_file(FOLDER), "new");
        assert_eq!(
            find(app, [&other, &melonds], 0x054c, 0x0ce6).unwrap(),
            Some(Snapshot::Kept("new".into()))
        );
    }
}
