//! The Bluetooth radio and the pads paired on it may wake the PC: a pad calls it through the radio. The server
//! does the same for those paired later. A PC with Modern Standby may list nothing for its radio: Windows keeps
//! it up by itself.

use std::collections::HashMap;

use anyhow::{Context, Result};

use crate::{
    record::Record,
    settings::Settings,
    system::{Said, Say, Step},
    windows::win32::wmi::{self, Row},
};

const RADIO_BUSES: [&str; 2] = [r"USB\", r"PCI\"];
/// The service of pads and keyboards: classic, then low energy.
const INPUT_DEVICES: [&str; 2] = [r"BTHENUM\{00001124-", r"BTHLEDEVICE\{00001812-"];

pub struct BluetoothWake;

/// Without the number WMI puts behind: `USB\VID_8087&PID_0029\5&1_0`.
fn instance(name: &str) -> &str {
    match name.rsplit_once('_') {
        Some((instance, number)) if !number.is_empty() && number.bytes().all(|it| it.is_ascii_digit()) => {
            instance
        }
        _ => name,
    }
}

fn may_wake(instance: &str, class: Option<&str>) -> bool {
    let instance = instance.to_uppercase();
    let starts = |list: &[&str]| list.iter().any(|start| instance.starts_with(start));
    (class == Some("Bluetooth") && starts(&RADIO_BUSES)) || starts(&INPUT_DEVICES)
}

fn all() -> Result<Vec<Row>> {
    wmi::rows(r"root\wmi", "SELECT * FROM MSPower_DeviceWakeEnable")
}

/// Those that should and do not yet.
fn asleep() -> Result<Vec<Row>> {
    let classes: HashMap<String, String> =
        wmi::rows(r"root\cimv2", "SELECT DeviceID, PNPClass FROM Win32_PnPEntity")?
            .iter()
            .map(|row| (row.text("DeviceID").to_uppercase(), row.text("PNPClass")))
            .collect();
    let mut rows = all()?;
    rows.retain(|row| {
        let name = row.text("InstanceName");
        let instance = instance(&name);
        let class = classes.get(&instance.to_uppercase()).map(String::as_str);
        row.is("Enable") == Some(false) && may_wake(instance, class)
    });
    Ok(rows)
}

impl Step for BluetoothWake {
    fn name(&self) -> &'static str {
        "allow-bluetooth-wake"
    }

    fn label(&self) -> &'static str {
        "Waking by Bluetooth"
    }

    fn is_core(&self) -> bool {
        false
    }

    fn is_console_only(&self) -> bool {
        true
    }

    fn plan(&self, _settings: &Settings, _record: &Record) -> Result<Vec<String>> {
        // Not every PC lists them, and not to everybody.
        let rows = asleep().unwrap_or_default();
        Ok(rows
            .iter()
            .map(|row| format!("let {} wake the PC", instance(&row.text("InstanceName"))))
            .collect())
    }

    fn apply(&self, _settings: &Settings, record: &mut Record, say: Say) -> Result<()> {
        let rows = match asleep() {
            Ok(rows) => rows,
            Err(error) => {
                say(Said::Warning(format!("the devices that wake the PC cannot be read: {error:#}")));
                return Ok(());
            }
        };
        for row in rows {
            record.note(self.name(), &row.text("InstanceName"), false)?;
            row.set("Enable", true)?;
        }
        Ok(())
    }

    fn undo(&self, record: &Record, say: Say) -> Result<()> {
        let Some(noted) = super::noted(record, self.name()) else { return Ok(()) };
        let rows = all();
        for name in noted.keys().filter(|key| *key != "applied") {
            let put_back = || -> Result<()> {
                let rows = rows.as_ref().map_err(|error| anyhow::anyhow!("{error:#}"))?;
                let row = rows.iter().find(|row| row.text("InstanceName") == *name);
                row.context("the device is gone")?.set("Enable", false)
            };
            // Unpaired since: nothing is left to put back.
            if let Err(error) = put_back() {
                say(Said::Warning(format!("{name} keeps its right to wake the PC: {error:#}")));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec 11 R44
    #[test]
    fn the_radio_and_its_pads_wake_the_pc_and_nothing_else() {
        assert!(may_wake(r"USB\VID_8087&PID_0029\5&1", Some("Bluetooth")));
        assert!(may_wake(r"BthEnum\{00001124-0000-1000-8000-00805f9b34fb}_VID&0002054c\7&2", None));
        assert!(may_wake(r"BTHLEDevice\{00001812-0000-1000-8000-00805f9b34fb}\8&1", Some("HIDClass")));
        for (instance, class) in [
            (r"USB\VID_046D&PID_C52B\5&2", Some("Keyboard")),
            (r"PCI\VEN_8086&DEV_15BB\3&1", Some("Net")),
            (r"BTHENUM\{0000110b-0000-1000-8000-00805f9b34fb}\7&3", Some("Bluetooth")),
        ] {
            assert!(!may_wake(instance, class), "{instance}");
        }
    }

    #[test]
    fn the_number_of_wmi_is_no_part_of_the_name() {
        assert_eq!(instance(r"USB\VID_8087&PID_0029\5&1_0"), r"USB\VID_8087&PID_0029\5&1");
        assert_eq!(instance(r"USB\VID_8087"), r"USB\VID_8087");
        assert_eq!(instance(r"HID\ABC_x"), r"HID\ABC_x");
    }
}
