// Copyright (C) 2026 gogogo453
// SPDX-License-Identifier: AGPL-3.0-only

//! Arke's built-in terminal without its window (docs/terminal.md): a PowerShell in a pseudoconsole,
//! the screen it draws, and what it says of itself. Nothing here knows of Arke or its interface, so
//! it is tested with a real shell and no window.

// Tests may unwrap and panic.
#![cfg_attr(
    test,
    expect(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        reason = "a failing test should stop right there"
    )
)]

mod keys;
mod marks;
mod paths;
mod pty;
mod screen;
mod shell;
#[cfg(test)]
mod tests;

use std::io::{self, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};

use alacritty_terminal::term::TermMode;
use parking_lot::{Mutex, MutexGuard};

pub use keys::{Button, Held, Mouse};
pub use paths::path_argument;
pub use pty::Size;
pub use screen::{Cell, Colour, CursorLook, Frame, Select, Spot, Style, row_text};
pub use shell::{Shell, find, us_key};

use marks::{Mark, Scanner};
use screen::{Heard, Screen};

/// Why a terminal couldn't be started.
#[derive(Debug, thiserror::Error)]
pub enum StartError {
    /// The system had nothing random for the token.
    #[error("no random numbers: {0}")]
    Random(#[from] getrandom::Error),
    /// The console or the shell couldn't be made.
    #[error(transparent)]
    System(#[from] io::Error),
}

/// What to start, and where.
#[derive(Clone, Debug)]
pub struct Options {
    /// The shell.
    pub shell: Shell,
    /// The folder it starts in.
    pub folder: PathBuf,
    /// Its size until the first [`Terminal::resize`].
    pub size: Size,
    /// A file of this terminal's own, through which it is told where to go. Need not exist.
    pub go_file: PathBuf,
    /// The folder Microsoft's newer console, which Arke has inside, is unpacked to. Without one, or
    /// when that fails, it is Windows' own.
    pub console: Option<PathBuf>,
    /// More arguments for the shell (tests: `-NoProfile`).
    pub arguments: Vec<String>,
    /// A script run before Arke's own (tests: no history).
    pub first: String,
    /// More environment variables for the shell.
    pub environment: Vec<(String, String)>,
}

/// What happened in the terminal. Comes from a thread of its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// There is something new to draw. Not said again until [`Terminal::frame`].
    Drawn,
    /// The shell waits for a command, in this folder (none in the registry and the like).
    Prompt(Option<PathBuf>),
    /// The shell runs a command.
    Run,
    /// The shell named the window.
    Title(String),
    /// The shell ended, with its exit code.
    Exited(Option<u32>),
}

/// What the shell does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// It has said nothing yet, and may never do: then whether a command runs isn't known.
    Starting,
    /// It waits for a command.
    Prompt,
    /// It runs one.
    Running,
    /// It ended.
    Exited,
}

/// For the thread that writes.
enum Do {
    Write(Vec<u8>),
    /// An answer to the output, counted in [`Shared::replies`].
    Reply(String),
    Resize(Size),
    Go(String),
}

/// The answers that may wait for a shell that doesn't read them. More are dropped.
const MOST_REPLIES: usize = 64;

/// What is read at once.
const PIECE: usize = 64 * 1024;

struct Known {
    state: State,
    /// The shell says when a command starts, and can be sent to a folder.
    reads_lines: bool,
    /// Something was typed.
    typed: bool,
    exit: Option<u32>,
}

struct Shared {
    console: pty::Console,
    process: pty::Process,
    screen: Mutex<Screen>,
    known: Mutex<Known>,
    /// [`Event::Drawn`] was said and [`Terminal::frame`] not called since.
    told: AtomicBool,
    replies: AtomicUsize,
    go_file: PathBuf,
    say: Box<dyn Fn(Event) + Send + Sync>,
}

/// A shell and its screen. Dropping it ends the shell and what runs in its console; programs with
/// windows of their own stay.
pub struct Terminal {
    shared: Arc<Shared>,
    todo: Sender<Do>,
}

