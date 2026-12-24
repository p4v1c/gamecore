//! Native ports: scripts in a ROM folder that are games of their own, and MAME command files. Both can start
//! any program and may come from the network, so nothing runs that the owner did not allow. Spec 02 §1.7,
//! §1.8, §1.12; 05 §1.8, §1.9.

mod command;
mod header;
mod mame;
mod permission;
mod plan;

pub use command::port_command;
pub use header::save_folder_name;
pub use plan::{hold, plan, ready};

#[cfg(test)]
mod tests;
