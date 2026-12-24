//! A server with the packs of this repository, for the tests of this feature.

use std::{fs, path::PathBuf};

use platform::Os;
use serde_json::{Value, json};

use super::{Pack, PackOrigin, loader::Found};
use crate::{foundation::PackId, server::testing::TestServer};

pub fn catalog() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../catalog").canonicalize().unwrap()
}

/// `nes` and `ppsspp`, as they are shipped.
pub fn shipped(system: Os) -> TestServer {
    let server = TestServer::on(system);
    platform::files::link_dir(&server.app.paths.shipped_packs(), &catalog()).unwrap();
    server
}

pub fn id(text: &str) -> PackId {
    PackId::parse(text).unwrap()
}

/// A pack of the owner's folder.
pub fn write_local(server: &TestServer, name: &str, pack: &Value) -> PathBuf {
    let folder = server.app.paths.local_packs().join(name);
    fs::create_dir_all(&folder).unwrap();
    platform::files::write_atomically(&folder.join("pack.json"), pack.to_string().as_bytes()).unwrap();
    folder
}

/// A console that starts `/bin/<id>`, and what a test adds.
pub fn console(id: &str, more: Value) -> Value {
    let mut pack = json!({"id": id, "kind": "emulator", "label": id, "platform": "X", "color": "#00439c",
        "windows": true, "roms": {"extensions": ["*.rom"]}, "launch": {"path": format!("/bin/{id}")},
        "perGame": {"supported": false, "why": "Nobody tried."}});
    pack.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    pack
}

pub fn found(pack: Value, system: Os) -> Found {
    let pack = Pack::read(pack, system).unwrap().unwrap();
    assert_eq!(pack.faults(system), Vec::<String>::new());
    Found { pack: pack.into(), origin: PackOrigin::Shipped, folder: PathBuf::new(), restricted: Vec::new() }
}
