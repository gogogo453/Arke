// Copyright (C) 2026 gogogo453
// SPDX-License-Identifier: AGPL-3.0-only

//! Drawing the terminal's screen: a grid of cells of one size. Colors behind the text are drawn as
//! runs, the text a row at a time; what may not be as wide as its cells (wide characters, symbols
//! of another font) is drawn by itself, so nothing after it moves.

use arke_terminal::{Cell, Colour, CursorLook, Frame, Spot, Style};
use gpui::{
    App, Bounds, Font, FontFeatures, FontStyle, FontWeight, Hsla, Pixels, Point, Rgba, ShapedLine,
    Size, StrikethroughStyle, TextAlign, TextRun, UnderlineStyle, Window, fill, point, px, size,
};

use crate::theme::{self, terminal as colors};

/// Where no font is set and the theme's isn't there.
const FALLBACK: [&str; 2] = ["Consolas", "Courier New"];

/// The font the grid is drawn in, and the cell it makes.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Look {
    font: Font,
    size: Pixels,
    pub(super) cell: Size<Pixels>,
    /// Every character is as wide as a cell.
    even: bool,
}

impl Look {
    /// In the font `chosen`, or the default when that is empty or isn't there.
    pub(super) fn of(chosen: &str, cx: &App) -> Self {
        let text = cx.text_system();
        let size = theme::fs_13();
        let font_of = |family: gpui::SharedString| Font {
            family,
            features: FontFeatures::disable_ligatures(),
            fallbacks: None,
            weight: FontWeight::NORMAL,
            style: FontStyle::Normal,
        };
        let wanted = [chosen.trim().to_owned().into(), theme::mono_font()];
        let found = (wanted.into_iter())
            .chain(FALLBACK.map(Into::into))
            .filter(|family| !family.is_empty())
            .map(font_of)
            // A font that isn't there is resolved to another one.
            .find(|font| {
                text.get_font_for_id(text.resolve_font(font))
                    .is_some_and(|got| got.family == font.family)
            });
        let font = found.unwrap_or_else(|| font_of(theme::mono_font()));
        let id = text.resolve_font(&font);
        let width = |c| (text.advance(id, size, c)).map_or(size * 0.6, |advance| advance.width);
        let (wide, narrow) = (width('M'), width('i'));
        let height = text.ascent(id, size) + text.descent(id, size).abs();
        Self {
            font,
            size,
            cell: Size {
                width: wide.max(px(1.)),
                height: height.round().max(px(1.)),
            },
            even: (wide - narrow).abs() < px(0.01),
        }
    }

    /// The rows and columns that fit in `room`.
    pub(super) fn fit(&self, room: Size<Pixels>) -> arke_terminal::Size {
        let count = |room: Pixels, cell: Pixels| (room / cell).floor().clamp(0., 1000.) as u16;
        arke_terminal::Size::new(
            count(room.width, self.cell.width),
            count(room.height, self.cell.height),
        )
    }

    /// The cell at `at`, and whether it is in its right half.
    pub(super) fn spot(&self, at: Point<Pixels>, origin: Point<Pixels>) -> (Spot, bool) {
        let x = ((at.x - origin.x) / self.cell.width).max(0.);
        let y = ((at.y - origin.y) / self.cell.height).max(0.);
        let spot = Spot {
            row: y as usize,
            column: x as usize,
        };
        (spot, x.fract() >= 0.5)
    }

    fn corner(&self, origin: Point<Pixels>, row: usize, column: usize) -> Point<Pixels> {
        origin
            + point(
                self.cell.width * column as f32,
                self.cell.height * row as f32,
            )
    }

    fn cells(&self, origin: Point<Pixels>, spot: Spot, columns: usize) -> Bounds<Pixels> {
        Bounds::from_corners(
            self.corner(origin, spot.row, spot.column),
            self.corner(origin, spot.row + 1, spot.column + columns),
        )
    }

    fn face(&self, style: Style) -> Font {
        Font {
            weight: if style.contains(Style::BOLD) {
                FontWeight::BOLD
            } else {
                FontWeight::NORMAL
            },
            style: if style.contains(Style::ITALIC) {
                FontStyle::Italic
            } else {
                FontStyle::Normal
            },
            ..self.font.clone()
        }
    }
}

/// What is drawn of a frame, laid out.
#[derive(Default)]
pub(super) struct Drawing {
    fills: Vec<(Bounds<Pixels>, Rgba)>,
    lines: Vec<(Point<Pixels>, ShapedLine)>,
    /// Over the text: the cursor where it doesn't fill its cell, and what is being composed.
    over: Vec<(Bounds<Pixels>, Rgba)>,
    composed: Option<(Point<Pixels>, ShapedLine)>,
    hollow: Option<Bounds<Pixels>>,
    /// Where the cursor is, for the system's input method.
    pub(super) cursor: Option<Bounds<Pixels>>,
    height: Pixels,
}

