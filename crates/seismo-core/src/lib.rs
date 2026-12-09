//! Shared data types and rules for Seismo.
//!
//! This crate holds plain data and pure functions only: no Windows calls and no I/O, so
//! every other crate and every test can use it.

#![forbid(unsafe_code)]

pub mod boot;
pub mod end;
pub mod format;
pub mod group;
pub mod process;
pub mod protect;
pub mod rate;
pub mod startup;
pub mod xml;
