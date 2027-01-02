// Copyright (C) 2026 gogogo453
// SPDX-License-Identifier: AGPL-3.0-only

//! Settings › Integration › "Terminal": the built-in terminal (`crate::terminal`): whether Arke
//! follows its folder, and its font. And the terminal's line in Settings › About.

use std::borrow::Cow;
use std::rc::Rc;

use gpui::{AnyElement, Context, SharedString, div, prelude::*};

use super::registry::{Value, on_off};
use super::rows::{OptionFont, card, choice_with, readable, set};
use super::{Page, SettingsPanel};
use crate::assets::Icon;
use crate::components::Switch;
use crate::theme;

pub(super) const FOLLOW: Value = Value {
    differs: |s, d| s.terminal.follow != d.terminal.follow,
    copy: |to, from| to.terminal.follow = from.terminal.follow,
    words: |s| on_off(s.terminal.follow),
    report: |s| Some(super::registry::said(s.terminal.follow)),
};

pub(super) const FONT: Value = Value {
    differs: |s, d| s.terminal.font != d.terminal.font,
    copy: |to, from| to.terminal.font.clone_from(&from.terminal.font),
    words: |s| {
        if s.terminal.font.is_empty() {
            t!("settings.font_default")
        } else {
            Cow::Owned(s.terminal.font.clone())
        }
    },
    report: |_| None,
};

/// For About: whose console the terminal uses and the version this build has inside. Nothing in a
/// build without one.
pub(super) fn about_console() -> Option<AnyElement> {
    let version = arke_terminal::console_version()?;
    let line = div()
        .debug_selector(|| "about-console".to_owned())
        .max_w_full()
        .text_size(theme::fs_13())
        .text_color(theme::text_muted())
        .child(readable(
            t!("terminal.about_console", version = version).into_owned(),
        ));
    Some(line.into_any_element())
}

pub(super) fn follow(p: &Page<'_>, _: &mut Context<SettingsPanel>) -> AnyElement {
    let switch = Switch::new("terminal-follow", p.s.terminal.follow)
        .key_stop()
        .on_toggle(|on, _, cx| set(cx, |s| s.terminal.follow = on));
    card(
        Icon::Link,
        t!("terminal.follow"),
        Some(t!("terminal.follow_note")),
        switch.into_any_element(),
    )
}

/// The font, each of the installed ones drawn in itself, with the default first.
pub(super) fn font(p: &Page<'_>, _: &mut Context<SettingsPanel>) -> AnyElement {
    let chosen = &p.s.terminal.font;
    let mut names: Vec<SharedString> = p.panel.fonts.as_ref().clone();
    // Still being listed, or removed: its name is shown all the same.
    if !chosen.is_empty() && !names.iter().any(|name| name.as_ref() == chosen) {
        names.push(chosen.clone().into());
    }
    let mut options: Vec<(usize, Cow<'static, str>)> = vec![(0, t!("settings.font_default"))];
    options.extend((names.iter().enumerate()).map(|(ix, name)| (ix + 1, name.to_string().into())));
    let current = (names.iter().position(|name| name.as_ref() == chosen)).map_or(0, |ix| ix + 1);
    let names = Rc::new(names);
    let font_of: OptionFont = {
        let names = Rc::clone(&names);
        Rc::new(move |ix: usize| match ix.checked_sub(1) {
            None => Some(theme::mono_font()),
            Some(ix) => names.get(ix).cloned(),
        })
    };
    let pick = move |ix: usize, cx: &mut gpui::App| {
        let name = ix.checked_sub(1).and_then(|ix| names.get(ix));
        let name = name.map_or_default(ToString::to_string);
        set(cx, move |s| s.terminal.font = name);
    };
    card(
        Icon::Font,
        t!("terminal.font"),
        Some(t!("terminal.font_note")),
        choice_with(
            "terminal-font",
            &options,
            current,
            pick,
            Some(font_of),
            p.ui,
        ),
    )
}
