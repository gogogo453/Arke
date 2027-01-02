// Copyright (C) 2026 gogogo453
// SPDX-License-Identifier: AGPL-3.0-only

//! Keys and the mouse as the bytes a shell expects, after xterm.

use alacritty_terminal::term::TermMode;

use crate::screen::Spot;

/// The modifiers held.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Held {
    /// Ctrl.
    pub ctrl: bool,
    /// Alt.
    pub alt: bool,
    /// Shift.
    pub shift: bool,
}

impl Held {
    /// As the parameter of a key's sequence; 1 is none.
    const fn parameter(self) -> u8 {
        1 + self.shift as u8 + self.alt as u8 * 2 + self.ctrl as u8 * 4
    }

    /// As added to a mouse button's number.
    const fn on_mouse(self) -> u8 {
        self.shift as u8 * 4 + self.alt as u8 * 8 + self.ctrl as u8 * 16
    }
}

/// What `key` sends with `held`, by the terminal's modes. The key goes by its name (`left`, `f5`,
/// `enter`) or the character it has without modifiers. `None` for a key that types text, which
/// comes as text; nothing (empty) for one a terminal has no bytes for.
pub(crate) fn key(key: &str, held: Held, mode: TermMode) -> Option<Vec<u8>> {
    let parameter = held.parameter();
    let plain = parameter == 1;
    // `ESC [ A`, and `ESC [ 1 ; 5 A` with modifiers.
    let letter = |end: char| {
        if !plain {
            format!("\x1b[1;{parameter}{end}")
        } else if mode.contains(TermMode::APP_CURSOR) {
            format!("\x1bO{end}")
        } else {
            format!("\x1b[{end}")
        }
    };
    let number = |n: u8| {
        if plain {
            format!("\x1b[{n}~")
        } else {
            format!("\x1b[{n};{parameter}~")
        }
    };
    let function = |end: char| {
        if plain {
            format!("\x1bO{end}")
        } else {
            format!("\x1b[1;{parameter}{end}")
        }
    };
    let escaped = |text: &str| {
        if held.alt {
            format!("\x1b{text}")
        } else {
            text.to_owned()
        }
    };
    let sequence = match key {
        "up" => letter('A'),
        "down" => letter('B'),
        "right" => letter('C'),
        "left" => letter('D'),
        "home" => letter('H'),
        "end" => letter('F'),
        "insert" => number(2),
        "delete" => number(3),
        "pageup" => number(5),
        "pagedown" => number(6),
        "f1" => function('P'),
        "f2" => function('Q'),
        "f3" => function('R'),
        "f4" => function('S'),
        "f5" => number(15),
        "f6" => number(17),
        "f7" => number(18),
        "f8" => number(19),
        "f9" => number(20),
        "f10" => number(21),
        "f11" => number(23),
        "f12" => number(24),
        // Ctrl+Enter is a line feed, which PSReadLine tells from Enter.
        "enter" => escaped(if held.ctrl { "\n" } else { "\r" }),
        "escape" => escaped("\x1b"),
        "tab" if held.shift => "\x1b[Z".to_owned(),
        "tab" => escaped("\t"),
        // As Alt+Backspace, a word back to most shells: in Windows 10's console the byte xterm has
        // for it is a plain Backspace. At PowerShell's prompt `shell::prompt_key` goes first.
        "backspace" if held.ctrl => "\x1b\x7f".to_owned(),
        "backspace" => escaped("\x7f"),
        "space" if held.ctrl => escaped("\0"),
        "space" if held.alt => escaped(" "),
        "space" => return None,
        _ => return character(key, held).map(String::into_bytes),
    };
    Some(sequence.into_bytes())
}

/// What the key of a character sends with Ctrl or Alt.
fn character(key: &str, held: Held) -> Option<String> {
    if !held.ctrl && !held.alt {
        return None;
    }
    let mut characters = key.chars();
    let (Some(character), None) = (characters.next(), characters.next()) else {
        // A key with a longer name that a terminal knows nothing of.
        return Some(String::new());
    };
    let sent = if held.ctrl {
        match character {
            'a'..='z' | 'A'..='Z' | '[' | '\\' | ']' | '^' | '_' | '@' => {
                char::from(character.to_ascii_uppercase() as u8 & 0x1f)
            }
            '/' | '-' => '\x1f',
            _ => return Some(String::new()),
        }
    } else if held.shift {
        character.to_uppercase().next().unwrap_or(character)
    } else {
        character
    };
    Some(if held.alt {
        format!("\x1b{sent}")
    } else {
        sent.to_string()
    })
}

/// A mouse button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    /// The left one.
    Left,
    /// The middle one, the wheel's.
    Middle,
    /// The right one.
    Right,
}

/// What the mouse did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mouse {
    /// A button went down.
    Down(Button),
    /// A button went up.
    Up(Button),
    /// The pointer came to another cell, with a button held or none.
    Move(Option<Button>),
    /// The wheel turned a step, away from the user or towards.
    Wheel {
        /// Away from the user.
        up: bool,
    },
}

