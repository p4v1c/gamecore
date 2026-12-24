//! Linux: the kernel's own list of what is on the USB bus.

use std::{collections::HashMap, fs, path::Path, time::Duration};

use super::session;
use crate::{Error, Result, Usb, ask};

const DEVICES: &str = "/sys/bus/usb/devices";
const LIMIT: Duration = Duration::from_secs(10);

#[derive(Default)]
pub struct LinuxUsb;

impl Usb for LinuxUsb {
    fn inventory(&self) -> Result<HashMap<String, String>> {
        inventory(Path::new(DEVICES))
    }

    fn announce_again(&self) -> Result<()> {
        // The words of the sudoers line. -n: a password asked where nobody can type one would hang.
        let answer = ask(session::command("sudo").args(["-n", "udevadm", "trigger"]), LIMIT)?;
        if answer.is_success() { Ok(()) } else { Err(Error::other(answer.complaint())) }
    }
}

fn inventory(folder: &Path) -> Result<HashMap<String, String>> {
    let mut nodes: Vec<_> = fs::read_dir(folder)?.flatten().map(|entry| entry.path()).collect();
    nodes.sort();
    let mut found = HashMap::new();
    for node in nodes {
        let read = |name: &str| {
            let text = fs::read_to_string(node.join(name)).ok()?;
            Some(text.trim().to_owned()).filter(|text| !text.is_empty())
        };
        // Without ids: an interface of a device, or one unplugged at this moment.
        let (Some(vendor), Some(product)) = (read("idVendor"), read("idProduct")) else { continue };
        let name = read("product").or_else(|| read("manufacturer")).unwrap_or_default();
        found.entry(format!("{vendor}:{product}").to_lowercase()).or_insert(name);
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec 08 R84
    #[test]
    fn a_device_is_listed_once_by_its_ids_in_lower_case() {
        let bus = tempfile::tempdir().unwrap();
        let node = |name: &str, files: &[(&str, &str)]| {
            fs::create_dir(bus.path().join(name)).unwrap();
            for (file, text) in files {
                fs::write(bus.path().join(name).join(file), format!("{text}\n")).unwrap();
            }
        };
        node("1-1", &[("idVendor", "057E"), ("idProduct", "0337"), ("product", "Invented Adapter")]);
        node("1-2", &[("idVendor", "057e"), ("idProduct", "0337"), ("product", "The same one again")]);
        node("1-3", &[("idVendor", "f00d"), ("idProduct", "0001"), ("manufacturer", "Nobody")]);
        node("1-1:1.0", &[("bInterfaceNumber", "00")]);
        let found = inventory(bus.path()).unwrap();
        let wanted = [("057e:0337", "Invented Adapter"), ("f00d:0001", "Nobody")];
        assert_eq!(found, wanted.map(|(id, name)| (id.to_owned(), name.to_owned())).into());
        assert!(inventory(&bus.path().join("missing")).is_err());
    }
}
