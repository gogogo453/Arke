// Copyright (C) 2026 gogogo453
// SPDX-License-Identifier: AGPL-3.0-only

//! Takes the shell's marks out of its output (`shell/integration.ps1` writes them): a command
//! starts, the prompt is shown again, and in which folder.
//!
//! A mark is an operating system command (OSC) with a number of ours and the terminal's token:
//! `ESC ] 7717 ; <token> ; <what> BEL`. Anything a program prints can hold such a sequence, a file
//! shown with `cat` too, so one without the token says nothing. Either way none reaches the screen.

use std::path::PathBuf;

use base64::Engine as _;

/// The number our marks go by; no other terminal uses it.
const NUMBER: &[u8] = b"7717;";

/// The longest operating system command kept: room for the longest folder there is. What is longer
/// is dropped, so output can't make Arke hold on to ever more of it.
const LONGEST: usize = 140 * 1024;

/// What the shell said of itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Mark {
    /// It waits for a command.
    Prompt {
        /// The folder it is in; none in the registry and the like.
        folder: Option<PathBuf>,
        /// It says when a command starts, and can be sent to a folder. Not without `PSReadLine`.
        reads_lines: bool,
    },
    /// It runs a command.
    Run,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Text,
    /// An escape, which may start a command.
    Escape,
    /// In an operating system command.
    Command,
    /// An escape in one, which may end it.
    CommandEscape,
}

/// Goes through the output as it comes, whatever the pieces it comes in.
pub(crate) struct Scanner {
    token: Vec<u8>,
    state: State,
    /// The command so far, without what starts it.
    held: Vec<u8>,
    /// It got longer than [`LONGEST`].
    too_long: bool,
}

const ESC: u8 = 0x1b;
const BEL: u8 = 0x07;
/// These two end any sequence unfinished.
const CAN: u8 = 0x18;
const SUB: u8 = 0x1a;

impl Scanner {
    pub(crate) fn new(token: &str) -> Self {
        Self {
            token: token.as_bytes().to_vec(),
            state: State::Text,
            held: Vec::new(),
            too_long: false,
        }
    }

    /// Takes in `input`: what is for the screen goes to `text`, the marks to `marks`.
    pub(crate) fn feed(&mut self, input: &[u8], text: &mut Vec<u8>, marks: &mut Vec<Mark>) {
        let mut rest = input;
        while let Some(&byte) = rest.first() {
            match self.state {
                State::Text => {
                    let plain = rest.iter().position(|&b| b == ESC).unwrap_or(rest.len());
                    text.extend_from_slice(&rest[..plain]);
                    rest = &rest[plain..];
                    if !rest.is_empty() {
                        self.state = State::Escape;
                        rest = &rest[1..];
                    }
                    continue;
                }
                State::Escape => {
                    if byte == b']' {
                        self.state = State::Command;
                        self.held.clear();
                        self.too_long = false;
                    } else {
                        text.push(ESC);
                        if byte != ESC {
                            text.push(byte);
                            self.state = State::Text;
                        }
                    }
                }
                State::Command => match byte {
                    BEL => self.finish(&[BEL], text, marks),
                    ESC => self.state = State::CommandEscape,
                    CAN | SUB => {
                        self.held.clear();
                        self.state = State::Text;
                    }
                    _ if self.held.len() >= LONGEST => {
                        self.held.clear();
                        self.too_long = true;
                    }
                    _ if self.too_long => {}
                    _ => self.held.push(byte),
                },
                State::CommandEscape => {
                    if byte == b'\\' {
                        self.finish(&[ESC, b'\\'], text, marks);
                    } else {
                        // The escape starts a sequence of its own, which ends this one.
                        self.finish(&[ESC, b'\\'], text, marks);
                        self.state = State::Escape;
                        continue;
                    }
                }
            }
            rest = &rest[1..];
        }
    }

    /// The command ended: ours is read, another goes on to the screen with its end.
    fn finish(&mut self, end: &[u8], text: &mut Vec<u8>, marks: &mut Vec<Mark>) {
        self.state = State::Text;
        if self.too_long {
            return;
        }
        if let Some(mark) = self.held.strip_prefix(NUMBER) {
            marks.extend(self.read(mark));
        } else {
            text.extend_from_slice(&[ESC, b']']);
            text.extend_from_slice(&self.held);
            text.extend_from_slice(end);
        }
        self.held.clear();
    }