/// The state the grid is drawn in, beside the frame.
pub(super) struct Shown<'a> {
    pub(super) look: &'a Look,
    /// It has the keyboard.
    pub(super) active: bool,
    /// What an input method is composing at the cursor.
    pub(super) composed: Option<&'a str>,
}

/// How far up the grid is moved so that the cursor is in `room`, in a panel made lower than its
/// screen is yet.
pub(super) fn lifted(frame: &Frame, look: &Look, room: Size<Pixels>) -> Pixels {
    let fits = usize::from(look.fit(room).rows);
    let needed = frame.cursor.map_or(0, |(spot, _)| spot.row + 1);
    look.cell.height * needed.saturating_sub(fits) as f32
}

/// Lays `frame` out in `bounds`.
pub(super) fn lay_out(
    frame: &Frame,
    shown: &Shown<'_>,
    bounds: Bounds<Pixels>,
    window: &Window,
) -> Drawing {
    let look = shown.look;
    let origin = bounds.origin - point(px(0.), lifted(frame, look, bounds.size));
    let mut drawing = Drawing {
        height: look.cell.height,
        ..Drawing::default()
    };
    let cursor = frame.cursor.filter(|_| shown.composed.is_none());
    let filled = cursor
        .filter(|(_, form)| shown.active && *form == CursorLook::Block)
        .map(|(spot, _)| spot);
    for (row, cells) in frame.rows().enumerate() {
        let top = origin.y + look.cell.height * row as f32;
        if top + look.cell.height <= bounds.top() || top >= bounds.bottom() {
            continue;
        }
        fill_row(&mut drawing, look, origin, row, cells);
        let under_cursor = filled.filter(|spot| spot.row == row).map(|s| s.column);
        write_row(&mut drawing, look, origin, row, cells, under_cursor, window);
    }
    if let Some((spot, _)) = frame.cursor {
        drawing.cursor = Some(look.cells(origin, spot, 1));
    }
    if let Some((spot, form)) = cursor {
        let wide = (frame.rows().nth(spot.row))
            .and_then(|cells| cells.get(spot.column))
            .is_some_and(|cell| cell.style.contains(Style::WIDE));
        let cell = look.cells(origin, spot, if wide { 2 } else { 1 });
        let line = theme::scaled_px(2.);
        match form {
            _ if !shown.active => drawing.hollow = Some(cell),
            CursorLook::Block => drawing.fills.push((cell, colors::cursor())),
            CursorLook::Underline => {
                let at = point(cell.left(), cell.bottom() - line);
                let under = Bounds::new(at, size(cell.size.width, line));
                drawing.over.push((under, colors::cursor()));
            }
            CursorLook::Beam => {
                let beam = Bounds::new(cell.origin, size(line, cell.size.height));
                drawing.over.push((beam, colors::cursor()));
            }
        }
    }
    if let (Some(text), Some(cell)) = (shown.composed, drawing.cursor) {
        let run = TextRun {
            len: text.len(),
            font: look.font.clone(),
            color: theme::text().into(),
            background_color: None,
            underline: Some(underline(theme::text().into(), false)),
            strikethrough: None,
        };
        let line =
            (window.text_system()).shape_line(text.to_owned().into(), look.size, &[run], None);
        let behind = Bounds::new(cell.origin, size(line.width(), cell.size.height));
        drawing.over.push((behind, colors::background()));
        drawing.composed = Some((cell.origin, line));
    }
    drawing
}

impl Drawing {
    pub(super) fn paint(&self, window: &mut Window, cx: &mut App) {
        for (bounds, color) in &self.fills {
            window.paint_quad(fill(*bounds, *color));
        }
        for (at, line) in &self.lines {
            self.write(*at, line, window, cx);
        }
        for (bounds, color) in &self.over {
            window.paint_quad(fill(*bounds, *color));
        }
        if let Some((at, line)) = &self.composed {
            self.write(*at, line, window, cx);
        }
        if let Some(bounds) = self.hollow {
            window.paint_quad(gpui::outline(
                bounds,
                colors::cursor(),
                gpui::BorderStyle::Solid,
            ));
        }
    }

    fn write(&self, at: Point<Pixels>, line: &ShapedLine, window: &mut Window, cx: &mut App) {
        if let Err(err) = line.paint(at, self.height, TextAlign::Left, None, window, cx) {
            log::debug!("a line of the terminal isn't drawn: {err}");
        }
    }
}

