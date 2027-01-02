// Copyright (C) 2026 gogogo453
// SPDX-License-Identifier: AGPL-3.0-only

//! The screen: what the output drew, its history and the selection. `alacritty_terminal`'s `Term`
//! does the work; this keeps the rest of Arke from its types, and decides what output may do.
//!
//! Output only draws and names the window. Its requests for the clipboard (OSC 52), for colours and
//! for the size in pixels get no answer; what is answered are the questions whose answers are plain
//! numbers (where the cursor is, what the terminal can do).

use std::sync::Arc;

use alacritty_terminal::Term;
use alacritty_terminal::event::{Event, EventListener};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::{Config, Osc52, TermMode, viewport_to_point};
use alacritty_terminal::vte::ansi::{self, CursorShape, NamedColor, Processor};
use parking_lot::Mutex;

use crate::pty::Size;

/// The lines kept above the screen.
const HISTORY: usize = 10_000;

/// The longest answer to one piece of output: more is a program asking without end.
const LONGEST_REPLY: usize = 4096;

/// The longest window title kept, in characters.
const LONGEST_TITLE: usize = 200;

/// A colour as the output names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Colour {
    /// The text's own.
    Foreground,
    /// The panel's own.
    Background,
    /// One of the 16 a theme gives (the bright ones from 8).
    Palette(u8),
    /// Any other, as it is.
    Rgb(u8, u8, u8),
}

bitflags::bitflags! {
    /// How a cell is drawn.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct Style: u16 {
        /// Heavy text.
        const BOLD = 1;
        /// Faint text.
        const DIM = 1 << 1;
        /// Slanted text.
        const ITALIC = 1 << 2;
        /// A line under the text.
        const UNDERLINE = 1 << 3;
        /// A wavy, dotted or dashed one.
        const WAVY = 1 << 4;
        /// A line through the text.
        const STRIKETHROUGH = 1 << 5;
        /// The character takes this cell and the next.
        const WIDE = 1 << 6;
        /// The second cell of a wide character: nothing of its own is in it.
        const SPACER = 1 << 7;
        /// In the selection.
        const SELECTED = 1 << 8;
    }
}

/// One cell of the screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cell {
    /// Its character; a space when it is empty or hidden.
    pub character: char,
    /// What is drawn over the character (accents).
    pub marks: Option<Box<str>>,
    /// The text's colour. Inverse is worked in.
    pub foreground: Colour,
    /// The colour behind it. Inverse is worked in.
    pub background: Colour,
    /// How it is drawn.
    pub style: Style,
}

/// A place on the screen as it is shown now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Spot {
    /// From the top.
    pub row: usize,
    /// From the left.
    pub column: usize,
}

/// What the cursor looks like.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CursorLook {
    /// Over the whole cell.
    Block,
    /// Under the character.
    Underline,
    /// Before the character.
    Beam,
}

/// What the screen shows, to draw without holding the output up.
#[derive(Clone, Debug)]
pub struct Frame {
    /// Cells in a row.
    pub columns: usize,
    /// The cells, row by row.
    pub cells: Vec<Cell>,
    /// Where the cursor is, if it is shown and not scrolled away.
    pub cursor: Option<(Spot, CursorLook)>,
    /// How many lines it is scrolled back.
    pub scrolled: usize,
    /// How many lines there are above the screen.
    pub history: usize,
}

impl Frame {
    /// The rows, from the top.
    pub fn rows(&self) -> impl Iterator<Item = &[Cell]> {
        self.cells.chunks(self.columns.max(1))
    }

    /// The text of the rows, without the spaces at their ends.
    #[must_use]
    pub fn text(&self) -> String {
        let rows: Vec<String> = self.rows().map(row_text).collect();
        rows.join("\n").trim_end().to_owned()
    }
}