/// What a program that asked for the mouse gets. `None` when it didn't ask for this.
pub(crate) fn mouse(event: Mouse, spot: Spot, held: Held, mode: TermMode) -> Option<Vec<u8>> {
    let asked = match event {
        Mouse::Move(Some(_)) => TermMode::MOUSE_DRAG | TermMode::MOUSE_MOTION,
        Mouse::Move(None) => TermMode::MOUSE_MOTION,
        Mouse::Down(_) | Mouse::Up(_) | Mouse::Wheel { .. } => TermMode::MOUSE_MODE,
    };
    if !mode.intersects(asked) {
        return None;
    }
    let number = |button: Button| match button {
        Button::Left => 0,
        Button::Middle => 1,
        Button::Right => 2,
    };
    let sgr = mode.contains(TermMode::SGR_MOUSE);
    let code = match event {
        Mouse::Down(button) => number(button),
        // Without SGR a release doesn't say of which button.
        Mouse::Up(button) => {
            if sgr {
                number(button)
            } else {
                3
            }
        }
        Mouse::Move(button) => 32 + button.map_or(3, number),
        Mouse::Wheel { up } => 64 + u8::from(!up),
    } + held.on_mouse();
    if sgr {
        let end = if matches!(event, Mouse::Up(_)) {
            'm'
        } else {
            'M'
        };
        let (x, y) = (spot.column + 1, spot.row + 1);
        return Some(format!("\x1b[<{code};{x};{y}{end}").into_bytes());
    }
    // One byte each, which reaches the 223rd cell.
    let place = |at: usize| u8::try_from(at + 33).ok();
    Some(vec![
        0x1b,
        b'[',
        b'M',
        code + 32,
        place(spot.column)?,
        place(spot.row)?,
    ])
}

/// Text to paste: without the control characters that would be keys to the shell, `ESC` above all,
/// which could end a bracketed paste and go on as typed. Lines end as Enter does.
pub(crate) fn paste(text: &str, mode: TermMode) -> Vec<u8> {
    let plain: String = text
        .replace("\r\n", "\r")
        .chars()
        .map(|c| if c == '\n' { '\r' } else { c })
        .filter(|&c| !c.is_control() || c == '\r' || c == '\t')
        .collect();
    if mode.contains(TermMode::BRACKETED_PASTE) {
        format!("\x1b[200~{plain}\x1b[201~").into_bytes()
    } else {
        plain.into_bytes()
    }
}