impl Terminal {
    /// Starts a shell. Takes a while, so not from the UI thread. `say` hears what happens, from
    /// another thread.
    pub fn start(
        options: &Options,
        say: impl Fn(Event) + Send + Sync + 'static,
    ) -> Result<Self, StartError> {
        let token = token()?;
        let arguments = shell::arguments(&options.arguments, &options.first);
        let program = &options.shell.program;
        let mut environment: Vec<(String, Option<String>)> = vec![
            ("TERM_PROGRAM".to_owned(), Some("Arke".to_owned())),
            ("COLORTERM".to_owned(), Some("truecolor".to_owned())),
            (shell::TOKEN.to_owned(), Some(token.clone())),
            (shell::LETTERS.to_owned(), Some(shell::letters())),
            (
                shell::GO.to_owned(),
                Some(options.go_file.to_string_lossy().into_owned()),
            ),
        ];
        // Another terminal's, when Arke was started from one.
        for other in ["TERM_PROGRAM_VERSION", "WT_SESSION", "WT_PROFILE_ID"] {
            environment.push((other.to_owned(), None));
        }
        environment.extend(
            (options.environment.iter()).map(|(name, value)| (name.clone(), Some(value.clone()))),
        );
        let pty::Started {
            console,
            process,
            ends,
        } = pty::start(&pty::Start {
            program: program.clone(),
            command_line: shell::command_line(program, &arguments),
            folder: options.folder.clone(),
            environment,
            size: options.size,
            console: options.console.clone(),
        })?;
        let shared = Arc::new(Shared {
            console,
            process,
            screen: Mutex::new(Screen::new(options.size)),
            known: Mutex::new(Known {
                state: State::Starting,
                reads_lines: false,
                typed: false,
                exit: None,
            }),
            told: AtomicBool::new(false),
            replies: AtomicUsize::new(0),
            go_file: options.go_file.clone(),
            say: Box::new(say),
        });
        let (todo, to_write) = channel();
        let this = Self {
            shared: Arc::clone(&shared),
            todo: todo.clone(),
        };
        let pty::Ends { input, output } = ends;
        // The reader first: closing the console, as the others may come to, waits for it.
        thread("terminal-read", {
            let shared = Arc::clone(&shared);
            move || read(&shared, output, &token, &todo)
        })?;
        thread("terminal-wait", {
            let shared = Arc::clone(&shared);
            move || wait(&shared)
        })
        .inspect_err(|_| this.shared.console.close())?;
        thread("terminal-write", move || write(&shared, input, &to_write))?;
        Ok(this)
    }

    /// What the shell does.
    #[must_use]
    pub fn state(&self) -> State {
        self.shared.known.lock().state
    }

    /// Whether ending the shell now may cut something off: a command runs, or the shell never said
    /// whether one does and something was typed.
    #[must_use]
    pub fn busy(&self) -> bool {
        let known = self.shared.known.lock();
        match known.state {
            State::Running => true,
            State::Starting => known.typed,
            State::Prompt | State::Exited => false,
        }
    }

    /// Whether [`Self::go`] works now.
    #[must_use]
    pub fn can_go(&self) -> bool {
        let known = self.shared.known.lock();
        known.state == State::Prompt && known.reads_lines
    }

    /// Takes the shell to `folder`, a full path. What is typed at the prompt stays. Says whether it
    /// can.
    pub fn go(&self, folder: &Path) -> bool {
        let Some(folder) = folder.to_str() else {
            return false;
        };
        let can = self.can_go();
        if can {
            self.shared.screen().scroll_to_end();
            self.send(Do::Go(folder.to_owned()));
        }
        can
    }

    /// What is on the screen now.
    #[must_use]
    pub fn frame(&self) -> Frame {
        self.shared.told.store(false, Ordering::Release);
        self.shared.screen().frame()
    }

    /// Changes the size of the screen.
    pub fn resize(&self, size: Size) {
        self.shared.screen().resize(size);
        self.send(Do::Resize(size));
    }

    /// Types `text`, as it comes from the keyboard.
    pub fn text(&self, text: &str) {
        self.input(text.as_bytes().to_vec());
    }

    /// Presses a key, by its name (`left`, `f5`) or the character it has without modifiers. `false`
    /// for a key that types text, which goes to [`Self::text`].
    pub fn key(&self, key: &str, held: Held) -> bool {
        if self.can_go()
            && let Some(bytes) = shell::prompt_key(key, held)
        {
            self.input(bytes.to_vec());
            return true;
        }
        let mode = self.shared.screen().mode();
        let Some(bytes) = keys::key(key, held, mode) else {
            return false;
        };
        self.input(bytes);
        true
    }

