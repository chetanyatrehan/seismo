//! Stores samples on disk for Rewind.
//!
//! Recent samples are kept at full detail and older ones are downsampled, so the history
//! stays small and its size has a fixed upper limit.

#![forbid(unsafe_code)]
