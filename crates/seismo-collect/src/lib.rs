//! Reads live system and process metrics from Windows.
//!
//! This is the only crate that calls Win32 APIs directly. Each `unsafe` block holds one
//! Windows call with a `// SAFETY:` comment, buffers that Windows fills are parsed with
//! bounds-checked safe code (see `bytes`), and handles close themselves (see `handle`).
//! The rest of Seismo uses the safe functions this crate exports. See docs/data-sources.md
//! for what each function reads and which data needs admin rights.

#![cfg(windows)]

mod bytes;
mod collector;
mod handle;

pub mod actions;
pub mod autostart;
pub mod desktop;
pub mod details;
pub mod devices;
pub mod eventlog;
pub mod icons;
pub mod instance;
pub mod pdh;
pub mod priority;
pub mod processes;
pub mod registry;
pub mod services;
pub mod shell;
pub mod startup;
pub mod system;
pub mod tasks;
pub mod tray;

pub use collector::Collector;