    /// Pastes `text`, without its control characters.
    pub fn paste(&self, text: &str) {
        let mode = self.shared.screen().mode();
        let mut bytes = keys::paste(text, mode);
        // Only PowerShell itself: how another program takes them isn't known.
        if !mode.contains(TermMode::BRACKETED_PASTE)
            && self.shared.console.takes_records()
            && self.shared.known.lock().state == State::Prompt
        {
            bytes = keys::records(bytes);
        }
        self.input(bytes);
    }

    /// Whether the program asked to be told pasted text from typed: it takes none of it for keys.
    #[must_use]
    pub fn takes_paste(&self) -> bool {
        (self.shared.screen().mode()).contains(TermMode::BRACKETED_PASTE)
    }

    /// Hands a mouse event to the program, if it asked for it.
    pub fn mouse(&self, event: Mouse, spot: Spot, held: Held) -> bool {
        let mode = self.shared.screen().mode();
        let Some(bytes) = keys::mouse(event, spot, held, mode) else {
            return false;
        };
        self.send(Do::Write(bytes));
        true
    }

    /// Whether the program asked for the mouse's clicks.
    #[must_use]
    pub fn wants_mouse(&self) -> bool {
        (self.shared.screen().mode()).intersects(TermMode::MOUSE_MODE)
    }

    /// Turns the wheel by `lines`, away from the user when positive: for the program that asked for
    /// the mouse, as arrows for one that fills the screen, else through the history.
    pub fn wheel(&self, lines: i32, spot: Spot, held: Held) {
        let up = lines > 0;
        let times = lines.unsigned_abs().min(100) as usize;
        let mode = self.shared.screen().mode();
        let full = TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL;
        let bytes = if held.shift {
            None
        } else if mode.intersects(TermMode::MOUSE_MODE) {
            keys::mouse(Mouse::Wheel { up }, spot, held, mode)
        } else if mode.contains(full) {
            keys::key(if up { "up" } else { "down" }, Held::default(), mode)
        } else {
            None
        };
        match bytes {
            Some(bytes) => self.send(Do::Write(bytes.repeat(times))),
            None => self.shared.screen().scroll(lines),
        }
    }

    /// Scrolls the history back by `lines`, or forward when negative.
    pub fn scroll(&self, lines: i32) {
        self.shared.screen().scroll(lines);
    }

    /// Starts a selection at `spot`, in the right half of its cell or the left.
    pub fn select(&self, what: Select, spot: Spot, right: bool) {
        self.shared.screen().select(what, spot, right);
    }

    /// Takes the selection on to `spot`.
    pub fn select_to(&self, spot: Spot, right: bool) {
        self.shared.screen().select_to(spot, right);
    }

    /// Selects nothing.
    pub fn clear_selection(&self) {
        self.shared.screen().clear_selection();
    }

    /// The text selected.
    #[must_use]
    pub fn selected(&self) -> Option<String> {
        self.shared.screen().selected()
    }

    /// Tells a program that asked whether the terminal has the keyboard.
    pub fn focused(&self, focused: bool) {
        if (self.shared.screen().mode()).contains(TermMode::FOCUS_IN_OUT) {
            let bytes: &[u8] = if focused { b"\x1b[I" } else { b"\x1b[O" };
            self.send(Do::Write(bytes.to_vec()));
        }
    }

    /// What the user typed or pasted: it is shown where it goes, and a selection ends.
    fn input(&self, bytes: Vec<u8>) {
        if bytes.is_empty() {
            return;
        }
        {
            let mut screen = self.shared.screen();
            screen.scroll_to_end();
            screen.clear_selection();
        }
        let starts = {
            let mut known = self.shared.known.lock();
            known.typed = true;
            // A shell that doesn't say when a command starts: Enter starts it.
            let starts = known.state == State::Prompt
                && !known.reads_lines
                && bytes.iter().any(|&b| b == b'\r' || b == b'\n');
            if starts {
                known.state = State::Running;
            }
            starts
        };
        if starts {
            (self.shared.say)(Event::Run);
        }
        self.send(Do::Write(bytes));
    }

    fn send(&self, what: Do) {
        // The writer is gone once the shell ended: nothing to do any more.
        let _ = self.todo.send(what);
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        self.shared.process.stop();
    }
}