/// The text of a row, without the spaces at its end.
#[must_use]
pub fn row_text(row: &[Cell]) -> String {
    let mut text = String::new();
    for cell in row.iter().filter(|c| !c.style.contains(Style::SPACER)) {
        text.push(cell.character);
        text.extend(cell.marks.as_deref());
    }
    text.truncate(text.trim_end().len());
    text
}

/// How much one click more selects.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Select {
    /// From here on.
    Characters,
    /// The word here.
    Word,
    /// The line here.
    Line,
}

/// What the output asked for besides drawing.
#[derive(Default)]
pub(crate) struct Heard {
    /// Answers for the shell's input.
    pub(crate) replies: String,
    /// The window's title, if it changed.
    pub(crate) title: Option<String>,
}

struct Listener(Arc<Mutex<Heard>>);

impl EventListener for Listener {
    fn send_event(&self, event: Event) {
        match event {
            // Only numbers: the cursor's place, the kind of terminal, which modes are on.
            Event::PtyWrite(reply) => {
                let mut heard = self.0.lock();
                if heard.replies.len() + reply.len() <= LONGEST_REPLY {
                    heard.replies.push_str(&reply);
                }
            }
            Event::Title(title) => {
                let plain = title.chars().filter(|c| !c.is_control());
                self.0.lock().title = Some(plain.take(LONGEST_TITLE).collect());
            }
            Event::ResetTitle => self.0.lock().title = Some(String::new()),
            // Nothing of the user's goes to the shell, and nothing of the shell's to the clipboard.
            Event::ClipboardStore(..)
            | Event::ClipboardLoad(..)
            | Event::ColorRequest(..)
            | Event::TextAreaSizeRequest(_)
            | Event::MouseCursorDirty
            | Event::CursorBlinkingChange
            | Event::Wakeup
            | Event::Bell
            | Event::Exit
            | Event::ChildExit(_) => {}
        }
    }
}

/// Synchronized updates are drawn as they come: a program that starts one and doesn't end it
/// would hold the screen back.
#[derive(Default)]
struct AtOnce;

impl ansi::Timeout for AtOnce {
    fn set_timeout(&mut self, _: std::time::Duration) {}
    fn clear_timeout(&mut self) {}
    fn pending_timeout(&self) -> bool {
        false
    }
}

impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.screen_lines()
    }

    fn screen_lines(&self) -> usize {
        usize::from(self.rows)
    }

    fn columns(&self) -> usize {
        usize::from(self.columns)
    }
}

pub(crate) struct Screen {
    term: Term<Listener>,
    parser: Processor<AtOnce>,
    heard: Arc<Mutex<Heard>>,
}

impl Screen {
    pub(crate) fn new(size: Size) -> Self {
        let config = Config {
            scrolling_history: HISTORY,
            osc52: Osc52::Disabled,
            kitty_keyboard: false,
            ..Config::default()
        };
        let heard = Arc::default();
        Self {
            term: Term::new(config, &size, Listener(Arc::clone(&heard))),
            parser: Processor::new(),
            heard,
        }
    }

    /// Draws `output`, and says what it asked for.
    pub(crate) fn draw(&mut self, output: &[u8]) -> Heard {
        self.parser.advance(&mut self.term, output);
        // Clearing an empty screen, as the console does first of all, leaves an empty line above.
        let grid = self.term.grid_mut();
        if grid.history_size() == 1 && grid[Line(-1)].is_clear() {
            grid.clear_history();
        }
        std::mem::take(&mut *self.heard.lock())
    }

    pub(crate) fn resize(&mut self, size: Size) {
        self.term.resize(size);
    }

    pub(crate) fn mode(&self) -> TermMode {
        *self.term.mode()
    }

    /// Scrolls back by `lines`, or forward when negative.
    pub(crate) fn scroll(&mut self, lines: i32) {
        self.term.scroll_display(Scroll::Delta(lines));
    }

    pub(crate) fn scroll_to_end(&mut self) {
        self.term.scroll_display(Scroll::Bottom);
    }

