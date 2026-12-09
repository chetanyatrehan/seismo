//! Stores samples on disk for Rewind.
//!
//! Recent samples are kept at full detail and older ones are summarised per minute, so the
//! history stays small and its size has a fixed upper limit. Spikes are found while
//! recording and stored as events. The design, the file format and the rules are in
//! `docs/decisions/0002-history-store.md`.
//!
//! This crate has no unsafe code and no dependencies, so all of it can be tested on its
//! own with files in a temporary folder.

#![forbid(unsafe_code)]

pub mod codec;
mod crc;
pub mod events;
pub mod segment;
pub mod store;
pub mod summary;
pub mod tick;
pub mod time;

pub use codec::{AppInfo, Event, Metric, Totals};
pub use store::{Moment, OpenError, Options, Point, Resolution, Store};
pub use tick::{AppSample, Tick, busiest};

/// A temporary folder for a test, deleted afterwards.
#[cfg(test)]
pub(crate) mod testdir {
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU32, Ordering};

    static NEXT: AtomicU32 = AtomicU32::new(0);

    pub struct TestDir(PathBuf);

    impl TestDir {
        pub fn new(name: &str) -> Self {
            let n = NEXT.fetch_add(1, Ordering::Relaxed);
            let path =
                std::env::temp_dir().join(format!("seismo-test-{name}-{}-{n}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).expect("create a test folder");
            Self(path)
        }

        pub fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}
