// Copyright (C) 2026 gogogo453
// SPDX-License-Identifier: AGPL-3.0-only

//! The panel: its bar, the screen under it, the keyboard, the mouse and the clipboard. What it
//! needs of the window it asks for with [`PanelEvent`]s.
//!
//! Keys that don't type text come from the window's interceptor ([`Panel::press`]); text comes as
//! to any text box, through the system's input (`EntityInputHandler`), or dead keys, `AltGr` and
//! input methods wouldn't work.

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use arke_terminal::{Button as Pressed, Event, Frame, Held, Mouse, Select, Spot, State, Terminal};
use gpui::{
    App, Bounds, ClickEvent, ClipboardItem, Context, ElementInputHandler, Entity,
    EntityInputHandler, EventEmitter, FocusHandle, Focusable, Keystroke, Modifiers, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, ScrollDelta, ScrollEvent,
    SharedString, Subscription, Task, UTF16Selection, Window, canvas, div, point, prelude::*, px,
};

use super::TerminalSettings;
use super::grid::{self, Look, Shown};
use super::question::{Question, Said};
use super::start::Start;
use crate::a11y::A11yExt as _;
use crate::assets::Icon;
use crate::components::icon_button::IconButtonSize;
use crate::components::{Button, ButtonVariant, IconButton, Toggle};
use crate::settings::SettingsStore;
use crate::theme;
use crate::workspace::tooltip;

/// How long the panel's size must stay before the shell is told of it: programs draw their whole
/// screen again each time.
const SETTLE: Duration = Duration::from_millis(80);

/// How long a note stays in the bar.
const NOTED: Duration = Duration::from_secs(8);

/// The most inserted at once, in UTF-16 units: as much as Windows lets a program be started with.
/// PSReadLine takes seconds over that, and the longer the slower.
const MOST_INSERTED: usize = 32_000;

/// What the panel asks of its window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum PanelEvent {
    /// The shell runs a command.
    Ran,
    /// The shell waits again, in another folder than last time.
    Went(PathBuf),
    /// The shell ended.
    Ended,
    /// "Go to this folder" was pressed.
    GoHere,
    /// "Insert the paths of the selection" was pressed.
    InsertSelected,
    /// The panel's close button was pressed.
    Close,
    /// The external terminal is wanted instead.
    Elsewhere,
}

/// The shell of the panel.
enum Shell {
    /// None: not started yet, or ended.
    Off,
    /// Being started.
    Starting,
    On(Terminal),
    /// It didn't start, or ended before it was there: why.
    Failed(String),
}

/// What a pressed mouse button is doing.
#[derive(Clone, Copy, PartialEq)]
enum Drag {
    /// Selecting text.
    Select,
    /// Moving the scroll bar's thumb, taken this far below its top.
    Thumb(Pixels),
    /// The program has the button.
    Program(Pressed),
}

/// Text that is pasted once the user agreed.
struct Ask {
    text: String,
    question: Question,
}

/// The terminal of a window.
pub(crate) struct Panel {
    focus: FocusHandle,
    shell: Shell,
    /// Counts the shells, so that what an old one still says is left out.
    run: u64,
    /// Starts the shell, then hears what it says.
    hearing: Option<Task<()>>,
    /// The size of the screen, and the one it gets once that settles.
    size: Option<arke_terminal::Size>,
    wanted: Option<arke_terminal::Size>,
    settle: Option<Task<()>>,
    look: Option<Look>,
    /// Where the screen was drawn last.
    bounds: Bounds<Pixels>,
    lifted: Pixels,
    frame: Option<Rc<Frame>>,
    cursor: Option<Bounds<Pixels>>,
    composed: Option<String>,
    drag: Option<Drag>,
    /// The cell the program was last told the pointer is in.
    pointer: Option<Spot>,
    /// Part of a line the wheel turned.
    turned: f32,
    title: SharedString,
    /// The folder of the last prompt, and the one the shell was just sent to.
    folder: Option<PathBuf>,
    sent: Option<PathBuf>,
    /// It said where it is at least once.
    prompted: bool,
    /// The folder a program can be taken to that the window shows.
    here: Option<PathBuf>,
    /// It is in the window.
    shown: bool,
    ask: Option<Ask>,
    /// Paths inserted before the shell was there: they wait for its first prompt.
    waiting: String,
    /// What the bar says for a moment instead of the title.
    note: Option<(SharedString, Task<()>)>,
    _focus: [Subscription; 2],
    _settings: Subscription,
}

