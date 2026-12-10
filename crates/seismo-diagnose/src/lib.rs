//! Plain-language rules that explain why the PC is slow, and the alerts.
//!
//! The rules are pure functions over samples: no AI, no internet, and no Windows calls,
//! so each rule can be tested with made-up samples. The rules and their thresholds are in
//! `docs/decisions/0004-why-slow-and-alerts.md`.

#![forbid(unsafe_code)]

pub mod alerts;
pub mod rules;
pub mod sample;

pub use alerts::{Alert, AlertSettings, Alerter};
pub use rules::{AppRef, BROWSERS, Check, Finding, Report, Rule, Severity, WindowsTask, report};
pub use sample::{AppUse, Sample, Window};
