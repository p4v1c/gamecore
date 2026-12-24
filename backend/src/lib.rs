//! The GameCore server. One folder per feature; what differs between systems is in the package `platform`.
//!
//! Start with `CONTRIBUTING.md`.

#![forbid(unsafe_code)]

mod app;
pub mod boot;
pub mod cli;
#[cfg(feature = "fake")]
pub mod fake_setup;
pub mod foundation;
pub mod server;

// Not `pub`: the compiler then says what nobody calls any more.
mod addons;
mod auth;
mod bezels;
mod bios;
mod controllers;
mod discord;
mod emulators;
mod launch;
mod library;
mod logs;
mod media;
mod packs;
mod ports;
mod power;
mod profiles;
mod settings;
mod system;
mod themes;
mod update;

pub use app::{App, AppParts};