    /// The mark in `body`, if it has the token.
    fn read(&self, body: &[u8]) -> Option<Mark> {
        let body = body
            .strip_prefix(self.token.as_slice())?
            .strip_prefix(b";")?;
        let mut parts = body.split(|&b| b == b';');
        match (parts.next()?, parts.next(), parts.next()) {
            (b"run", None, None) => Some(Mark::Run),
            (what @ (b"prompt" | b"bare"), Some(folder), None) => Some(Mark::Prompt {
                folder: folder_of(folder),
                reads_lines: what == b"prompt",
            }),
            _ => None,
        }
    }
}

/// The folder in a mark: a full path, as base64 of its UTF-8.
fn folder_of(encoded: &[u8]) -> Option<PathBuf> {
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .ok()?;
    let path = PathBuf::from(String::from_utf8(bytes).ok()?);
    path.is_absolute().then_some(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What is left for the screen and the marks, with `input` in pieces of `size` bytes.
    fn scan(input: &[u8], size: usize) -> (String, Vec<Mark>) {
        let mut scanner = Scanner::new("secret");
        let (mut text, mut marks) = (Vec::new(), Vec::new());
        for piece in input.chunks(size) {
            scanner.feed(piece, &mut text, &mut marks);
        }
        (String::from_utf8_lossy(&text).into_owned(), marks)
    }

    fn encoded(path: &str) -> String {
        base64::engine::general_purpose::STANDARD.encode(path)
    }

    #[cfg(windows)]
    const FOLDER: &str = r"C:\Мои файлы\a [x]";
    #[cfg(not(windows))]
    const FOLDER: &str = "/home/Мои файлы/a [x]";

    #[test]
    fn marks_are_taken_out_whatever_the_pieces() {
        let input = format!(
            "a\x1b[31mb\x1b]7717;secret;prompt;{}\x07c\x1b]7717;secret;run\x1b\\d\x1b]0;title\x07e",
            encoded(FOLDER)
        );
        for size in [1, 2, 3, 7, 1000] {
            let (text, marks) = scan(input.as_bytes(), size);
            assert_eq!(text, "a\x1b[31mbcd\x1b]0;title\x07e", "pieces of {size}");
            let prompt = Mark::Prompt {
                folder: Some(PathBuf::from(FOLDER)),
                reads_lines: true,
            };
            assert_eq!(marks, [prompt, Mark::Run], "pieces of {size}");
        }
    }

    /// A file shown in the terminal can hold a mark, but not the token.
    #[test]
    fn forged_marks_say_nothing() {
        let share = encoded(r"\\host\share");
        for forged in [
            format!("\x1b]7717;prompt;{share}\x07"),
            format!("\x1b]7717;;prompt;{share}\x07"),
            format!("\x1b]7717;secre;prompt;{share}\x07"),
            format!("\x1b]7717;secrets;prompt;{share}\x07"),
            format!("\x1b]7717;SECRET;prompt;{share}\x07"),
            "\x1b]7717;run\x07".to_owned(),
        ] {
            assert_eq!(scan(forged.as_bytes(), 5), (String::new(), vec![]));
        }
    }

    #[test]
    fn a_folder_that_isnt_a_full_path_is_none() {
        for odd in ["", "!!!", "YWJj", "//8="] {
            let (_, marks) = scan(format!("\x1b]7717;secret;bare;{odd}\x07").as_bytes(), 9);
            let none = Mark::Prompt {
                folder: None,
                reads_lines: false,
            };
            assert_eq!(marks, [none], "{odd:?}");
        }
    }

    /// Output that never ends a command neither grows memory nor hides what comes after it.
    #[test]
    fn an_endless_command_is_dropped() {
        let mut scanner = Scanner::new("secret");
        let (mut text, mut marks) = (Vec::new(), Vec::new());
        scanner.feed(b"a\x1b]0;", &mut text, &mut marks);
        for _ in 0..50 {
            scanner.feed(&vec![b'x'; 64 * 1024], &mut text, &mut marks);
            assert!(scanner.held.capacity() <= LONGEST * 2);
        }
        scanner.feed(b"\x07b", &mut text, &mut marks);
        assert_eq!(text, b"ab");
        assert_eq!(marks, []);
    }

    #[test]
    fn other_sequences_go_through_as_they_are() {
        let input = "\x1b\x1b[0m\x1bPq\x1b\\\x1b]8;;x\x1b\\y\x1b]2;a\x1b[1mz\x1b]2;cut\x18w";
        let (text, marks) = scan(input.as_bytes(), 1);
        assert_eq!(
            text,
            "\x1b\x1b[0m\x1bPq\x1b\\\x1b]8;;x\x1b\\y\x1b]2;a\x1b\\\x1b[1mzw"
        );
        assert_eq!(marks, []);
    }
}
