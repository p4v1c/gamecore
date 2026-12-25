//! Nothing runs at the start. The event `processes` says what does.

use std::{
    path::Path,
    sync::{Arc, Mutex},
};

use serde_json::json;

use super::controls::{Controls, lock};
use crate::{PadMirror, Result, Running, SessionTools};

pub struct FakeSessionTools {
    controls: Arc<Controls>,
    /// Shared with the event that changes it.
    running: Arc<Mutex<Vec<Running>>>,
}

impl FakeSessionTools {
    pub fn new(controls: &Arc<Controls>) -> Self {
        let running = Arc::<Mutex<Vec<Running>>>::default();
        let told = running.clone();
        controls.on("processes", json!([{"pid": 7, "name": "steam.exe"}]), move |body| {
            let number = |row: &serde_json::Value, key: &str| row[key].as_u64().unwrap_or_default();
            let rows = body.as_array().into_iter().flatten().map(|row| Running {
                pid: number(row, "pid") as u32,
                parent: number(row, "parent") as u32,
                born: number(row, "born"),
                name: row["name"].as_str().unwrap_or_default().to_owned(),
                path: row["path"].as_str().unwrap_or_default().into(),
                args: Vec::new(),
            });
            *lock(&told) = rows.collect();
            Ok(())
        });
        Self { controls: controls.clone(), running }
    }
}

impl SessionTools for FakeSessionTools {
    fn every_process(&self) -> Vec<Running> {
        lock(&self.running).clone()
    }

    fn own_processes(&self) -> Vec<Running> {
        Vec::new()
    }

    fn adopt(&self, pids: &[u32]) -> Vec<u32> {
        match self.controls.act("session tools", format!("adopt {pids:?}")) {
            Ok(()) => pids.to_vec(),
            Err(_) => Vec::new(),
        }
    }

    fn end(&self, pid: u32) {
        if self.controls.act("session tools", format!("end {pid}")).is_ok() {
            lock(&self.running).retain(|process| process.pid != pid);
        }
    }

    fn open(&self, target: &Path) -> Result<()> {
        self.controls.act("session tools", format!("open {}", target.display()))
    }

    fn mirror_pads(&self) -> Result<Option<PadMirror>> {
        self.controls.act("session tools", "mirror the pads")?;
        Ok(None)
    }
}
