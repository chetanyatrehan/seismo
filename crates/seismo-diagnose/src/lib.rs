//! Plain-language rules that explain why the PC is slow.
//!
//! The rules are pure functions over samples: no AI, no internet, and no Windows calls,
//! so each rule can be tested with recorded data.

#![forbid(unsafe_code)]
