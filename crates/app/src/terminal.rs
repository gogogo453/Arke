// Copyright (C) 2026 gogogo453
// SPDX-License-Identifier: AGPL-3.0-only

//! The built-in terminal (docs/terminal.md): the panel under the content that shows a PowerShell,
//! one in each window. The shell itself, its screen and the keys it understands are the crate
//! `arke-terminal`; where the panel goes in the window, and what it has to do with the window's
//! folders, is `workspace/terminal_panel.rs`.

mod drop;
mod grid;
mod panel;
mod question;
mod start;

use gpui::{App, actions};
use serde::{Deserialize, Serialize};

use crate::settings::SettingsStore;

pub(crate) use drop::decide as decide_drop;
pub(crate) use panel::{Panel, PanelEvent, reaches};
pub(crate) use question::{Question, Said};
#[cfg(test)]
pub(crate) use start::TestShell;

actions!(
    terminal,
    [
        /// Opens the terminal, gives it the keyboard, or closes it when it has that.
        ToggleTerminal,
        /// Takes the terminal to the folder shown.
        TerminalGoHere,
        /// Inserts the paths of the selected items into the terminal.
        TerminalInsertSelected
    ]
);

/// What is kept of the terminal in the settings file, all under one key.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct TerminalSettings {
    /// It was open when last opened or closed.
    pub(crate) open: bool,
    /// The panel's height at 100% scale; 0 for the default.
    pub(crate) height: f32,
    /// The active pane goes where the terminal goes.
    pub(crate) follow: bool,
    /// The font; empty for the default.
    pub(crate) font: String,
}

impl Default for TerminalSettings {
    fn default() -> Self {
        Self {
            open: false,
            height: 0.,
            follow: true,
            font: String::new(),
        }
    }
}

impl TerminalSettings {
    /// As they are now.
    pub(crate) fn now(cx: &App) -> Self {
        SettingsStore::try_global(cx)
            .map_or_default(|store| store.read(cx).settings.terminal.clone())
    }

    /// How high the panel is at 100% scale.
    pub(crate) fn height(&self) -> f32 {
        const DEFAULT: f32 = 260.;
        if self.height.is_finite() && self.height > 0. {
            self.height
        } else {
            DEFAULT
        }
    }
}
