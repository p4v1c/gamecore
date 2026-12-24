//! A GameCube adapter is plugged in.

use std::{collections::HashMap, sync::Arc};

use super::controls::Controls;
use crate::{Result, Usb};

pub struct FakeUsb {
    controls: Arc<Controls>,
}

impl FakeUsb {
    pub fn new(controls: &Arc<Controls>) -> Self {
        Self { controls: controls.clone() }
    }
}

impl Usb for FakeUsb {
    fn inventory(&self) -> Result<HashMap<String, String>> {
        self.controls.check("usb")?;
        Ok(HashMap::from([("057e:0337".to_owned(), "Invented Adapter".to_owned())]))
    }

    fn announce_again(&self) -> Result<()> {
        self.controls.act("usb", "announce again")
    }
}
