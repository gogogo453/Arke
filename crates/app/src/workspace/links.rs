// Copyright (C) 2026 Koimsurai
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.
// Changes: Copyright (C) 2026 gogogo453

//! Opening links in the browser, and the plain button the About and What's new pages use.
//!
//! These lived in `update_page.rs`, which is removed with the auto-update mechanism (see
//! `CLAUDE.md`).

use std::borrow::Cow;

use gpui::{AnyElement, App, ClickEvent, SharedString, Window, prelude::*};

use crate::a11y::A11yExt as _;
use crate::keynav::KeyStop as _;

/// Opens a URL in the default browser on a background thread. Tests record it instead
/// ([`opened_urls_for_test`]).
pub(crate) fn open_url(url: &str, cx: &mut App) {
    if url.is_empty() {
        return;
    }
    #[cfg(test)]
    cx.default_global::<OpenedUrls>().0.push(url.to_owned());
    #[cfg(all(not(test), windows))]
    {
        let _ = cx;
        let url = url.to_string();
        crate::explorer::spawn_thread("open-url", move || {
            let _ = std::process::Command::new("rundll32.exe")
                .args(["url.dll,FileProtocolHandler", &url])
                .spawn();
        });
    }
    // Elsewhere the platform's own way: on Linux the desktop portal's OpenURI, else xdg-open.
    #[cfg(all(not(test), not(windows)))]
    cx.open_url(url);
}

/// The URLs [`open_url`] was asked to open, in order (tests open no browser).
#[cfg(test)]
#[derive(Default)]
struct OpenedUrls(Vec<String>);

#[cfg(test)]
impl gpui::Global for OpenedUrls {}

#[cfg(test)]
/// What [`open_url`] recorded in a test.
pub(crate) fn opened_urls_for_test(cx: &App) -> Vec<String> {
    cx.try_global::<OpenedUrls>()
        .map_or_default(|o| o.0.clone())
}

/// A button with `label`: the accent one when `primary`.
pub(crate) fn button(
    id: &'static str,
    label: Cow<'static, str>,
    primary: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    use crate::components::{Button, ButtonVariant};
    let label = SharedString::from(label.into_owned());
    Button::new(id, label.clone())
        .variant(if primary {
            ButtonVariant::Primary
        } else {
            ButtonVariant::Standard
        })
        .into_div()
        .debug_selector(move || id.to_owned())
        .a11y_lazy(gpui::Role::Button, || label.to_string())
        .key_stop()
        .on_click(on_click)
        .into_any_element()
}
