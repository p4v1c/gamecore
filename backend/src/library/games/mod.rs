//! The games of a system: the scan of its folder, and the lists kept in memory.

mod discs;
mod kept;
mod list;
mod scan;

pub use kept::Lists;
pub use list::{list, shown_instead};
pub use scan::{Entry, children, matches_any};
