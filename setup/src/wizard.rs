//! placeholder
use std::{path::PathBuf, sync::Arc};

use crate::system::SystemSetup;

pub fn run(_system: &Arc<dyn SystemSetup>, _release: Option<PathBuf>) -> anyhow::Result<()> {
    anyhow::bail!("not written yet")
}
