// Copyright (C) 2026 gogogo453
// SPDX-License-Identifier: AGPL-3.0-only

//! The terminal's questions, over the whole window: before several lines are pasted, and before a
//! running command is cut off.

use gpui::{
    AnyElement, App, ClickEvent, Context, FocusHandle, KeyDownEvent, MouseDownEvent, SharedString,
    Window, anchored, deferred, point, prelude::*, px,
};

use crate::components::{Button, Dialog, DialogButtons, DialogWidth};

/// The keyboard's places in an open question.
pub(crate) struct Question {
    scope: FocusHandle,
    yes: FocusHandle,
    no: FocusHandle,
}

/// What a question says.
pub(crate) struct Said {
    pub(crate) id: &'static str,
    pub(crate) title: SharedString,
    pub(crate) note: SharedString,
    pub(crate) yes: SharedString,
    /// Yes loses something: shown so.
    pub(crate) danger: bool,
}

impl Question {
    pub(crate) fn new(cx: &App) -> Self {
        let button = || cx.focus_handle().tab_stop(true);
        Self {
            scope: cx.focus_handle(),
            yes: button(),
            no: button(),
        }
    }

    /// Gives the keyboard to the button for yes.
    pub(crate) fn take_keyboard(&self, window: &mut Window, cx: &mut App) {
        window.focus(&self.yes, cx);
    }

    /// The dialog, with `content` under its note. `answer` gets whether it was yes.
    pub(crate) fn dialog<V: 'static>(
        &self,
        said: Said,
        content: Option<AnyElement>,
        answer: fn(&mut V, bool, &mut Window, &mut Context<V>),
        window: &Window,
        cx: &mut Context<V>,
    ) -> AnyElement {
        let buttons = DialogButtons::new(
            Button::new("terminal-no", t!("confirm.cancel"))
                .track_focus(&self.no)
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    answer(this, false, window, cx);
                })),
            Button::new("terminal-yes", said.yes)
                .track_focus(&self.yes)
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    answer(this, true, window, cx);
                })),
        )
        .danger(said.danger);
        let dialog = Dialog::new(said.id, said.title)
            .alert(said.danger)
            .message(said.note)
            .width(DialogWidth::Form)
            .viewport(window.viewport_size())
            .focus_scope(&self.scope)
            .on_key_down(cx.listener(move |this, e: &KeyDownEvent, window, cx| {
                if e.keystroke.key == "escape" {
                    cx.stop_propagation();
                    answer(this, false, window, cx);
                }
            }))
            .on_dismiss(cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                answer(this, false, window, cx);
            }))
            .children(content)
            .buttons(buttons);
        deferred(anchored().position(point(px(0.), px(0.))).child(dialog))
            .with_priority(2)
            .into_any_element()
    }
}
