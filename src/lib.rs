//! Aegis: a privacy-first browser for Windows, written in Rust on the Servo engine.

#![cfg(windows)]

pub mod audit;
pub mod cell;
pub mod downloads;
pub mod engine;
pub mod handoff;
pub mod ledger;
pub mod linkguard;
pub mod links;
pub mod palette;
pub mod preset;
pub mod profile;
pub mod relay;
pub mod sandbox;
mod theme;
pub mod update;
pub mod window;
pub mod xray;
