//! Shared data types and rules for Seismo.
//!
//! This crate holds plain data and pure functions only: no Windows calls and no I/O, so
//! every other crate and every test can use it.

#![forbid(unsafe_code)]

pub mod process;
pub mod rate;
