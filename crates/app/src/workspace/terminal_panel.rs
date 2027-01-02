// Copyright (C) 2026 gogogo453
// SPDX-License-Identifier: AGPL-3.0-only

//! The built-in terminal in the window (`crate::terminal`): where its panel is, which keys the
//! window keeps while it has the keyboard, and how the folders of the two go together: a button
//! takes the terminal to the folder shown, and the active pane follows the terminal. Files dropped
//! on the panel, and the selected ones on command, have their paths inserted there.

use std::path::PathBuf;

use gpui::{
    AnyElement, App, Context, Entity, Focusable as _, InteractiveElement, KeystrokeEvent,
    MouseDownEvent, MouseMoveEvent, Pixels, Subscription, Window, div, prelude::*,
};

use super::Workspace;
use crate::explorer::drop_policy::Target as DropTarget;
use crate::explorer::{Added, DropPlace, TakesDrops as _};
use crate::settings::SettingsStore;
use crate::splitter::{DragEnd, Splitter};
use crate::terminal::{
    Panel, PanelEvent, Question, Said, TerminalGoHere, TerminalInsertSelected, TerminalSettings,
    ToggleTerminal, reaches,
};
use crate::theme;

/// The window's commands that keep their keys while the terminal has the keyboard.
const KEPT: &[&str] = &[
    "toggle_terminal",
    "terminal_go_here",
    "terminal_insert_selected",
    "command_palette",
    "next_tab",
    "prev_tab",
];

/// Where the window was as a command started: the tab, its side and the folder there.
type Place = (u64, usize, Option<PathBuf>);

/// What the user wants to close while the terminal runs a command.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Leaving {
    Window,
    Arke,
}

/// The window's terminal.
pub(super) struct Slot {
    /// Made when first opened.
    panel: Option<(Entity<Panel>, Subscription)>,
    open: bool,
    /// The panel's height at 100% scale while its edge is dragged, and where it was taken.
    drag: Option<(f32, Pixels, f32)>,
    /// Where the window was as the running command started.
    ran: Option<Place>,
    /// What is asked while a command runs.
    leaving: Option<(Leaving, Question)>,
    /// Until the settings are read.
    settings: Option<Subscription>,
    _keys: Subscription,
}

impl Slot {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Workspace>) -> Self {
        let this_window = window.window_handle();
        let weak = cx.entity().downgrade();
        let keys = cx.intercept_keystrokes(move |event, window, cx| {
            if window.window_handle() != this_window {
                return;
            }
            let taken = weak.update(cx, |this, cx| this.terminal_key(event, window, cx));
            if taken.unwrap_or_default() {
                cx.stop_propagation();
            }
        });
        // The title bar's button, Alt+F4 and the taskbar.
        window.on_window_should_close(cx, |window, cx| {
            workspace_of(window).is_none_or(|this| {
                this.update(cx, |this, cx| {
                    !this.asks_before(Leaving::Window, window, cx)
                })
            })
        });
        // A terminal left open comes back with the window.
        let store = SettingsStore::global(cx);
        let settings = if store.read(cx).loaded {
            cx.defer_in(window, Workspace::restore_terminal);
            None
        } else {
            Some(cx.observe_in(&store, window, |this, store, window, cx| {
                if store.read(cx).loaded && this.terminal.settings.take().is_some() {
                    this.restore_terminal(window, cx);
                }
            }))
        };
        Self {
            panel: None,
            open: false,
            drag: None,
            ran: None,
            leaving: None,
            settings,
            _keys: keys,
        }
    }
}

fn keep(cx: &mut App, change: impl FnOnce(&mut TerminalSettings)) {
    SettingsStore::global(cx).update(cx, |s, cx| s.update(|st| change(&mut st.terminal), cx));
}

fn workspace_of(window: &Window) -> Option<Entity<Workspace>> {
    window.root::<Workspace>().flatten()
}

/// Closes a window, after a question while its terminal runs a command.
pub(crate) fn close_window(window: &mut Window, cx: &mut App) {
    match workspace_of(window) {
        Some(workspace) => workspace.update(cx, |this, cx| this.close_window(window, cx)),
        None => window.remove_window(),
    }
}

/// Asks before Arke quits while a terminal runs a command, in that terminal's window; `false` when
/// none does. Not from inside a window's update: that window couldn't be asked.
pub(crate) fn asks_before_quitting(cx: &mut App) -> bool {
    cx.windows().into_iter().any(|window| {
        let Some(window) = window.downcast::<Workspace>() else {
            return false;
        };
        let asked = window.update(cx, |this, window, cx| {
            let asked = this.asks_before(Leaving::Arke, window, cx);
            if asked {
                crate::app_windows::bring_to_front(window, None);
            }
            asked
        });
        asked.unwrap_or_default()
    })
}

