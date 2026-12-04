//! Reads live system and process metrics from Windows.
//!
//! This is the only crate that calls Win32 APIs directly. Each `unsafe` call is wrapped
//! in a small function with a `// SAFETY:` comment, and the rest of Seismo uses the safe
//! functions this crate exports.
