//! The routes of the logs: how much, delete them, and what the interface reports. Spec 01 §2.5. The writer
//! is `foundation/logs.rs`.

mod routes;
#[cfg(test)]
mod tests;

pub use routes::routes;