impl Workspace {
    /// The terminal's commands, on the window's root.
    pub(super) fn with_terminal_actions<E: InteractiveElement>(
        root: E,
        cx: &mut Context<Self>,
    ) -> E {
        root.on_action(cx.listener(|this, _: &ToggleTerminal, window, cx| {
            this.toggle_terminal(window, cx);
        }))
        .on_action(cx.listener(|this, _: &TerminalGoHere, window, cx| {
            this.terminal_go_here(window, cx);
        }))
        .on_action(cx.listener(|this, _: &TerminalInsertSelected, window, cx| {
            this.insert_selected(window, cx);
        }))
    }

    /// `content` with the terminal under it, or as it is while that is closed.
    pub(super) fn over_terminal(
        &self,
        content: AnyElement,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let content = match &self.terminal.leaving {
            Some((leaving, question)) => {
                let dialog = Self::leaving_question(*leaving, question, window, cx);
                let filled = div().flex().flex_1().min_w_0().h_full();
                filled.child(content).child(dialog).into_any_element()
            }
            None => content,
        };
        let Some((panel, _)) = self.terminal.panel.as_ref().filter(|_| self.terminal.open) else {
            return content;
        };
        let here = self.terminal_folder(cx);
        panel.update(cx, |panel, cx| panel.set_here(here, cx));
        let base = self
            .terminal
            .drag
            .map_or_else(|| TerminalSettings::now(cx).height(), |drag| drag.2);
        let gap = theme::paper_gap();
        // Taken hold of in the gap between the two papers.
        let hit = div()
            .absolute()
            .left_0()
            .right(gap)
            .top(-gap / 2. - theme::s_4())
            .h(theme::s_8())
            .flex()
            .items_center()
            .justify_center();
        let line = div()
            .w(theme::s_32() + theme::s_8())
            .h(theme::scaled_px(3.))
            .rounded(theme::R_FULL);
        let edge = Splitter::new("terminal-edge", gpui::CursorStyle::ResizeRow)
            .round(true)
            .dragging(self.terminal.drag.is_some())
            .on_start(cx.listener(|this, e: &MouseDownEvent, window, cx| {
                let drawn = Self::terminal_height(TerminalSettings::now(cx).height(), window);
                let base = f32::from(drawn) * 100. / theme::scale_pct() as f32;
                this.terminal.drag = Some((base, e.position.y, base));
                cx.notify();
            }))
            .on_double_click(cx.listener(|_, _: &MouseDownEvent, _, cx| {
                keep(cx, |st| st.height = 0.);
            }))
            .on_drag(cx.listener(|this, e: &MouseMoveEvent, window, cx| {
                if let Some((from, y, to)) = &mut this.terminal.drag {
                    let moved = f32::from(*y - e.position.y) * 100. / theme::scale_pct() as f32;
                    let drawn = Self::terminal_height(*from + moved, window);
                    *to = f32::from(drawn) * 100. / theme::scale_pct() as f32;
                    cx.notify();
                }
            }))
            .on_end(cx.listener(|this, _: &DragEnd, _, cx| {
                if let Some((from, _, to)) = this.terminal.drag.take() {
                    if (from - to).abs() > f32::EPSILON {
                        keep(cx, |st| st.height = to);
                    }
                    cx.notify();
                }
            }))
            .render(hit, line);
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .h_full()
            .child(div().flex().flex_1().min_h_0().min_w_0().child(content))
            .child(
                div()
                    .relative()
                    .flex_none()
                    .h(Self::terminal_height(base, window))
                    .pr(gap)
                    .pb(gap)
                    .child(
                        div()
                            .size_full()
                            .overflow_hidden()
                            .rounded(theme::r_paper())
                            .bg(theme::paper())
                            .child(
                                div()
                                    .size_full()
                                    .drop_target(Self::terminal_drop_place(cx))
                                    .child(panel.clone()),
                            ),
                    )
                    .child(edge),
            )
            .into_any_element()
    }

    /// How high the panel is drawn for the height `base` at 100% scale: a few rows at least, and
    /// most of the window stays the content's.
    fn terminal_height(base: f32, window: &Window) -> Pixels {
        let least = theme::scaled_px(112.);
        let most = (window.viewport_size().height - theme::scaled_px(220.)).max(least);
        theme::scaled_px(base).clamp(least, most)
    }

    /// The folder shown, if it is one the terminal can go to.
    fn terminal_folder(&self, cx: &App) -> Option<PathBuf> {
        if self.active_shows_page() {
            return None;
        }
        let view = self.active_view().read(cx);
        let folder = view.display_path().filter(|folder| reaches(folder))?;
        Some(folder.to_path_buf())
    }