    /// The cell at `spot`, kept to the screen.
    fn point(&self, spot: Spot) -> Point {
        let grid = self.term.grid();
        let row = spot.row.min(grid.screen_lines().saturating_sub(1));
        let column = spot.column.min(grid.columns().saturating_sub(1));
        viewport_to_point(grid.display_offset(), Point::new(row, Column(column)))
    }

    /// Starts a selection at `spot`, in the right half of its cell or the left.
    pub(crate) fn select(&mut self, what: Select, spot: Spot, right: bool) {
        let kind = match what {
            Select::Characters => SelectionType::Simple,
            Select::Word => SelectionType::Semantic,
            Select::Line => SelectionType::Lines,
        };
        self.term.selection = Some(Selection::new(kind, self.point(spot), side(right)));
    }

    /// Takes the selection on to `spot`.
    pub(crate) fn select_to(&mut self, spot: Spot, right: bool) {
        let point = self.point(spot);
        if let Some(selection) = self.term.selection.as_mut() {
            selection.update(point, side(right));
        }
    }

    pub(crate) fn clear_selection(&mut self) {
        self.term.selection = None;
    }

    pub(crate) fn selected(&self) -> Option<String> {
        self.term
            .selection_to_string()
            .filter(|text| !text.is_empty())
    }

    pub(crate) fn frame(&self) -> Frame {
        let grid = self.term.grid();
        let content = self.term.renderable_content();
        let cells = content
            .display_iter
            .map(|indexed| {
                let mut cell = drawn(indexed.cell);
                if content
                    .selection
                    .is_some_and(|range| range.contains(indexed.point))
                {
                    cell.style.insert(Style::SELECTED);
                }
                cell
            })
            .collect();
        let look = match content.cursor.shape {
            CursorShape::Hidden => None,
            CursorShape::Block | CursorShape::HollowBlock => Some(CursorLook::Block),
            CursorShape::Underline => Some(CursorLook::Underline),
            CursorShape::Beam => Some(CursorLook::Beam),
        };
        let Point {
            line: Line(line),
            column,
        } = content.cursor.point;
        let row = usize::try_from(line)
            .ok()
            .map(|line| line + content.display_offset)
            .filter(|&row| row < grid.screen_lines());
        Frame {
            columns: grid.columns(),
            cells,
            cursor: look.zip(row).map(|(look, row)| {
                (
                    Spot {
                        row,
                        column: column.0,
                    },
                    look,
                )
            }),
            scrolled: content.display_offset,
            history: grid.history_size(),
        }
    }
}

const fn side(right: bool) -> Side {
    if right { Side::Right } else { Side::Left }
}

fn drawn(cell: &alacritty_terminal::term::cell::Cell) -> Cell {
    let flags = cell.flags;
    let mut style = Style::empty();
    for (flag, part) in [
        (Flags::BOLD, Style::BOLD),
        (Flags::DIM, Style::DIM),
        (Flags::ITALIC, Style::ITALIC),
        (Flags::ALL_UNDERLINES, Style::UNDERLINE),
        (Flags::STRIKEOUT, Style::STRIKETHROUGH),
        (Flags::WIDE_CHAR, Style::WIDE),
        (
            Flags::WIDE_CHAR_SPACER.union(Flags::LEADING_WIDE_CHAR_SPACER),
            Style::SPACER,
        ),
        (
            Flags::UNDERCURL
                .union(Flags::DOTTED_UNDERLINE)
                .union(Flags::DASHED_UNDERLINE),
            Style::WAVY,
        ),
    ] {
        style.set(part, flags.intersects(flag));
    }
    let (mut foreground, mut background) = (colour(cell.fg), colour(cell.bg));
    if flags.contains(Flags::INVERSE) {
        std::mem::swap(&mut foreground, &mut background);
    }
    let hidden = flags.contains(Flags::HIDDEN) || cell.c.is_control();
    Cell {
        character: if hidden { ' ' } else { cell.c },
        marks: cell
            .zerowidth()
            .filter(|marks| !hidden && !marks.is_empty())
            .map(|marks| marks.iter().collect::<String>().into_boxed_str()),
        foreground,
        background,
        style,
    }
}