/// The colors behind the text of a row.
fn fill_row(drawing: &mut Drawing, look: &Look, origin: Point<Pixels>, row: usize, cells: &[Cell]) {
    let mut column = 0;
    for run in cells.chunk_by(|a, b| {
        a.background == b.background
            && a.style.contains(Style::SELECTED) == b.style.contains(Style::SELECTED)
    }) {
        let bounds = look.cells(origin, Spot { row, column }, run.len());
        drawing
            .fills
            .extend(behind(&run[0]).map(|color| (bounds, color)));
        if run[0].style.contains(Style::SELECTED) {
            drawing.fills.push((bounds, theme::text_selection()));
        }
        column += run.len();
    }
}

/// The color behind a cell; `None` for the panel's own.
fn behind(cell: &Cell) -> Option<Rgba> {
    match cell.background {
        Colour::Background => None,
        Colour::Foreground => Some(theme::text()),
        Colour::Palette(n) => Some(colors::fill(n)),
        Colour::Rgb(r, g, b) => Some(colors::exact(r, g, b)),
    }
}

/// The color of a cell's text. One of the theme's is kept apart from a color a program put behind
/// it; a program that gave both knows what it does.
fn ink(cell: &Cell) -> Rgba {
    let color = match cell.foreground {
        Colour::Foreground => theme::text(),
        Colour::Background => colors::background(),
        Colour::Palette(n) => colors::ink(n),
        Colour::Rgb(r, g, b) => colors::exact(r, g, b),
    };
    let color = match behind(cell) {
        Some(behind) if !matches!(cell.foreground, Colour::Rgb(..)) => {
            colors::readable(color, behind)
        }
        _ => color,
    };
    if cell.style.contains(Style::DIM) {
        colors::faint(color)
    } else {
        color
    }
}

/// Text of a row that is drawn at once.
#[derive(Default)]
struct Piece {
    column: usize,
    text: String,
    runs: Vec<TextRun>,
}

/// The text of a row.
fn write_row(
    drawing: &mut Drawing,
    look: &Look,
    origin: Point<Pixels>,
    row: usize,
    cells: &[Cell],
    under_cursor: Option<usize>,
    window: &Window,
) {
    let mut piece = Piece::default();
    let mut finish = |piece: &mut Piece, alone: bool| {
        let done = std::mem::take(piece);
        // Spaces draw nothing, unless a line goes through or under them.
        let blank = done.text.trim_end().is_empty()
            && (done.runs.iter()).all(|r| r.underline.is_none() && r.strikethrough.is_none());
        if blank {
            return;
        }
        let width = (!alone).then_some(look.cell.width);
        let line =
            (window.text_system()).shape_line(done.text.into(), look.size, &done.runs, width);
        drawing
            .lines
            .push((look.corner(origin, row, done.column), line));
    };
    for (column, cell) in cells.iter().enumerate() {
        if cell.style.contains(Style::SPACER) {
            continue;
        }
        let alone = !look.even
            || cell.marks.is_some()
            || cell.style.contains(Style::WIDE)
            || !keeps_step(cell.character);
        if alone {
            finish(&mut piece, false);
        }
        if piece.text.is_empty() {
            piece.column = column;
        }
        let color = if under_cursor == Some(column) {
            colors::background()
        } else {
            ink(cell)
        };
        piece.add(look, cell, color.into());
        if alone {
            finish(&mut piece, true);
        }
    }
    finish(&mut piece, false);
}

impl Piece {
    fn add(&mut self, look: &Look, cell: &Cell, color: Hsla) {
        let from = self.text.len();
        self.text.push(cell.character);
        self.text.extend(cell.marks.as_deref());
        let len = self.text.len() - from;
        let lined = cell.style.intersects(Style::UNDERLINE | Style::WAVY);
        let run = TextRun {
            len,
            font: look.face(cell.style),
            color,
            background_color: None,
            underline: lined.then(|| underline(color, cell.style.contains(Style::WAVY))),
            strikethrough: (cell.style.contains(Style::STRIKETHROUGH)).then(|| {
                StrikethroughStyle {
                    thickness: theme::scaled_px(1.),
                    color: Some(color),
                }
            }),
        };
        match self.runs.last_mut() {
            Some(last)
                if last.color == run.color
                    && last.font == run.font
                    && last.underline == run.underline
                    && last.strikethrough == run.strikethrough =>
            {
                last.len += len;
            }
            _ => self.runs.push(run),
        }
    }
}

fn underline(color: Hsla, wavy: bool) -> UnderlineStyle {
    UnderlineStyle {
        thickness: theme::scaled_px(1.),
        color: Some(color),
        wavy,
    }
}

/// Whether fonts for programming have this character, and as wide as the others: Latin, Greek and
/// Cyrillic letters, punctuation, and the lines and blocks that tables are drawn with.
const fn keeps_step(c: char) -> bool {
    matches!(c, ' '..='~' | '\u{a0}'..='\u{2ff}' | '\u{370}'..='\u{52f}'
        | '\u{2010}'..='\u{2027}' | '\u{2500}'..='\u{259f}')
}
