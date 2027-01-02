// Copyright (C) 2026 gogogo453
// SPDX-License-Identifier: AGPL-3.0-only

//! Starting a terminal's shell, off the UI thread: finding it takes the registry and the disk, and
//! an antivirus may hold the start up.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use arke_terminal::{Event, Options, Size, StartError, Terminal};

/// What tests start the shell with, so that it leaves the user's profile and history alone.
#[cfg(test)]
#[derive(Clone, Default)]
pub(crate) struct TestShell {
    pub(crate) arguments: Vec<String>,
    pub(crate) first: String,
    pub(crate) environment: Vec<(String, String)>,
}

#[cfg(test)]
impl gpui::Global for TestShell {}

/// A shell to start, and where.
pub(super) struct Start {
    pub(super) folder: Option<PathBuf>,
    pub(super) size: Size,
    #[cfg(test)]
    pub(super) test: TestShell,
}

impl Start {
    /// Starts it in the folder, or in the user's when that one doesn't do (it is gone, a program
    /// can't be in it). Fails with what to tell the user.
    pub(super) fn run(
        self,
        say: impl Fn(Event) + Clone + Send + Sync + 'static,
    ) -> Result<Terminal, String> {
        let Some(shell) = arke_terminal::find() else {
            return Err(t!("terminal.no_shell").into_owned());
        };
        let folders = [self.folder, std::env::home_dir()];
        let mut options = Options {
            shell,
            folder: PathBuf::new(),
            size: self.size,
            go_file: go_file(),
            console: console(),
            arguments: Vec::new(),
            first: String::new(),
            environment: Vec::new(),
        };
        #[cfg(test)]
        {
            options.arguments = self.test.arguments;
            options.first = self.test.first;
            options.environment = self.test.environment;
        }
        let mut failed = t!("terminal.no_shell").into_owned();
        for folder in folders.into_iter().flatten() {
            options.folder = folder;
            match Terminal::start(&options, say.clone()) {
                Ok(terminal) => return Ok(terminal),
                Err(err) => {
                    log::warn!("the terminal's shell doesn't start: {err}");
                    failed = why(&err, &options.shell.program);
                }
            }
        }
        Err(failed)
    }
}

/// What to tell the user of a shell that didn't start.
fn why(err: &StartError, program: &Path) -> String {
    let name = program.file_name().unwrap_or_default().to_string_lossy();
    t!("terminal.not_started", name = name, error = err).into_owned()
}

/// The folder the terminal's console is unpacked to: `console` among Arke's files.
fn console() -> Option<PathBuf> {
    // Tests leave the user's alone. One folder for all of them, as it stays in use.
    if cfg!(test) {
        return Some(std::env::temp_dir().join("arke-test-console"));
    }
    crate::paths::local_dir().map(|dir| dir.join("console"))
}

/// The file through which a terminal is told where to go: one of its own.
fn go_file() -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let dir = std::env::temp_dir().join("Arke");
    if let Err(err) = std::fs::create_dir_all(&dir) {
        log::warn!("the folder for the terminal's file can't be made: {err}");
    }
    let number = NEXT.fetch_add(1, Ordering::Relaxed);
    dir.join(format!("terminal-{}-{number}.txt", std::process::id()))
}
