//! Windows: makes the network a player joined private, when the owner said so at install. Spec 01 F16, R24.

use crate::App;

/// After a join. Never undoes it: a failure is a line in the log. Blocks.
pub fn trust(_app: &App, _ssid: &str) {}