    /// Opens the terminal with the keyboard in it, gives it the keyboard, or closes it when it has
    /// that.
    fn toggle_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.terminal_focused(window, cx) {
            self.close_terminal(window, cx);
        } else {
            let panel = self.open_terminal_panel(window, cx);
            window.focus(&panel.focus_handle(cx), cx);
        }
    }

    fn terminal_go_here(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let here = self.terminal_folder(cx);
        let panel = self.open_terminal_panel(window, cx);
        panel.update(cx, |panel, cx| {
            panel.set_here(here, cx);
            panel.go_here(cx);
        });
        window.focus(&panel.focus_handle(cx), cx);
    }

    /// The panel as a place that takes file drags: it gets their paths, and the files stay.
    fn terminal_drop_place(cx: &Context<Self>) -> DropPlace {
        let this = cx.weak_entity();
        DropPlace::new(DropTarget::Terminal, Self::tab_target(&this))
            .key("terminal")
            .on_add(move |added, window, cx| {
                let Added::Paths(paths) = added else {
                    return;
                };
                let _ = this.update(cx, |this, cx| this.insert_paths(&paths, window, cx));
                // The program the files came from is still in front: typing goes on here.
                if !window.is_window_active() {
                    crate::app_windows::bring_to_front(window, None);
                }
            })
    }

    /// Inserts the paths of what is selected in the active pane. A page over it has nothing to
    /// select.
    fn insert_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = if self.active_shows_page() {
            Vec::new()
        } else {
            self.active_view().read(cx).selected_paths(usize::MAX)
        };
        self.insert_paths(&paths, window, cx);
    }

    /// Inserts `paths` into the terminal, which opens for it, and gives it the keyboard. When none
    /// can be inserted the panel says why and the keyboard stays.
    fn insert_paths(&mut self, paths: &[PathBuf], window: &mut Window, cx: &mut Context<Self>) {
        let panel = self.open_terminal_panel(window, cx);
        if panel.update(cx, |panel, cx| panel.insert_paths(paths, cx)) {
            window.focus(&panel.focus_handle(cx), cx);
        }
    }

    /// Whether the keyboard is in the terminal's screen.
    fn terminal_focused(&self, window: &Window, cx: &App) -> bool {
        self.terminal.open
            && (self.terminal.panel.as_ref())
                .is_some_and(|(panel, _)| panel.focus_handle(cx).is_focused(window))
    }

    fn open_terminal_panel(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<Panel> {
        let panel = if let Some((panel, _)) = &self.terminal.panel {
            panel.clone()
        } else {
            let panel = cx.new(|cx| Panel::new(window, cx));
            let events = cx.subscribe_in(&panel, window, Self::on_terminal);
            self.terminal.panel = Some((panel.clone(), events));
            panel
        };
        if !self.terminal.open {
            self.terminal.open = true;
            panel.update(cx, |panel, cx| panel.show(true, cx));
            if !TerminalSettings::now(cx).open {
                keep(cx, |st| st.open = true);
            }
            cx.notify();
        }
        panel
    }

    /// Hides the panel; the shell goes on. The keyboard goes back to the content if the panel had
    /// it.
    fn close_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.terminal.open {
            return;
        }
        self.terminal.open = false;
        self.terminal.drag = None;
        if let Some((panel, _)) = &self.terminal.panel {
            let had = panel.focus_handle(cx).contains_focused(window, cx);
            panel.update(cx, |panel, cx| panel.show(false, cx));
            if had {
                self.focus_active(window, cx);
            }
        }
        keep(cx, |st| st.open = false);
        cx.notify();
    }

    /// Opens the terminal in the first window when it was open last.
    /// The keyboard stays where it is.
    fn restore_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let windows = cx.windows();
        let first = (windows.iter())
            .filter(|window| window.downcast::<Self>().is_some())
            .count()
            == 1;
        if first && TerminalSettings::now(cx).open {
            self.open_terminal_panel(window, cx);
        }
    }

    /// A key pressed in the window; `true` when it was the terminal's.
    fn terminal_key(
        &mut self,
        event: &KeystrokeEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let stroke = &event.keystroke;
        // Shortcuts are written for a US keyboard, and this one is next to its 1: on a layout with
        // a letter there, the key opens and closes the terminal all the same. So does the one that
        // inserts the selection's paths.
        if let Some(us) = arke_terminal::us_key(&stroke.key) {
            let mut same = stroke.clone();
            us.clone_into(&mut same.key);
            if Self::runs(&["toggle_terminal"], &same, cx) {
                self.toggle_terminal(window, cx);
                return true;
            }
            if Self::runs(&["terminal_insert_selected"], &same, cx) {
                self.insert_selected(window, cx);
                return true;
            }
        }
        if self.edit.is_some()
            || self.terminal.leaving.is_some()
            || !self.terminal_focused(window, cx)
            || Self::runs(KEPT, stroke, cx)
        {
            return false;
        }
        let Some((panel, _)) = &self.terminal.panel else {
            return false;
        };
        panel.update(cx, |panel, cx| panel.press(stroke, cx))
    }

    /// Whether `stroke` is a key of one of the commands `ids` now.
    fn runs(ids: &[&str], stroke: &gpui::Keystroke, cx: &App) -> bool {
        let Some(chord) = crate::commands::chord_of(stroke) else {
            return false;
        };
        let Some(store) = SettingsStore::try_global(cx) else {
            return false;
        };
        let changed = &store.read(cx).settings.shortcuts;
        ids.iter()
            .filter_map(|id| crate::commands::find(id))
            .any(|command| {
                (crate::commands::keys_of(command, changed).iter())
                    .any(|key| crate::commands::canonical(key).as_deref() == Some(&*chord))
            })
    }

    fn on_terminal(
        &mut self,
        panel: &Entity<Panel>,
        event: &PanelEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            PanelEvent::Ran => self.terminal.ran = Some(self.terminal_place(cx)),
            PanelEvent::Went(folder) => {
                let ran = self.terminal.ran.take();
                // The user went elsewhere while the command ran: they stay there.
                let moved = ran.is_some_and(|place| place != self.terminal_place(cx));
                if !moved && TerminalSettings::now(cx).follow {
                    self.follow_terminal(panel, folder.clone(), window, cx);
                }
            }
            PanelEvent::Ended | PanelEvent::Close => self.close_terminal(window, cx),
            PanelEvent::GoHere => self.terminal_go_here(window, cx),
            PanelEvent::InsertSelected => self.insert_selected(window, cx),
            PanelEvent::Elsewhere => {
                let view = self.active_view().clone();
                view.update(cx, |view, _| view.open_terminal(&[]));
            }
        }
    }

    // --- Closing ---

    /// Whether the terminal runs a command, which closing the window ends.
    pub(crate) fn terminal_busy(&self, cx: &App) -> bool {
        (self.terminal.panel.as_ref()).is_some_and(|(panel, _)| panel.read(cx).busy())
    }

    /// Asks before a running command is cut off; `false` when there is none.
    fn asks_before(
        &mut self,
        leaving: Leaving,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.terminal_busy(cx) {
            return false;
        }
        let question = Question::new(cx);
        question.take_keyboard(window, cx);
        self.terminal.leaving = Some((leaving, question));
        cx.notify();
        true
    }

    /// Closes the window, after a question while the terminal runs a command.
    pub(super) fn close_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.asks_before(Leaving::Window, window, cx) {
            window.remove_window();
        }
    }

    /// The window's only tab goes to another window. While the terminal runs a command the window
    /// stays, on Home, and asks; `false` when it can close.
    pub(super) fn stays_without_tab(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.terminal_busy(cx) {
            return false;
        }
        self.open_home_fresh(true, true, window, cx);
        self.asks_before(Leaving::Window, window, cx)
    }

    fn leaving_question(
        leaving: Leaving,
        question: &Question,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (note, yes) = match leaving {
            Leaving::Window => (t!("terminal.busy_note"), t!("terminal.busy_close")),
            Leaving::Arke => (t!("terminal.busy_quit_note"), t!("terminal.busy_quit")),
        };
        let said = Said {
            id: "terminal-busy",
            title: t!("terminal.busy_title").into(),
            note: note.into(),
            yes: yes.into(),
            danger: true,
        };
        question.dialog(said, None, Self::leave, window, cx)
    }

    fn leave(&mut self, yes: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some((leaving, _)) = self.terminal.leaving.take() else {
            return;
        };
        self.focus_active(window, cx);
        match leaving {
            _ if !yes => {}
            Leaving::Window => window.remove_window(),
            Leaving::Arke => crate::quit::quit_asked(crate::quit::QuitReason::User, cx),
        }
        cx.notify();
    }

    fn terminal_place(&self, cx: &App) -> Place {
        let tab = &self.tabs[self.active];
        let folder = tab.view().read(cx).display_path();
        (
            tab.id,
            tab.active_pane,
            folder.map(std::path::Path::to_path_buf),
        )
    }

    /// Takes the active pane to the folder the terminal went to. The keyboard stays where it is.
    fn follow_terminal(
        &mut self,
        panel: &Entity<Panel>,
        folder: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let there = !self.active_shows_page()
            && (self.active_view().read(cx).display_path())
                .is_some_and(|here| crate::explorer::same_folder(here, &folder));
        if there {
            return;
        }
        let had = panel.focus_handle(cx).is_focused(window);
        self.navigate_active(folder, window, cx);
        if had {
            window.focus(&panel.focus_handle(cx), cx);
        }
    }
}
