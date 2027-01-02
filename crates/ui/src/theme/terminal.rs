// Copyright (C) 2026 gogogo453
// SPDX-License-Identifier: AGPL-3.0-only

//! The built-in terminal's colors: the 16 that programs name by number, in the light theme and in
//! the dark one. The other 240 and the colors given in full are drawn as they are.

use gpui::{Rgba, rgb};

use super::{contrast, is_dark, paper, text};

/// Black, red, green, yellow, blue, magenta, cyan, white, and the same again brighter, as text on
/// the light paper. "White" and "bright white" are what a shell writes plain text with, so there
/// they are dark.
const LIGHT: [u32; 16] = [
    0x1f1f1f, 0xb42318, 0x1b7332, 0x805b00, 0x1d4fb8, 0x9a2c9a, 0x0b6e7c, 0x4a4a4a, //
    0x666666, 0xc82a1c, 0x1f7a36, 0x866000, 0x2a5fd0, 0xac37ac, 0x0a7484, 0x1f1f1f,
];

/// The same on the dark paper, where "black" is a gray that shows.
const DARK: [u32; 16] = [
    0x858585, 0xf07169, 0x6cc56f, 0xd9b74a, 0x74a8f5, 0xd28ade, 0x56c2cf, 0xcccccc, //
    0x939393, 0xff8a80, 0x85db88, 0xf0d060, 0x92bdff, 0xe3a3ee, 0x72d9e5, 0xf2f2f2,
];

/// The blacks and whites behind text, which are what they are called in both themes.
const BEHIND: [(usize, u32); 4] = [(0, 0x0c0c0c), (7, 0xcccccc), (8, 0x767676), (15, 0xf2f2f2)];

/// The least contrast of text on a color a program chose.
const READABLE: f32 = 3.;

/// What the terminal's text is drawn on, for what has to hide or to stand in for it.
pub fn background() -> Rgba {
    Rgba { a: 1., ..paper() }
}

/// Color `n` of the 16, for text.
pub fn ink(n: u8) -> Rgba {
    let colors = if is_dark() { &DARK } else { &LIGHT };
    rgb(colors[usize::from(n) % colors.len()])
}

/// Color `n` of the 16, behind text.
pub fn fill(n: u8) -> Rgba {
    let n = usize::from(n) % DARK.len();
    let plain = BEHIND.iter().find(|(at, _)| *at == n);
    // The light theme's are the deeper ones, which both themes' text shows on.
    plain.map_or_else(|| rgb(LIGHT[n]), |(_, color)| rgb(*color))
}

/// A color a program gave in full.
pub fn exact(r: u8, g: u8, b: u8) -> Rgba {
    rgb(u32::from_be_bytes([0, r, g, b]))
}

/// `color`, one the theme gave, as text on `behind`, one the program chose: where the two are too
/// close, black or white instead.
pub fn readable(color: Rgba, behind: Rgba) -> Rgba {
    if contrast(color, behind) >= READABLE {
        return color;
    }
    let (black, white) = (rgb(BEHIND[0].1), rgb(BEHIND[3].1));
    if contrast(black, behind) > contrast(white, behind) {
        black
    } else {
        white
    }
}

/// `color`, as faint text.
pub fn faint(color: Rgba) -> Rgba {
    Rgba {
        a: color.a * 0.7,
        ..color
    }
}

/// The cursor.
pub fn cursor() -> Rgba {
    text()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// All 16 can be read on the paper of both themes, and the theme's text on any of them.
    #[test]
    fn the_colors_can_be_read() {
        for dark in [false, true] {
            crate::theme::set_dark(dark);
            for n in 0..16 {
                let on_paper = contrast(ink(n), background());
                assert!(on_paper >= 4.5, "color {n}, dark {dark}: {on_paper}");
                for behind in [fill(n), exact(0x44, 0x44, 0x44), exact(0xff, 0xff, 0x80)] {
                    for color in [text(), ink(n), ink(7), ink(15)] {
                        let shown = contrast(readable(color, behind), behind);
                        assert!(shown >= READABLE, "{color:?} on {behind:?}: {shown}");
                    }
                }
            }
        }
    }
}