impl Shared {
    fn screen(&self) -> MutexGuard<'_, Screen> {
        self.screen.lock()
    }

    fn draw(&self, output: &[u8]) -> Heard {
        let mut screen = self.screen();
        let heard = screen.draw(output);
        // Whoever draws the panel gets its turn, however much output there is.
        MutexGuard::unlock_fair(screen);
        heard
    }

    fn mark(&self, mark: Mark) {
        let event = {
            let mut known = self.known.lock();
            match mark {
                Mark::Prompt {
                    folder,
                    reads_lines,
                } => {
                    known.state = State::Prompt;
                    known.reads_lines = reads_lines;
                    Event::Prompt(folder)
                }
                Mark::Run => {
                    known.state = State::Running;
                    Event::Run
                }
            }
        };
        (self.say)(event);
    }
}

/// Draws the output until it ends, once the shell did and the console is closed.
fn read(shared: &Shared, mut output: std::fs::File, token: &str, todo: &Sender<Do>) {
    let mut scanner = Scanner::new(token);
    let mut piece = vec![0; PIECE];
    let (mut text, mut marks) = (Vec::new(), Vec::new());
    loop {
        let size = match output.read(&mut piece) {
            Ok(0) | Err(_) => break,
            Ok(size) => size,
        };
        text.clear();
        scanner.feed(&piece[..size], &mut text, &mut marks);
        let heard = shared.draw(&text);
        if !text.is_empty() && !shared.told.swap(true, Ordering::AcqRel) {
            (shared.say)(Event::Drawn);
        }
        for mark in marks.drain(..) {
            shared.mark(mark);
        }
        if let Some(title) = heard.title {
            (shared.say)(Event::Title(title));
        }
        if !heard.replies.is_empty() && shared.replies.load(Ordering::Relaxed) < MOST_REPLIES {
            shared.replies.fetch_add(1, Ordering::Relaxed);
            let _ = todo.send(Do::Reply(heard.replies));
        }
    }
    let code = {
        let mut known = shared.known.lock();
        known.state = State::Exited;
        known.exit
    };
    (shared.say)(Event::Exited(code));
}

/// Closes the console once the shell ended or the terminal was dropped. The output goes on until
/// then, and closing waits until it is read (`read`).
fn wait(shared: &Shared) {
    let code = shared.process.wait();
    shared.known.lock().exit = code;
    shared.console.close();
    // Left there when the shell didn't get to it.
    match std::fs::remove_file(&shared.go_file) {
        Err(err) if err.kind() != io::ErrorKind::NotFound => {
            log::warn!("the terminal's file can't be removed: {err}");
        }
        _ => {}
    }
}

/// Does what takes its time with a shell that doesn't read its input.
fn write(shared: &Shared, mut input: std::fs::File, todo: &Receiver<Do>) {
    for what in todo {
        let written = match what {
            Do::Write(bytes) => input.write_all(&bytes),
            Do::Reply(reply) => {
                shared.replies.fetch_sub(1, Ordering::Relaxed);
                input.write_all(reply.as_bytes())
            }
            Do::Resize(size) => {
                shared.console.resize(size);
                Ok(())
            }
            Do::Go(folder) => match std::fs::write(&shared.go_file, folder) {
                Ok(()) => input.write_all(shell::GO_KEY),
                Err(err) => {
                    log::warn!("the terminal can't be told where to go: {err}");
                    Ok(())
                }
            },
        };
        // The console is closed.
        if written.is_err() {
            return;
        }
    }
}

fn thread(name: &str, run: impl FnOnce() + Send + 'static) -> io::Result<()> {
    std::thread::Builder::new()
        .name(name.to_owned())
        .spawn(run)?;
    Ok(())
}

/// The version of Microsoft's package with the console (`console/VERSION`).
const CONSOLE_VERSION: &str = include_str!("../console/VERSION");

/// The version of Microsoft's console that is part of this build. `None` without one: for another
/// processor or system, or its files weren't there.
#[must_use]
pub const fn console_version() -> Option<&'static str> {
    if cfg!(bundled_console) {
        Some(CONSOLE_VERSION)
    } else {
        None
    }
}

/// What the shell's marks carry so that no output can pretend to be one.
fn token() -> Result<String, getrandom::Error> {
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes)?;
    Ok(format!("{:032x}", u128::from_le_bytes(bytes)))
}