fn colour(colour: ansi::Color) -> Colour {
    match colour {
        ansi::Color::Spec(rgb) => Colour::Rgb(rgb.r, rgb.g, rgb.b),
        ansi::Color::Indexed(index) => indexed(index),
        ansi::Color::Named(named) => match named {
            NamedColor::Background => Colour::Background,
            named => match named as usize {
                index @ 0..16 => Colour::Palette(index as u8),
                // The cursor's and the text's, and the faint ones, which are dimmed as drawn.
                _ => Colour::Foreground,
            },
        },
    }
}

/// One of the 256: the theme's 16, a cube of 216, and 24 greys.
const fn indexed(index: u8) -> Colour {
    match index {
        0..16 => Colour::Palette(index),
        16..232 => {
            let at = index - 16;
            Colour::Rgb(level(at / 36), level(at / 6 % 6), level(at % 6))
        }
        232.. => {
            let grey = (index - 232) * 10 + 8;
            Colour::Rgb(grey, grey, grey)
        }
    }
}

/// A step of the cube's sides.
const fn level(step: u8) -> u8 {
    if step == 0 { 0 } else { step * 40 + 55 }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(columns: u16, rows: u16, output: &str) -> Screen {
        let mut screen = Screen::new(Size::new(columns, rows));
        screen.draw(output.as_bytes());
        screen
    }

    fn at(row: usize, column: usize) -> Spot {
        Spot { row, column }
    }

    #[test]
    fn colours_and_styles_come_through() {
        let output = "\x1b[31ma\x1b[92;44mb\x1b[0;7mc\x1b[0;1;2;3;4;9md\x1b[0;38;5;196me\
                      \x1b[38;5;244mf\x1b[38;2;1;2;3mg\x1b[0;8mh\x1b[0;4:3mi";
        let frame = screen(20, 2, output).frame();
        let looks: Vec<_> = frame.cells[..9]
            .iter()
            .map(|c| (c.character, c.foreground, c.background, c.style))
            .collect();
        let (fg, bg, plain) = (Colour::Foreground, Colour::Background, Style::empty());
        let all =
            Style::BOLD | Style::DIM | Style::ITALIC | Style::UNDERLINE | Style::STRIKETHROUGH;
        assert_eq!(
            looks,
            [
                ('a', Colour::Palette(1), bg, plain),
                ('b', Colour::Palette(10), Colour::Palette(4), plain),
                ('c', bg, fg, plain),
                ('d', fg, bg, all),
                ('e', Colour::Rgb(255, 0, 0), bg, plain),
                ('f', Colour::Rgb(128, 128, 128), bg, plain),
                ('g', Colour::Rgb(1, 2, 3), bg, plain),
                (' ', fg, bg, plain),
                ('i', fg, bg, Style::UNDERLINE | Style::WAVY),
            ]
        );
    }

    #[test]
    fn wide_characters_and_accents_keep_their_cells() {
        let frame = screen(10, 1, "漢e\u{301}я").frame();
        assert!(frame.cells[0].style.contains(Style::WIDE));
        assert!(frame.cells[1].style.contains(Style::SPACER));
        assert_eq!(frame.cells[2].marks.as_deref(), Some("\u{301}"));
        assert_eq!(frame.text(), "漢e\u{301}я");
    }

    #[test]
    fn the_history_is_limited_and_can_be_scrolled() {
        let mut screen = screen(20, 3, "");
        for n in 0..HISTORY + 500 {
            screen.draw(format!("{n}\r\n").as_bytes());
        }
        let frame = screen.frame();
        assert_eq!((frame.history, frame.scrolled), (HISTORY, 0));
        assert!(frame.cursor.is_some());
        screen.scroll(i32::MAX / 2);
        let frame = screen.frame();
        assert_eq!(frame.scrolled, HISTORY);
        assert_eq!(frame.cursor, None, "it is below what is shown");
        // What is shown stays while more comes.
        screen.scroll_to_end();
        screen.scroll(5);
        let before = screen.frame().text();
        screen.draw(b"more\r\n");
        assert_eq!(screen.frame().text(), before);
    }

    #[test]
    fn selecting_gives_characters_words_and_lines() {
        let mut screen = screen(20, 4, "one two-three\r\nfour  \r\n");
        assert_eq!(screen.selected(), None);
        screen.select(Select::Characters, at(0, 4), false);
        assert_eq!(screen.selected(), None, "nothing until it is dragged");
        screen.select_to(at(1, 1), true);
        assert_eq!(screen.selected().as_deref(), Some("two-three\nfo"));
        assert!(screen.frame().cells[4].style.contains(Style::SELECTED));
        assert!(!screen.frame().cells[3].style.contains(Style::SELECTED));
        screen.select(Select::Word, at(0, 5), false);
        assert_eq!(screen.selected().as_deref(), Some("two-three"));
        screen.select(Select::Line, at(1, 9), false);
        assert_eq!(screen.selected().as_deref(), Some("four\n"));
        screen.clear_selection();
        assert_eq!(screen.selected(), None);
        // Outside the screen is its edge.
        screen.select(Select::Characters, at(0, 0), false);
        screen.select_to(at(99, 99), true);
        assert!(screen.selected().is_some());
    }

    /// Output can't read the clipboard or write it, nor have the title typed into the shell.
    #[test]
    fn output_only_draws_and_names_the_window() {
        let mut screen = screen(20, 3, "");
        for silent in [
            "\x1b]52;c;aGVsbG8=\x07",
            "\x1b]52;c;?\x07",
            "\x1b]0;rm -rf\x07\x1b[21t",
            "\x1b]10;?\x07\x1b]11;?\x07\x1b]4;1;?\x07",
            "\x1b[14t",
        ] {
            let heard = screen.draw(silent.as_bytes());
            assert_eq!(heard.replies, "", "{silent:?}");
        }
        assert_eq!(screen.draw(b"ab\x1b[6n").replies, "\x1b[1;3R");
        let title = format!("\x1b]0;a\u{1}b{}\x07", "x".repeat(900));
        let title = screen.draw(title.as_bytes()).title.expect("a title");
        assert!(title.starts_with("abx"), "{title}");
        assert_eq!(title.chars().count(), LONGEST_TITLE);
        let many = screen.draw("\x1b[6n".repeat(10_000).as_bytes());
        assert!(many.replies.len() <= LONGEST_REPLY);
    }

    #[test]
    fn a_synchronized_update_without_an_end_is_drawn() {
        assert_eq!(screen(10, 1, "\x1b[?2026habc").frame().text(), "abc");
    }

    #[test]
    fn clearing_an_empty_screen_leaves_nothing_above() {
        assert_eq!(screen(10, 3, "\x1b[2J\x1b[Habc").frame().history, 0);
        assert_eq!(screen(10, 3, "a\r\nb\r\n\r\nc").frame().history, 1);
    }

    #[test]
    fn any_size_is_taken() {
        let mut screen = screen(80, 24, "some text that is longer than the window will be");
        for (columns, rows) in [(0, 0), (2, 1), (1, 300), (u16::MAX, 1), (7, 3)] {
            let size = Size::new(columns, rows);
            screen.resize(size);
            let frame = screen.frame();
            assert_eq!(frame.columns, usize::from(size.columns));
            assert_eq!(frame.rows().count(), usize::from(size.rows));
        }
    }
}
