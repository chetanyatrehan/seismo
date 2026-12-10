//! Commands for the installer and the uninstaller. Each one does its job without a window
//! and ends the process with an exit code:
//!
//! - `--quit` asks a running Seismo to close the way "Quit Seismo" does, so it writes its
//!   history first, and waits up to 10 seconds for its process to end. Exits with 0 when
//!   none was running, 3 when one was closed, 1 if it is still running.
//! - `--count-delays` exits with the number of startup apps Seismo delays (at most 254),
//!   or 255 if they could not be read.
//! - `--undo-delays` starts every delayed app with Windows again, without the delay, and
//!   removes Seismo's tasks. Exits with the number that could not be undone (at most 254).

use std::time::{Duration, Instant};

use seismo_collect::instance;
use seismo_collect::startup::Places;
use seismo_core::startup::DELAY_FOLDER;

use crate::startup_page::undo_all_delays;

pub const QUIT: &str = "--quit";
pub const COUNT_DELAYS: &str = "--count-delays";
pub const UNDO_DELAYS: &str = "--undo-delays";

/// `--quit`'s exit codes.
pub const NONE_RUNNING: i32 = 0;
pub const CLOSED: i32 = 3;
pub const STILL_RUNNING: i32 = 1;
/// `--count-delays` could not read Task Scheduler.
pub const UNKNOWN: i32 = 255;

/// Runs the command in the first argument, or `None` to start Seismo normally.
pub fn run(mut args: impl Iterator<Item = String>, instance_name: &str) -> Option<i32> {
    match args.next()?.as_str() {
        QUIT => Some(quit(instance_name)),
        COUNT_DELAYS => Some(
            seismo_collect::tasks::delays(DELAY_FOLDER)
                .map(|d| d.len().min(254) as i32)
                .unwrap_or(UNKNOWN),
        ),
        UNDO_DELAYS => {
            let (_, failed) = undo_all_delays(&Places::windows(), DELAY_FOLDER);
            Some(failed.min(254) as i32)
        }
        _ => None,
    }
}

fn quit(instance_name: &str) -> i32 {
    // Nothing to do when no Seismo runs.
    if instance::claim(instance_name).is_some() {
        return NONE_RUNNING;
    }
    let deadline = Instant::now() + Duration::from_secs(10);
    // A Seismo that has just started may not have its hidden window yet: keep asking.
    // Then wait for its process to end, not only for its single-instance claim to go, so
    // its exe can be replaced as soon as this returns.
    while Instant::now() < deadline {
        if let Some(pid) = instance::ask_to_quit() {
            let left = deadline.saturating_duration_since(Instant::now());
            return if instance::wait_for_exit(pid, left) {
                CLOSED
            } else {
                STILL_RUNNING
            };
        }
        if instance::claim(instance_name).is_some() {
            // It ended before its window appeared.
            return CLOSED;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    STILL_RUNNING
}
