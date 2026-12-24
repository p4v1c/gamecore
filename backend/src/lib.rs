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

pub mod addons;
pub mod auth;
pub mod bezels;
pub mod bios;
pub mod controllers;
pub mod discord;
pub mod emulators;
pub mod launch;
pub mod library;
pub mod logs;
pub mod media;
pub mod packs;
pub mod ports;
pub mod power;
pub mod profiles;
pub mod settings;
pub mod system;
pub mod themes;
pub mod update;

pub use app::{App, AppParts};
