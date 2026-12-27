//! Aegis: a privacy-first browser for Windows, written in Rust on the Servo engine.

#![cfg(windows)]

pub mod audit;
pub mod blocker;
pub mod bookmarks;
pub mod cell;
mod decoder;
pub mod diagnostics;
pub mod downloads;
pub mod engine;
pub mod handoff;
pub mod history;
pub mod ledger;
pub mod linkguard;
pub mod links;
mod media;
pub mod palette;
mod picture;
pub mod preset;
pub mod profile;
pub mod relay;
pub mod sandbox;
pub mod settings;
pub mod shortcuts;
mod sound;
mod speaker;
pub mod store;
pub mod system;
mod theme;
pub mod update;
pub mod window;
pub mod xray;