impl EventEmitter<PanelEvent> for Panel {}

impl Focusable for Panel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Panel {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        let gained = cx.on_focus(&focus, window, |this, _, cx| this.focused(true, cx));
        let lost = cx.on_blur(&focus, window, |this, _, cx| this.focused(false, cx));
        let store = SettingsStore::global(cx);
        let settings = cx.observe(&store, |_, _, cx| cx.notify());
        Self {
            focus,
            shell: Shell::Off,
            run: 0,
            hearing: None,
            size: None,
            wanted: None,
            settle: None,
            look: None,
            bounds: Bounds::default(),
            lifted: px(0.),
            frame: None,
            cursor: None,
            composed: None,
            drag: None,
            pointer: None,
            turned: 0.,
            title: SharedString::default(),
            folder: None,
            sent: None,
            prompted: false,
            here: None,
            shown: false,
            ask: None,
            waiting: String::new(),
            note: None,
            _focus: [gained, lost],
            _settings: settings,
        }
    }

    fn settings(cx: &App) -> TerminalSettings {
        TerminalSettings::now(cx)
    }

    const fn terminal(&self) -> Option<&Terminal> {
        match &self.shell {
            Shell::On(terminal) => Some(terminal),
            Shell::Off | Shell::Starting | Shell::Failed(_) => None,
        }
    }

    /// Whether closing it now cuts a command off.
    pub(crate) fn busy(&self) -> bool {
        self.terminal().is_some_and(Terminal::busy)
    }

    /// Whether the shell can be taken to the folder shown.
    fn can_go(&self) -> bool {
        self.here.is_some() && self.terminal().is_some_and(Terminal::can_go)
    }

    /// The window shows it, or doesn't any more: then it isn't drawn, and the shell goes on.
    pub(crate) fn show(&mut self, shown: bool, cx: &mut Context<Self>) {
        self.shown = shown;
        self.drag = None;
        cx.notify();
    }

    /// The folder the window shows, if a program can be in it.
    pub(crate) fn set_here(&mut self, here: Option<PathBuf>, cx: &mut Context<Self>) {
        if self.here != here {
            self.here = here;
            cx.notify();
        }
    }

    /// Takes the shell to the folder shown, where one that isn't started yet starts.
    pub(crate) fn go_here(&mut self, cx: &mut Context<Self>) {
        let Some(here) = self.here.clone() else {
            return;
        };
        if self.terminal().is_some_and(|terminal| terminal.go(&here)) {
            self.sent = Some(here);
            cx.notify();
        }
    }

    fn focused(&mut self, focused: bool, cx: &mut Context<Self>) {
        self.composed = None;
        if let Some(terminal) = self.terminal() {
            terminal.focused(focused);
        }
        cx.notify();
    }

    // --- The shell ---

    fn start(&mut self, size: arke_terminal::Size, cx: &mut Context<Self>) {
        self.run += 1;
        let run = self.run;
        self.shell = Shell::Starting;
        self.size = Some(size);
        self.wanted = Some(size);
        self.frame = None;
        self.folder = None;
        self.sent = None;
        self.prompted = false;
        self.title = SharedString::default();
        let start = Start {
            folder: self.here.clone(),
            size,
            #[cfg(test)]
            test: cx
                .try_global::<super::TestShell>()
                .cloned()
                .expect("a test that opens the terminal says what shell it starts"),
        };
        let (say, hear) = flume::unbounded();
        let started = crate::ask::on_thread("terminal-start", move || {
            start.run(move |event| {
                let _ = say.send(event);
            })
        });
        self.hearing = Some(cx.spawn(async move |this, cx| {
            let started = started.await;
            let on = this.update(cx, |this, cx| {
                if this.run != run {
                    return false;
                }
                let on = matches!(started, Some(Ok(_)));
                this.shell = match started {
                    Some(Ok(terminal)) => Shell::On(terminal),
                    Some(Err(why)) => Shell::Failed(why),
                    None => Shell::Failed(t!("terminal.no_shell").into_owned()),
                };
                if !on {
                    this.waiting.clear();
                }
                // It may have got another size meanwhile.
                this.resize(cx);
                cx.notify();
                on
            });
            if !on.unwrap_or_default() {
                return;
            }
            while let Ok(event) = hear.recv_async().await {
                let goes_on = this.update(cx, |this, cx| this.run == run && this.hear(event, cx));
                if !goes_on.unwrap_or_default() {
                    return;
                }
            }
        }));
    }

    /// Takes in what the shell says; `false` once it ended.
    fn hear(&mut self, event: Event, cx: &mut Context<Self>) -> bool {
        match event {
            Event::Drawn => {
                // Hidden, the next word of it comes once the screen was asked for.
                if self.shown {
                    cx.notify();
                }
            }
            Event::Run => {
                cx.emit(PanelEvent::Ran);
                cx.notify();
            }
            Event::Prompt(folder) => {
                let sent = self.sent.take();
                let first = !std::mem::replace(&mut self.prompted, true);
                let waiting = std::mem::take(&mut self.waiting);
                if !waiting.is_empty() {
                    self.type_text(&waiting, cx);
                }
                if folder.is_some() && folder != self.folder {
                    self.folder.clone_from(&folder);
                    // The first one says where it started, and where it was sent Arke is or was.
                    if let Some(folder) = folder.filter(|_| !first)
                        && sent.as_ref() != Some(&folder)
                    {
                        cx.emit(PanelEvent::Went(folder));
                    }
                }
                cx.notify();
            }
            Event::Title(title) => {
                // A console program without a title of its own has its path for one.
                let path = Path::new(&title);
                let named = !(path.is_absolute() && path.extension().is_some_and(|e| e == "exe"));
                self.title = if named { title.into() } else { "".into() };
                cx.notify();
            }
            Event::Exited(code) => {
                self.frame = None;
                self.waiting.clear();
                if self.prompted {
                    self.shell = Shell::Off;
                    cx.emit(PanelEvent::Ended);
                } else {
                    // It never got as far as a prompt: closing the panel would hide why.
                    let code = code.map_or_else(|| "?".to_owned(), |code| code.to_string());
                    self.shell = Shell::Failed(t!("terminal.ended", code = code).into_owned());
                }
                cx.notify();
                return false;
            }
        }
        true
    }

    /// The screen was laid out with room for `size`: starts the shell, or tells it soon.
    fn fit(&mut self, size: arke_terminal::Size, cx: &mut Context<Self>) {
        if matches!(self.shell, Shell::Off) {
            self.start(size, cx);
            return;
        }
        if self.wanted == Some(size) {
            return;
        }
        self.wanted = Some(size);
        self.settle = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SETTLE).await;
            let _ = this.update(cx, Self::resize);
        }));
    }

    fn resize(&mut self, cx: &mut Context<Self>) {
        self.settle = None;
        if self.size == self.wanted {
            return;
        }
        if let (Some(terminal), Some(size)) = (self.terminal(), self.wanted) {
            terminal.resize(size);
            self.size = Some(size);
            cx.notify();
        }
    }

    // --- The keyboard ---

    /// Takes a key that isn't one of the window's, if it doesn't type text. `false` when it goes on
    /// as in any text box.
    pub(crate) fn press(&mut self, stroke: &Keystroke, cx: &mut Context<Self>) -> bool {
        // A question is open, or an input method has the keys.
        if self.ask.is_some() || self.composed.is_some() {
            return false;
        }
        let Modifiers {
            control,
            alt,
            shift,
            platform,
            ..
        } = stroke.modifiers;
        // Windows' own: its key, the window's menu, closing the window.
        if platform || stroke.is_modifier_key() || (alt && ["f4", "space"].contains(&&*stroke.key))
        {
            return false;
        }
        // AltGr types a character; Ctrl and Alt come with it.
        if control && alt && stroke.key_char.is_some() {
            return false;
        }
        let key = arke_terminal::us_key(&stroke.key).unwrap_or(&stroke.key);
        match (key, control, alt, shift) {
            ("c", true, false, true) | ("insert", true, false, false) => {
                self.copy(cx);
                return true;
            }
            ("c", true, false, false) if self.copy(cx) => return true,
            ("v", true, false, _) | ("insert", false, false, true) => {
                self.paste_clipboard(cx);
                return true;
            }
            ("pageup" | "pagedown", false, false, true) => {
                self.page(key == "pageup", cx);
                return true;
            }
            _ => {}
        }
        let held = Held {
            ctrl: control,
            alt,
            shift,
        };
        match self.terminal() {
            Some(terminal) => terminal.key(key, held),
            // Nothing to type into: no key does anything else here than it would.
            None => control || alt,
        }
    }

    fn page(&self, up: bool, cx: &mut Context<Self>) {
        if let (Some(terminal), Some(size)) = (self.terminal(), self.size) {
            let lines = i32::from(size.rows).max(2) - 1;
            terminal.scroll(if up { lines } else { -lines });
            cx.notify();
        }
    }

    // --- The clipboard ---

    /// Copies what is selected and ends the selection. `false` when nothing is.
    fn copy(&self, cx: &mut Context<Self>) -> bool {
        let Some(terminal) = self.terminal() else {
            return false;
        };
        let Some(text) = terminal.selected().filter(|text| !text.is_empty()) else {
            return false;
        };
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        terminal.clear_selection();
        cx.notify();
        true
    }

    /// Pastes the clipboard's text, after a question when it has several lines: each could run.
    fn paste_clipboard(&mut self, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            self.offer(text, cx);
        }
    }

    fn offer(&mut self, text: String, cx: &mut Context<Self>) {
        if text.is_empty() || self.terminal().is_none() {
            return;
        }
        // A line's end alone at the end runs something too.
        if text.contains(['\n', '\r']) {
            self.ask = Some(Ask {
                text,
                question: Question::new(cx),
            });
            cx.notify();
        } else {
            self.type_text(&text, cx);
        }
    }

    fn type_text(&self, text: &str, cx: &mut Context<Self>) {
        if let Some(terminal) = self.terminal() {
            terminal.paste(text);
            cx.notify();
        }
    }

    /// Inserts `paths` where a command is typed, each written for PowerShell, with a space after
    /// each. Never more than text: nothing here runs anything. `false` when nothing was inserted,
    /// which the bar then says with the reason.
    pub(crate) fn insert_paths(&mut self, paths: &[PathBuf], cx: &mut Context<Self>) -> bool {
        self.note = None;
        cx.notify();
        if paths.is_empty() {
            self.say(t!("terminal.none_selected"), cx);
            return false;
        }
        let mut text = String::new();
        let mut left_out = false;
        for path in paths {
            let written = (path
                .to_str()
                .filter(|_| reaches(path) && path.is_absolute()))
            .and_then(arke_terminal::path_argument);
            if let Some(written) = written {
                text.push_str(&written);
                text.push(' ');
            } else {
                left_out = true;
            }
        }
        if text.is_empty() {
            self.say(t!("terminal.no_path"), cx);
            return false;
        }
        if text.encode_utf16().count() > MOST_INSERTED {
            self.say(t!("terminal.too_many"), cx);
            return false;
        }
        match &self.shell {
            Shell::On(terminal) => match terminal.state() {
                State::Prompt => terminal.paste(&text),
                // A program that doesn't tell pasted text from keys could do anything with it.
                State::Running if terminal.takes_paste() => terminal.paste(&text),
                State::Running => {
                    self.say(t!("terminal.insert_busy"), cx);
                    return false;
                }
                State::Starting | State::Exited => self.waiting.push_str(&text),
            },
            Shell::Off | Shell::Starting => self.waiting.push_str(&text),
            // The panel says why.
            Shell::Failed(_) => return true,
        }
        if left_out {
            self.say(t!("terminal.left_out"), cx);
        }
        true
    }

    /// Shows `note` in the bar for a moment.
    fn say(&mut self, note: impl Into<SharedString>, cx: &mut Context<Self>) {
        let gone = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(NOTED).await;
            let _ = this.update(cx, |this, cx| {
                this.note = None;
                cx.notify();
            });
        });
        self.note = Some((note.into(), gone));
        cx.notify();
    }

    fn answer(&mut self, paste: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ask) = self.ask.take() else {
            return;
        };
        window.focus(&self.focus, cx);
        if paste {
            self.type_text(&ask.text, cx);
        }
        cx.notify();
    }

    // --- The mouse ---

    fn spot(&self, at: Point<Pixels>) -> (Spot, bool) {
        let origin = self.bounds.origin - point(px(0.), self.lifted);
        (self.look.as_ref()).map_or_default(|look| look.spot(at, origin))
    }

    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        let (spot, right) = self.spot(event.position);
        if event.button == MouseButton::Left
            && let Some(thumb) = self.thumb()
            && event.position.x >= self.bounds.right() - bar_width()
        {
            let from = if thumb.contains(&point(thumb.left(), event.position.y)) {
                event.position.y - thumb.top()
            } else {
                thumb.size.height / 2.
            };
            self.drag = Some(Drag::Thumb(from));
            self.drag_thumb(event.position.y, from, cx);
            return;
        }
        let Some(terminal) = self.terminal() else {
            return;
        };
        let held = held(event.modifiers);
        let button = match event.button {
            MouseButton::Left => Pressed::Left,
            MouseButton::Middle => Pressed::Middle,
            MouseButton::Right => Pressed::Right,
            MouseButton::Navigate(_) => return,
        };
        // Shift selects also where a program has the mouse.
        if !held.shift && terminal.mouse(Mouse::Down(button), spot, held) {
            self.drag = Some(Drag::Program(button));
            self.pointer = Some(spot);
            return;
        }
        match button {
            Pressed::Left => {
                let what = match event.click_count {
                    0 | 1 => Select::Characters,
                    2 => Select::Word,
                    _ => Select::Line,
                };
                terminal.select(what, spot, right);
                self.drag = Some(Drag::Select);
                cx.notify();
            }
            // As in the console: copies what is selected, else pastes.
            Pressed::Right => {
                if !self.copy(cx) {
                    self.paste_clipboard(cx);
                }
            }
            Pressed::Middle => {}
        }
    }

    fn mouse_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let (spot, right) = self.spot(event.position);
        match self.drag {
            Some(Drag::Thumb(from)) => self.drag_thumb(event.position.y, from, cx),
            Some(Drag::Select) => {
                let Some(terminal) = self.terminal() else {
                    return;
                };
                // Past an edge the history moves along.
                if event.position.y < self.bounds.top() {
                    terminal.scroll(1);
                } else if event.position.y > self.bounds.bottom() {
                    terminal.scroll(-1);
                }
                terminal.select_to(spot, right);
                cx.notify();
            }
            program => {
                let button = match program {
                    Some(Drag::Program(button)) => Some(button),
                    _ => None,
                };
                let inside = button.is_some() || self.bounds.contains(&event.position);
                if inside && self.pointer.replace(spot) != Some(spot) {
                    let held = held(event.modifiers);
                    if let Some(terminal) = self.terminal().filter(|_| !held.shift) {
                        terminal.mouse(Mouse::Move(button), spot, held);
                    }
                }
            }
        }
    }

    fn mouse_up(&mut self, event: &MouseUpEvent, cx: &mut Context<Self>) {
        if let Some(Drag::Program(button)) = self.drag.take()
            && let Some(terminal) = self.terminal()
        {
            let (spot, _) = self.spot(event.position);
            terminal.mouse(Mouse::Up(button), spot, held(event.modifiers));
        }
        cx.notify();
    }

    fn wheel(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        let Some(line) = self.look.as_ref().map(|look| look.cell.height) else {
            return;
        };
        let lines = match event.delta {
            ScrollDelta::Lines(lines) => lines.y,
            ScrollDelta::Pixels(delta) => delta.y / line,
        };
        if lines == 0. {
            return;
        }
        // A turn the other way starts anew.
        if self.turned * lines < 0. {
            self.turned = 0.;
        }
        self.turned += lines.clamp(-1000., 1000.);
        let whole = self.turned.trunc();
        self.turned -= whole;
        let (spot, _) = self.spot(event.position);
        if whole != 0.
            && let Some(terminal) = self.terminal()
        {
            terminal.wheel(whole as i32, spot, held(event.modifiers));
            cx.notify();
        }
        cx.stop_propagation();
    }

    // --- The scroll bar ---

    /// Where the scroll bar's thumb is; `None` when everything is in view.
    fn thumb(&self) -> Option<Bounds<Pixels>> {
        let frame = self.frame.as_ref().filter(|frame| frame.history > 0)?;
        let rows = frame.rows().count() as f32;
        let all = rows + frame.history as f32;
        let room = self.bounds.size.height;
        let height = (room * (rows / all)).max(theme::scaled_px(24.)).min(room);
        let down = (frame.history - frame.scrolled.min(frame.history)) as f32;
        let top = (room - height) * (down / frame.history as f32);
        let width = theme::scaled_px(4.);
        let corner = self.bounds.top_right() + point(-width - theme::s_2(), top);
        Some(Bounds::new(corner, gpui::size(width, height)))
    }

    fn drag_thumb(&self, y: Pixels, from: Pixels, cx: &mut Context<Self>) {
        let (Some(thumb), Some(frame)) = (self.thumb(), self.frame.as_ref()) else {
            return;
        };
        let room = self.bounds.size.height - thumb.size.height;
        if room <= px(0.) {
            return;
        }
        let down = ((y - from - self.bounds.top()) / room).clamp(0., 1.);
        let scrolled = (frame.history as f32 * (1. - down)).round() as i32;
        let now = i32::try_from(frame.scrolled).unwrap_or(i32::MAX);
        if let Some(terminal) = self.terminal().filter(|_| scrolled != now) {
            terminal.scroll(scrolled - now);
            cx.notify();
        }
    }

    // --- Drawing ---

    /// The bar over the screen: what runs, and the panel's buttons.
    fn bar(&self, cx: &mut Context<Self>) -> gpui::Div {
        let title = if self.title.is_empty() {
            t!("terminal.title").into()
        } else {
            self.title.clone()
        };
        let busy = self.terminal().is_some_and(|t| t.state() == State::Running);
        let follow = Self::settings(cx).follow;
        let go = crate::commands::with_key(t!("terminal.go_here"), "terminal_go_here", cx);
        let insert = t!("terminal.insert_selected");
        let insert_key = crate::commands::with_key(insert.clone(), "terminal_insert_selected", cx);
        let close = crate::commands::with_key(t!("terminal.close"), "toggle_terminal", cx);
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(theme::s_4())
            .h(theme::h_ctl())
            .pl(theme::s_12())
            .pr(theme::s_4())
            .child(
                gpui::svg()
                    .path(Icon::Terminal.path())
                    .size(theme::icon())
                    .flex_none()
                    .text_color(if busy {
                        theme::signal()
                    } else {
                        theme::text_muted()
                    }),
            )
            .child(match &self.note {
                Some((note, _)) => theme::type_detail(div())
                    .id("terminal-note")
                    .a11y_live(gpui::Role::Alert, note.clone())
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(theme::text())
                    .child(note.clone())
                    .into_any_element(),
                None => theme::type_detail(div())
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(theme::text_muted())
                    .child(title)
                    .into_any_element(),
            })
            .child(
                Button::new("terminal-go", t!("terminal.go_here"))
                    .variant(ButtonVariant::Quiet)
                    .icon(Icon::Folder)
                    .disabled(!self.can_go())
                    .tooltip(tooltip(go))
                    .on_click(cx.listener(|_, _: &ClickEvent, _, cx| cx.emit(PanelEvent::GoHere))),
            )
            .child(
                IconButton::new("terminal-insert", Icon::FileExt, insert)
                    .size(IconButtonSize::Medium)
                    .quiet()
                    .tooltip(tooltip(insert_key))
                    .on_click(cx.listener(|_, _: &ClickEvent, _, cx| {
                        cx.emit(PanelEvent::InsertSelected);
                    })),
            )
            .child(
                Toggle::new("terminal-follow", Icon::Link, t!("terminal.follow"), follow)
                    .tooltip(tooltip(t!("terminal.follow")))
                    .on_toggle(|on, _, cx| {
                        SettingsStore::global(cx).update(cx, |s, cx| {
                            s.update(|st| st.terminal.follow = on, cx);
                        });
                    }),
            )
            .child(
                IconButton::new("terminal-close", Icon::Close, t!("terminal.close"))
                    .size(IconButtonSize::Medium)
                    .quiet()
                    .tooltip(tooltip(close))
                    .on_click(cx.listener(|_, _: &ClickEvent, _, cx| cx.emit(PanelEvent::Close))),
            )
    }

    /// The screen.
    fn screen(&self, active: bool, cx: &mut Context<Self>) -> gpui::AnyElement {
        let panel = cx.entity();
        let Some(look) = self.look.clone() else {
            return div().into_any_element();
        };
        let (frame, composed) = (self.frame.clone(), self.composed.clone());
        let focus = self.focus.clone();
        let grid = canvas(
            {
                let panel = panel.clone();
                move |bounds, window, cx| {
                    let drawing = frame.as_ref().map(|frame| {
                        let shown = Shown {
                            look: &look,
                            active,
                            composed: composed.as_deref(),
                        };
                        grid::lay_out(frame, &shown, bounds, window)
                    });
                    let lifted = (frame.as_ref())
                        .map_or_default(|frame| grid::lifted(frame, &look, bounds.size));
                    panel.update(cx, |this, cx| {
                        this.bounds = bounds;
                        this.lifted = lifted;
                        this.cursor = drawing.as_ref().and_then(|drawing| drawing.cursor);
                        this.fit(look.fit(bounds.size), cx);
                        (drawing, this.thumb(), this.drag.is_some())
                    })
                }
            },
            move |bounds, (drawing, thumb, dragging), window, cx| {
                window.handle_input(&focus, ElementInputHandler::new(bounds, panel.clone()), cx);
                window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
                    if let Some(drawing) = drawing {
                        drawing.paint(window, cx);
                    }
                    if let Some(thumb) = thumb {
                        let round = thumb.size.width / 2.;
                        window.paint_quad(
                            gpui::fill(thumb, theme::line_strong()).corner_radii(round),
                        );
                    }
                });
                listen(&panel, dragging, window);
            },
        );
        div()
            .id("terminal-screen")
            .debug_selector(|| "terminal-screen".to_owned())
            .size_full()
            .cursor(if self.terminal().is_some_and(Terminal::wants_mouse) {
                gpui::CursorStyle::Arrow
            } else {
                gpui::CursorStyle::IBeam
            })
            .on_any_mouse_down(cx.listener(|this, e: &MouseDownEvent, window, cx| {
                if !matches!(e.button, MouseButton::Navigate(_)) {
                    cx.stop_propagation();
                    window.prevent_default();
                    this.mouse_down(e, window, cx);
                }
            }))
            .on_scroll(cx.listener(|this, e: &ScrollEvent, _, cx| this.wheel(e, cx)))
            .child(grid.size_full())
            .into_any_element()
    }

    /// Why there is no shell, and what to do about it.
    fn failure(why: &str, cx: &mut Context<Self>) -> gpui::AnyElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_start()
            .gap(theme::s_12())
            .id("terminal-failed")
            .overflow_y_scroll()
            .child(
                div()
                    .id("terminal-why")
                    .a11y(gpui::Role::Alert, why.to_owned())
                    .max_w_full()
                    .child(why.to_owned()),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(theme::s_8())
                    .child(
                        Button::new("terminal-again", t!("terminal.again")).on_click(cx.listener(
                            |this, _: &ClickEvent, _, cx| {
                                this.shell = Shell::Off;
                                cx.notify();
                            },
                        )),
                    )
                    .child(
                        Button::new("terminal-elsewhere", t!("cmd.open_terminal")).on_click(
                            cx.listener(|_, _: &ClickEvent, _, cx| cx.emit(PanelEvent::Elsewhere)),
                        ),
                    ),
            )
            .into_any_element()
    }

    /// The question before several lines are pasted.
    fn question(ask: &Ask, window: &Window, cx: &mut Context<Self>) -> gpui::AnyElement {
        let text = div()
            .id("terminal-paste-text")
            .max_h(theme::scaled_px(200.))
            .overflow_y_scroll()
            .p(theme::s_8())
            .rounded(theme::r_8())
            .bg(theme::wash())
            .font_family(theme::mono_font())
            .text_size(theme::fs_12())
            .child(shown_text(&ask.text))
            .into_any_element();
        let said = Said {
            id: "terminal-paste",
            title: t!("terminal.paste_title").into(),
            note: t!("terminal.paste_note").into(),
            yes: t!("terminal.paste").into(),
            danger: false,
        };
        (ask.question).dialog(said, Some(text), Self::answer, window, cx)
    }
}

