// Copyright (C) 2026 gogogo453
// SPDX-License-Identifier: AGPL-3.0-only

//! Settings › Integration › "Plugins": what the plugins folder holds (`crate::plugins`), each with
//! its switch, and the folder itself. A plugin is off until it is turned on here.

use std::borrow::Cow;
use std::sync::Arc;

use gpui::{AnyElement, ClickEvent, Context, SharedString, Window, prelude::*};

use super::rows::{card, group_with, set, text_button, two_controls};
use super::{Page, SettingsPanel};
use crate::assets::Icon;
use crate::components::Switch;
use crate::plugins::{self, Plugin};
use crate::theme;

/// The card: the plugins, the folders that can't be used, and the plugins folder.
pub(super) fn draw(p: &Page<'_>, cx: &mut Context<SettingsPanel>) -> AnyElement {
    let found = plugins::found();
    let mut rows: Vec<AnyElement> = Vec::new();
    for plugin in &found.plugins {
        rows.push(card(
            Icon::Bolt,
            plugin.name.clone(),
            Some(Cow::Owned(about(plugin))),
            plugin_switch(plugin, p.s.plugin_on(&plugin.id)),
        ));
    }
    for (folder, why) in &found.broken {
        rows.push(card(
            Icon::Info,
            folder.clone(),
            Some(Cow::Owned(why.clone())),
            gpui::div().into_any_element(),
        ));
    }
    rows.push(folder_row(cx));
    group_with(Some(t!("plugins.title")), Some(t!("plugins.note")), rows)
}

/// The second line of a plugin: what it says of itself, else the commands it adds.
fn about(plugin: &Plugin) -> String {
    if plugin.description.is_empty() {
        let names: Vec<&str> = plugin.commands.iter().map(|c| c.name.as_str()).collect();
        names.join(", ")
    } else {
        plugin.description.clone()
    }
}

fn plugin_switch(plugin: &Plugin, on: bool) -> AnyElement {
    let id = plugin.id.clone();
    Switch::new(SharedString::from(format!("plugin-{id}")), on)
        .key_stop()
        .on_toggle(move |on, _, cx| set(cx, |s| s.turn_plugin(&id, on)))
        .into_any_element()
}

fn folder_row(cx: &mut Context<SettingsPanel>) -> AnyElement {
    let open = text_button(
        "plugins-open",
        t!("plugins.open"),
        cx.listener(|this, _: &ClickEvent, window, cx| this.open_plugins_folder(window, cx)),
    );
    let again = text_button(
        "plugins-refresh",
        t!("cmd.refresh"),
        |_: &ClickEvent, _, cx| plugins::load(cx),
    );
    card(
        Icon::Folder,
        t!("plugins.folder"),
        plugins::folder().map(|dir| Cow::Owned(dir.display().to_string())),
        two_controls(open, theme::s_8(), again),
    )
}

impl SettingsPanel {
    /// Opens the plugins folder in a new tab, made first when there is none yet.
    fn open_plugins_folder(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dir) = plugins::folder() else {
            return;
        };
        let shown = dir.clone();
        let made = crate::ask::on_thread("plugins-folder", move || {
            if let Err(err) = std::fs::create_dir_all(&dir) {
                log::warn!("the plugins folder can't be made: {err}");
            }
        });
        let workspace = self.workspace.clone();
        cx.spawn_in(window, async move |_, cx| {
            made.await;
            // Where it couldn't be made, the tab says what is wrong with it.
            let _ = workspace.update_in(cx, |workspace, window, cx| {
                workspace.api_open(shown, true, Vec::<Arc<str>>::new(), window, cx);
            });
        })
        .detach();
    }
}
