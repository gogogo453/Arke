// Copyright (C) 2026 gogogo453
// SPDX-License-Identifier: AGPL-3.0-only

//! A program in a pseudoconsole: started, written to, resized, and ended. Windows only; elsewhere
//! starting one fails.

use std::ffi::OsString;
use std::path::PathBuf;

#[cfg(not(windows))]
mod unsupported;
#[cfg(windows)]
mod windows;

#[cfg(not(windows))]
pub(crate) use unsupported::{Console, Ends, Process, start};
#[cfg(windows)]
pub(crate) use windows::{Console, Ends, Process, start};

/// The size of the screen in cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Size {
    /// At least 2.
    pub columns: u16,
    /// At least 1.
    pub rows: u16,
}

impl Size {
    /// The size, kept to what a console can have.
    #[must_use]
    pub fn new(columns: u16, rows: u16) -> Self {
        const MOST: u16 = 1000;
        Self {
            columns: columns.clamp(2, MOST),
            rows: rows.clamp(1, MOST),
        }
    }
}

/// What to start.
pub(crate) struct Start {
    pub(crate) program: PathBuf,
    pub(crate) command_line: OsString,
    pub(crate) folder: PathBuf,
    /// Set on top of Arke's own environment, or taken out of it (`None`).
    pub(crate) environment: Vec<(String, Option<String>)>,
    pub(crate) size: Size,
    /// Where Arke's own console is kept; `None` is for the system's.
    pub(crate) console: Option<PathBuf>,
}

/// What a start gives.
pub(crate) struct Started {
    pub(crate) console: Console,
    pub(crate) process: Process,
    pub(crate) ends: Ends,
}
