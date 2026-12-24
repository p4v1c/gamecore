//! Native ports: scripts in a ROM folder that are games of their own, and MAME command files. Both can start
//! any program and may come from the network, so nothing runs that the owner did not allow. Spec 02 §1.7,
//! §1.8, §1.12; 05 §1.8, §1.9.

mod command;
mod header;
mod mame;
mod permission;
mod plan;

use crate::{foundation::paths::Paths, server::Task};

pub use command::port_command;
pub use header::save_folder_name;
pub use plan::{hold, plan, ready};

#[derive(Default)]
pub struct State {}

impl State {
    pub fn new(_paths: &Paths) -> Self {
        Self::default()
    }
}

/// What runs beside the server for as long as it lives.
pub fn background() -> Vec<Task> {
    Vec::new()
}

#[cfg(test)]
mod tests;