/// What is shown of a text to paste: enough to see what it is, with its control characters seen.
fn shown_text(text: &str) -> String {
    const MOST: usize = 4000;
    let mut shown: String = (text.chars())
        .take(MOST)
        .filter(|c| *c != '\r')
        .map(|c| {
            if c.is_control() && !matches!(c, '\n' | '\t') {
                '\u{fffd}'
            } else {
                c
            }
        })
        .collect();
    if text.chars().nth(MOST).is_some() {
        shown.push('…');
    }
    shown
}

/// Hears the pointer all over the window while a button is held, and in the panel for a program
/// that asked where it is.
fn listen(panel: &Entity<Panel>, dragging: bool, window: &mut Window) {
    let moved = panel.clone();
    window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
        if phase == gpui::DispatchPhase::Capture {
            moved.update(cx, |this, cx| this.mouse_move(event, cx));
        }
    });
    if dragging {
        let released = panel.clone();
        window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
            if phase == gpui::DispatchPhase::Capture {
                released.update(cx, |this, cx| this.mouse_up(event, cx));
            }
        });
    }
}

const fn held(modifiers: Modifiers) -> Held {
    Held {
        ctrl: modifiers.control,
        alt: modifiers.alt,
        shift: modifiers.shift,
    }
}

/// How much of the right edge takes the pointer for the scroll bar.
fn bar_width() -> Pixels {
    theme::scaled_px(10.)
}

