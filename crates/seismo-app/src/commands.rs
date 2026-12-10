//! Commands for the installer and the uninstaller. Each one does its job without a window
//! and ends the process with an exit code:
//!
//! - `--quit` asks a running Seismo to close the way "Quit Seismo" does, so it writes its
//!   history first, and waits up to 10 seconds for it to end. 0 when no Seismo runs any
//!   more, 1 if it is still running.
//! - `--count-delays` exits with the number of startup apps Seismo delays (at most 255).
//! - `--undo-delays` starts every delayed app with Windows again, without the delay, and
//!   removes Seismo's tasks. Exits with the number that could not be undone.

use std::time::Duration;

use seismo_collect::instance;
use seismo_collect::startup::Places;
use seismo_core::startup::DELAY_FOLDER;

use crate::startup_page::undo_all_delays;

pub const QUIT: &str = "--quit";
pub const COUNT_DELAYS: &str = "--count-delays";
pub const UNDO_DELAYS: &str = "--undo-delays";

/// Runs the command in the first argument, or `None` to start Seismo normally.
pub fn run(mut args: impl Iterator<Item = String>, instance_name: &str) -> Option<i32> {
    match args.next()?.as_str() {
        QUIT => Some(quit(instance_name)),
        COUNT_DELAYS => Some(
            seismo_collect::tasks::delays(DELAY_FOLDER)
                .map(|d| d.len().min(255) as i32)
                .unwrap_or(0),
        ),
        UNDO_DELAYS => {
            let (_, failed) = undo_all_delays(&Places::windows(), DELAY_FOLDER);
            Some(failed.min(255) as i32)
        }
        _ => None,
    }
}

fn quit(instance_name: &str) -> i32 {
    // Nothing to do when no Seismo runs.
    if instance::claim(instance_name).is_some() {
        return 0;
    }
    // A Seismo that has just started may not have its hidden window yet.
    for _ in 0..20 {
        if instance::ask_to_quit() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    for _ in 0..100 {
        std::thread::sleep(Duration::from_millis(100));
        if instance::claim(instance_name).is_some() {
            return 0;
        }
    }
    1
}