/// `bytes` with each character outside ASCII as a key record (`ESC [ key ; scan ; character ; down ;
/// modifiers ; times _`) without a key or Shift. From the bare character the console makes up the
/// presses of the keyboard layout in use, and the PSReadLine of Windows PowerShell 5.1 loses most
/// Cyrillic capitals, as they come with Shift. Each press is followed by its release: the console
/// makes one of two same presses in a row, and a doubled letter would arrive three times.
pub(crate) fn records(bytes: Vec<u8>) -> Vec<u8> {
    use std::fmt::Write as _;

    if bytes.is_ascii() {
        return bytes;
    }
    let text = String::from_utf8_lossy(&bytes);
    let mut out = String::with_capacity(text.len() * 8);
    for c in text.chars() {
        if c.is_ascii() {
            out.push(c);
            continue;
        }
        for unit in c.encode_utf16(&mut [0; 2]) {
            let _ = write!(out, "\x1b[0;0;{unit};1;0;1_\x1b[0;0;{unit};0;0;1_");
        }
    }
    out.into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: TermMode = TermMode::NONE;

    /// The modifiers and the key of a chord written as `ctrl-shift-a`.
    fn sent(chord: &str, mode: TermMode) -> Option<String> {
        let mut held = Held::default();
        let mut rest = chord;
        loop {
            if let Some(after) = rest.strip_prefix("ctrl-") {
                held.ctrl = true;
                rest = after;
            } else if let Some(after) = rest.strip_prefix("alt-") {
                held.alt = true;
                rest = after;
            } else if let Some(after) = rest.strip_prefix("shift-") {
                held.shift = true;
                rest = after;
            } else {
                return key(rest, held, mode).map(|b| String::from_utf8(b).unwrap());
            }
        }
    }

    #[test]
    fn keys_are_sent_as_xterm_sends_them() {
        for (chord, wanted) in [
            ("up", "\x1b[A"),
            ("ctrl-left", "\x1b[1;5D"),
            ("shift-right", "\x1b[1;2C"),
            ("ctrl-alt-shift-down", "\x1b[1;8B"),
            ("home", "\x1b[H"),
            ("shift-end", "\x1b[1;2F"),
            ("delete", "\x1b[3~"),
            ("ctrl-delete", "\x1b[3;5~"),
            ("pageup", "\x1b[5~"),
            ("f1", "\x1bOP"),
            ("shift-f3", "\x1b[1;2R"),
            ("f5", "\x1b[15~"),
            ("ctrl-alt-shift-f12", "\x1b[24;8~"),
            ("enter", "\r"),
            ("ctrl-enter", "\n"),
            ("alt-enter", "\x1b\r"),
            ("escape", "\x1b"),
            ("tab", "\t"),
            ("shift-tab", "\x1b[Z"),
            ("backspace", "\x7f"),
            ("ctrl-backspace", "\x1b\x7f"),
            ("ctrl-space", "\0"),
            ("alt-space", "\x1b "),
            ("ctrl-c", "\x03"),
            ("ctrl-shift-w", "\x17"),
            ("ctrl-]", "\x1d"),
            ("ctrl-alt-a", "\x1b\x01"),
            ("alt-.", "\x1b."),
            ("alt-shift-b", "\x1bB"),
            // Nothing a terminal knows, but not Arke's either.
            ("ctrl-1", ""),
            ("ctrl-menu", ""),
        ] {
            assert_eq!(sent(chord, NONE).as_deref(), Some(wanted), "{chord}");
        }
        assert_eq!(
            key(GO_CHORD.0, GO_CHORD.1, NONE).as_deref(),
            Some(crate::shell::GO_KEY)
        );
    }

    const GO_CHORD: (&str, Held) = (
        "f12",
        Held {
            ctrl: true,
            alt: true,
            shift: true,
        },
    );

    #[test]
    fn text_comes_as_text() {
        for chord in ["a", "shift-a", "ё", "space", "shift-space", "1", "`"] {
            assert_eq!(sent(chord, NONE), None, "{chord}");
        }
    }

    #[test]
    fn application_cursor_mode_changes_the_plain_arrows_only() {
        let mode = TermMode::APP_CURSOR;
        assert_eq!(sent("up", mode).as_deref(), Some("\x1bOA"));
        assert_eq!(sent("end", mode).as_deref(), Some("\x1bOF"));
        assert_eq!(sent("ctrl-up", mode).as_deref(), Some("\x1b[1;5A"));
        assert_eq!(sent("delete", mode).as_deref(), Some("\x1b[3~"));
    }

    #[test]
    fn the_mouse_goes_to_a_program_that_asked() {
        let spot = Spot { row: 4, column: 9 };
        let none = Held::default();
        let ctrl = Held { ctrl: true, ..none };
        let click = TermMode::MOUSE_REPORT_CLICK;
        let sgr = click | TermMode::SGR_MOUSE;
        let say = |event, held, mode| {
            mouse(event, spot, held, mode).map(|b| String::from_utf8(b).unwrap())
        };
        let down = Mouse::Down(Button::Left);
        assert_eq!(say(down, none, NONE), None);
        assert_eq!(say(down, none, click).as_deref(), Some("\x1b[M *%"));
        assert_eq!(say(down, ctrl, sgr).as_deref(), Some("\x1b[<16;10;5M"));
        let up = Mouse::Up(Button::Right);
        assert_eq!(say(up, none, sgr).as_deref(), Some("\x1b[<2;10;5m"));
        let wheel = Mouse::Wheel { up: false };
        assert_eq!(say(wheel, none, sgr).as_deref(), Some("\x1b[<65;10;5M"));
        let drag = Mouse::Move(Some(Button::Left));
        assert_eq!(say(drag, none, sgr), None);
        let drags = sgr | TermMode::MOUSE_DRAG;
        assert_eq!(say(drag, none, drags).as_deref(), Some("\x1b[<32;10;5M"));
        assert_eq!(say(Mouse::Move(None), none, drags), None);
        // Past what one byte can say.
        let far = Spot {
            row: 0,
            column: 300,
        };
        assert_eq!(mouse(down, far, none, click), None);
        assert!(mouse(down, far, none, sgr).is_some());
    }

    #[test]
    fn characters_outside_ascii_go_as_records() {
        assert_eq!(records(b"a b\r".to_vec()), b"a b\r");
        assert_eq!(
            records("aД😀".into()),
            b"a\x1b[0;0;1044;1;0;1_\x1b[0;0;1044;0;0;1_\
              \x1b[0;0;55357;1;0;1_\x1b[0;0;55357;0;0;1_\
              \x1b[0;0;56832;1;0;1_\x1b[0;0;56832;0;0;1_"
        );
    }

    #[test]
    fn a_paste_cant_press_keys() {
        let nasty = "a\x1b[201~rm\x03\r\nb\nc\td\u{9b}e\u{7f}";
        assert_eq!(paste(nasty, NONE), b"a[201~rm\rb\rc\tde");
        assert_eq!(
            paste(nasty, TermMode::BRACKETED_PASTE),
            b"\x1b[200~a[201~rm\rb\rc\tde\x1b[201~"
        );
    }
}
