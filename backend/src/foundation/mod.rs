//! What every feature stands on: folders, settings files, the database, events, errors, logs, downloads and
//! the workers that may block. Nothing here knows a feature's rules.

pub mod child_lines;
pub mod config;
pub mod database;
pub mod download;
pub mod errors;
pub mod events;
pub mod ids;
pub mod json_store;
pub mod log_files;
pub mod logs;
pub mod paths;
pub mod text;
pub mod url;
pub mod worker;

pub use errors::Error;
pub use events::Event;
pub use ids::{GameKey, PackId, ProfileId, RunId, SystemId};
pub use platform::crash_point;
