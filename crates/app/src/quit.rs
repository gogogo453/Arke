// Copyright (C) 2026 Koimsurai
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.
// Changes: Copyright (C) 2026 gogogo453

//! Quitting Arke: right away, or once the running file operations are done (`finish_first.rs`).
//!
//! This used to live in `update_quiet.rs`, which also put a downloaded update in place as Arke
//! quit. That auto-update mechanism is removed from this fork (see `CLAUDE.md`); quitting now only
//! quits.

use std::sync::atomic::{AtomicU8, Ordering};

use gpui::App;

/// Why Arke quits (kept for the log and for tests).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum QuitReason {
    /// Tray Exit, or the last window closed without background mode.
    User = 1,
    /// Asked by another process (the installer's `--quit`, the uninstaller) or by Remove Arke.
    Other = 3,
}

static QUIT_REASON: AtomicU8 = AtomicU8::new(0);

/// Quits, or once the running file operations are done (`finish_first.rs`).
pub(crate) fn quit(reason: QuitReason, cx: &mut App) {
    if crate::finish_first::busy(cx) {
        crate::finish_first::quit_after(reason, cx);
    } else {
        quit_now(reason, cx);
    }
}

/// Quits, noting why.
pub(crate) fn quit_now(reason: QuitReason, cx: &mut App) {
    note_quit(reason);
    cx.quit();
}

/// Whether Arke was told to quit (tests: there `cx.quit` does nothing).
#[cfg(test)]
pub(crate) fn quit_noted() -> bool {
    QUIT_REASON.load(Ordering::Relaxed) != 0
}

/// Notes why Arke is about to quit.
pub(crate) fn note_quit(reason: QuitReason) {
    log::info!("quitting: {reason:?}");
    QUIT_REASON.store(reason as u8, Ordering::Relaxed);
}

/// Whether a file operation runs or waits for its turn.
pub(crate) fn ops_running(cx: &App) -> bool {
    crate::op_center::OpCenter::jobs(cx)
        .iter()
        .any(crate::op_center::Job::running)
}
