//! One window that fills the screen, called what `/api/dev/driven-windows` says. Everything asked is noted.

use std::sync::{Arc, Mutex};

use serde_json::json;

use super::controls::{Controls, lock};
use crate::{DrivenWindow, Place, Result, Wanted, WindowDriver};

pub struct FakeWindowDriver {
    controls: Arc<Controls>,
    titles: Arc<Mutex<Vec<String>>>,
}

impl FakeWindowDriver {
    pub fn new(controls: &Arc<Controls>) -> Self {
        let titles = Arc::new(Mutex::new(vec!["Fake game".to_owned()]));
        let of_event = titles.clone();
        controls.on("driven-windows", json!({"titles": ["[p1:w1] melonDS"]}), move |body| {
            let named = body["titles"].as_array().into_iter().flatten();
            *lock(&of_event) = named.filter_map(|title| Some(title.as_str()?.to_owned())).collect();
            Ok(())
        });
        Self { controls: controls.clone(), titles }
    }

    fn note(&self, what: &str) -> Result<()> {
        self.controls.act("window_driver", what)
    }
}

impl WindowDriver for FakeWindowDriver {
    fn screen(&self) -> Result<Place> {
        Ok(Place { left: 0, top: 0, right: 1920, bottom: 1080 })
    }

    fn windows(&self, _process: u32) -> Result<Vec<DrivenWindow>> {
        let titles = lock(&self.titles).clone();
        Ok((1..).zip(titles).map(|(id, title)| DrivenWindow { id, title }).collect())
    }

    fn in_front(&self) -> Result<Option<u64>> {
        Ok(Some(1))
    }

    fn bring_to_front(&self, window: u64) -> Result<()> {
        self.note(&format!("front {window}"))
    }

    fn place(&self, window: u64, at: Place) -> Result<()> {
        self.note(&format!("place {window} {},{} {},{}", at.left, at.top, at.right, at.bottom))
    }

    fn show(&self, window: u64, is_shown: bool) -> Result<()> {
        self.note(&format!("{} {window}", if is_shown { "show" } else { "hide" }))
    }

    fn is_fullscreen(&self, _window: u64) -> Result<bool> {
        Ok(true)
    }

    fn hold_f11(&self, window: u64, is_down: bool) -> Result<()> {
        self.note(&format!("f11 {} {window}", if is_down { "down" } else { "up" }))
    }

    fn press_menu(&self, window: u64, _title: Wanted<'_>, path: &[Wanted<'_>]) -> Result<()> {
        self.note(&format!("menu of {} steps in {window}", path.len()))
    }
}
