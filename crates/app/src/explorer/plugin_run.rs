// Copyright (C) 2026 gogogo453
// SPDX-License-Identifier: AGPL-3.0-only

//! A plugin's command (`plugins.rs`) run from a pane, and what its answers do there. The command
//! may take minutes, so the pane may be somewhere else by the time it answers: a folder to open
//! then opens in a new tab, and items to select are only selected where the command was run.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui::Context;

use super::{AppEvent, Explorer, ExplorerEvent, NavKind, same_folder, spawn_thread};
use crate::plugins::{Call, Reply};

/// Something a plugin asked the pane to show.
pub(crate) struct Asked {
    /// The folder the pane was on as the command was run.
    from: Option<PathBuf>,
    /// The folder to show.
    folder: PathBuf,
    select: Vec<Arc<str>>,
    /// Go to the folder; else only select, if it is shown.
    open: bool,
}

impl Explorer {
    /// Runs `call`, the command `name`, on `items` in the folder `dir`.
    pub(super) fn run_plugin(&self, call: Call, name: String, items: Vec<PathBuf>, dir: PathBuf) {
        let from = self.display_path().map(Path::to_path_buf);
        let tx = self.events_tx.clone();
        spawn_thread("plugin", move || {
            let ran = call.run(&items, &dir, |reply| {
                let asked = |folder, select, open| {
                    AppEvent::Plugin(Asked {
                        from: from.clone(),
                        folder,
                        select,
                        open,
                    })
                };
                // An error means the pane is gone; the plugin finishes what it does.
                let _ = tx.send(match reply {
                    Reply::Notice(text) => AppEvent::Notice(Ok(text)),
                    Reply::Error(text) => AppEvent::Notice(Err(format!("{name}: {text}"))),
                    Reply::Open { folder, select } => asked(folder, select, true),
                    Reply::Select(names) => asked(dir.clone(), names, false),
                });
            });
            if let Err(err) = ran {
                let error = err.to_string();
                let text = t!("owncmd.failed", name = name, error = error).into_owned();
                let _ = tx.send(AppEvent::Notice(Err(text)));
            }
        });
    }

    pub(super) fn handle_plugin(&mut self, asked: Asked, cx: &mut Context<Self>) {
        let Asked {
            from,
            folder,
            select,
            open,
        } = asked;
        let here = self.display_path();
        let on = |path: &Path| here.is_some_and(|here| same_folder(here, path));
        if on(&folder) {
            if select.is_empty() {
                return;
            }
            if self.pending.is_some() {
                self.select_in_folder(&folder, select, cx);
            } else {
                // Listed again: what the plugin just made may not be in the list yet.
                self.navigate_selecting_all(folder, NavKind::Refresh, select, cx);
            }
        } else if open && here == from.as_deref() {
            self.navigate_selecting_all(folder, NavKind::New, select, cx);
        } else if open {
            // The user went on meanwhile: what they look at now stays.
            cx.emit(ExplorerEvent::LockedNav {
                path: folder,
                select,
            });
        }
    }
}
