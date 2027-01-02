// Copyright (C) 2026 gogogo453
// SPDX-License-Identifier: AGPL-3.0-only

//! No pseudoconsole here yet: the terminal says so when it is opened.

use std::fs::File;
use std::io;

use super::{Size, Start, Started};

/// Never made here.
pub(crate) enum Console {}

impl Console {
    pub(crate) fn takes_records(&self) -> bool {
        match *self {}
    }

    pub(crate) fn resize(&self, _: Size) {
        match *self {}
    }

    pub(crate) fn close(&self) {
        match *self {}
    }
}

/// Never made here.
pub(crate) enum Process {}

impl Process {
    pub(crate) fn wait(&self) -> Option<u32> {
        match *self {}
    }

    pub(crate) fn stop(&self) {
        match *self {}
    }
}

pub(crate) struct Ends {
    pub(crate) input: File,
    pub(crate) output: File,
}

pub(crate) fn start(_: &Start) -> io::Result<Started> {
    Err(io::ErrorKind::Unsupported.into())
}