impl Render for Panel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::redraw::drawing(cx.entity_id());
        let look = Look::of(&Self::settings(cx).font, cx);
        self.look = Some(look);
        self.frame = self.terminal().map(|terminal| Rc::new(terminal.frame()));
        if let Some(ask) = &self.ask
            && self.focus.is_focused(window)
        {
            ask.question.take_keyboard(window, cx);
        }
        let active = self.focus.is_focused(window) && window.is_window_active();
        let inside = match &self.shell {
            Shell::Failed(why) => Self::failure(&why.clone(), cx),
            Shell::Off | Shell::Starting | Shell::On(_) => self.screen(active, cx),
        };
        let question = self.ask.as_ref().map(|ask| Self::question(ask, window, cx));
        let text = self.frame.clone();
        div()
            .id("terminal")
            .debug_selector(|| "terminal".to_owned())
            .a11y_lazy(gpui::Role::Terminal, || t!("terminal.title").into_owned())
            .when_some(text.filter(|_| crate::a11y::active()), |d, frame| {
                d.a11y_node(move |node| node.set_value(frame.text()))
            })
            .key_context("Terminal")
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .child(self.bar(cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .pl(theme::s_12())
                    .pb(theme::s_8())
                    .child(inside),
            )
            .children(question)
    }
}

impl EntityInputHandler for Panel {
    fn text_for_range(
        &mut self,
        _: Range<usize>,
        _: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        None
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: 0..0,
            reversed: false,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        let composed = self.composed.as_ref()?;
        Some(0..composed.encode_utf16().count())
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.composed = None;
        cx.notify();
    }

    fn paste(&mut self, item: ClipboardItem, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = item.text() {
            self.offer(text, cx);
        }
    }

    fn replace_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.composed = None;
        // Text only: the keys come another way, and a line's end here would run something.
        let text: String = text.chars().filter(|c| !c.is_control()).collect();
        if let Some(terminal) = self.terminal() {
            terminal.text(&text);
        }
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.composed = (!text.is_empty()).then(|| text.to_owned());
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        self.cursor
    }

    fn character_index_for_point(
        &mut self,
        _: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }
}

/// Whether a program can be in `folder`: not on a server or a phone, nor in an archive.
pub(crate) fn reaches(folder: &Path) -> bool {
    !arke_core::site::off_disk(folder) && !arke_core::archive_path::in_archive(folder)
}
