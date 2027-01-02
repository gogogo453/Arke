// Copyright (C) 2026 gogogo453
// SPDX-License-Identifier: AGPL-3.0-only

//! Windows' pseudoconsole (ConPTY), of the newer console Arke brings along or the system's
//! ([`bundled`]).
//!
//! `alacritty_terminal` has a ConPTY of its own, which isn't used: it loads `conpty.dll` by its bare
//! name, so from any folder on `PATH`, and panics when the console can't be made.

mod bundled;

use std::ffi::{OsStr, OsString, c_void};
use std::fs::File;
use std::io;
use std::os::windows::ffi::OsStrExt as _;
use std::os::windows::io::{AsRawHandle as _, FromRawHandle as _, OwnedHandle};

use parking_lot::Mutex;
use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Console::{COORD, HPCON, SetConsoleCtrlHandler};
use windows::Win32::System::Pipes::CreatePipe;
use windows::Win32::System::Threading::{
    CREATE_UNICODE_ENVIRONMENT, CreateEventW, CreateProcessW, DeleteProcThreadAttributeList,
    EXTENDED_STARTUPINFO_PRESENT, GetExitCodeProcess, INFINITE, InitializeProcThreadAttributeList,
    LPPROC_THREAD_ATTRIBUTE_LIST, PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE, PROCESS_INFORMATION,
    STARTF_USESTDHANDLES, STARTUPINFOEXW, SetEvent, UpdateProcThreadAttribute,
    WaitForMultipleObjects,
};
use windows::core::{PCWSTR, PWSTR};

use super::{Size, Start, Started};
use bundled::Api;

/// The pseudoconsole. Closing it ends what runs in it.
pub(crate) struct Console {
    api: Api,
    open: Mutex<Option<HPCON>>,
}

// SAFETY: the handle names a system object, which any thread may use; the lock keeps a resize and
// the close apart.
unsafe impl Send for Console {}
// SAFETY: as above.
unsafe impl Sync for Console {}

impl Console {
    /// Whether it takes characters as key records (`keys::records`). Windows 10's own shows them as text.
    pub(crate) const fn takes_records(&self) -> bool {
        matches!(self.api, Api::Bundled(_))
    }

    pub(crate) fn resize(&self, size: Size) {
        let console = self.open.lock();
        if let Some(console) = *console {
            // SAFETY: made with these functions, and open while the lock is held.
            if let Err(err) = unsafe { self.api.resize(console, coord(size)) } {
                log::warn!("the terminal can't be resized: {err}");
            }
        }
    }

    /// Ends what runs in the console. Waits until its output is read, so the output must be read
    /// meanwhile, and not from the UI thread.
    pub(crate) fn close(&self) {
        let console = self.open.lock().take();
        if let Some(console) = console {
            // SAFETY: the handle was just taken out, so it is closed once and not used any more.
            unsafe { self.api.close(console) };
        }
    }
}

impl Drop for Console {
    fn drop(&mut self) {
        self.close();
    }
}

/// Arke's ends of the console's pipes.
pub(crate) struct Ends {
    pub(crate) input: File,
    pub(crate) output: File,
}

/// The program in the console, and the event that tells to stop waiting for it.
pub(crate) struct Process {
    process: OwnedHandle,
    stop: OwnedHandle,
}

impl Process {
    /// Waits until the program ended, which gives its exit code, or until [`Self::stop`].
    pub(crate) fn wait(&self) -> Option<u32> {
        let handles = [handle(&self.process), handle(&self.stop)];
        // SAFETY: both handles are open for as long as `self`.
        let woken = unsafe { WaitForMultipleObjects(&handles, false, INFINITE) };
        if woken != WAIT_OBJECT_0 {
            return None;
        }
        let mut code = 0;
        // SAFETY: the process handle is open, and `code` is written during the call only.
        unsafe { GetExitCodeProcess(handle(&self.process), &raw mut code) }.ok()?;
        Some(code)
    }

    /// Ends [`Self::wait`].
    pub(crate) fn stop(&self) {
        // SAFETY: the event is open for as long as `self`.
        if let Err(err) = unsafe { SetEvent(handle(&self.stop)) } {
            log::warn!("the terminal can't be told to end: {err}");
        }
    }
}

fn handle(owned: &OwnedHandle) -> HANDLE {
    HANDLE(owned.as_raw_handle())
}

const fn coord(size: Size) -> COORD {
    // Within `i16` as `Size` keeps it.
    COORD {
        X: size.columns.cast_signed(),
        Y: size.rows.cast_signed(),
    }
}

/// Starts a program in a pseudoconsole of its own.
pub(crate) fn start(start: &Start) -> io::Result<Started> {
    let (console_input, input) = pipe()?;
    let (output, console_output) = pipe()?;
    let api = Api::find(start.console.as_deref());
    // SAFETY: both handles are open, and the console takes copies of them.
    let console = unsafe {
        api.create(
            coord(start.size),
            handle(&console_input),
            handle(&console_output),
        )
    }?;
    let console = Console {
        api,
        open: Mutex::new(Some(console)),
    };
    let process = spawn(&console, start);
    // The console has its own: with these open the output would never end.
    drop((console_input, console_output));
    let process = match process {
        Ok(process) => process,
        Err(err) => {
            // Nobody reads the output, and closing the console would wait for that.
            drop(output);
            return Err(err);
        }
    };
    // SAFETY: plain creation of an event that nothing else names.
    let stop = unsafe { CreateEventW(None, true, false, PCWSTR::null()) }?;
    Ok(Started {
        console,
        process: Process {
            process,
            stop: owned(stop),
        },
        ends: Ends {
            input: File::from(input),
            output: File::from(output),
        },
    })
}

fn owned(handle: HANDLE) -> OwnedHandle {
    // SAFETY: every caller passes a handle a system call just gave it, which nothing else owns.
    unsafe { OwnedHandle::from_raw_handle(handle.0) }
}

/// A pipe's reading and writing ends. Not inherited by programs Arke starts.
fn pipe() -> io::Result<(OwnedHandle, OwnedHandle)> {
    let (mut read, mut write) = (HANDLE::default(), HANDLE::default());
    // SAFETY: both places are written during the call only.
    unsafe { CreatePipe(&raw mut read, &raw mut write, None, 0) }?;
    Ok((owned(read), owned(write)))
}

/// The list of attributes that puts a new process in a console.
struct Attributes(Vec<usize>);

impl Attributes {
    fn of(console: HPCON) -> io::Result<Self> {
        let mut bytes = 0;
        // Asks for the size only, which is an error by design.
        // SAFETY: with no list, only the size is written.
        let _ = unsafe { InitializeProcThreadAttributeList(None, 1, None, &raw mut bytes) };
        let mut list = vec![0_usize; bytes.div_ceil(size_of::<usize>())];
        let pointer = LPPROC_THREAD_ATTRIBUTE_LIST(list.as_mut_ptr().cast());
        // SAFETY: the buffer has the size the system asked for, aligned as a pointer.
        unsafe { InitializeProcThreadAttributeList(Some(pointer), 1, None, &raw mut bytes) }?;
        let this = Self(list);
        // SAFETY: the list is initialized; for this attribute the value is the handle itself.
        unsafe {
            UpdateProcThreadAttribute(
                pointer,
                0,
                PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize,
                Some(console.0 as *const c_void),
                size_of::<HPCON>(),
                None,
                None,
            )
        }?;
        Ok(this)
    }

    const fn pointer(&mut self) -> LPPROC_THREAD_ATTRIBUTE_LIST {
        LPPROC_THREAD_ATTRIBUTE_LIST(self.0.as_mut_ptr().cast())
    }
}

impl Drop for Attributes {
    fn drop(&mut self) {
        // SAFETY: `of` only gives out initialized lists.
        unsafe { DeleteProcThreadAttributeList(self.pointer()) };
    }
}

fn spawn(console: &Console, start: &Start) -> io::Result<OwnedHandle> {
    let Some(console) = *console.open.lock() else {
        return Err(io::ErrorKind::BrokenPipe.into());
    };
    let mut attributes = Attributes::of(console)?;
    let mut info = STARTUPINFOEXW::default();
    info.StartupInfo.cb = u32::try_from(size_of::<STARTUPINFOEXW>()).unwrap_or_default();
    // No handles: else the shell would write to Arke's own output, where that leads somewhere.
    info.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    info.lpAttributeList = attributes.pointer();
    let program = system_text(start.program.as_os_str())?;
    let folder = system_text(start.folder.as_os_str())?;
    let mut command_line = system_text(&start.command_line)?;
    let environment = environment(std::env::vars_os(), &start.environment)?;
    // Whether Ctrl+C is ignored is inherited, and whoever started Arke may have set that.
    // SAFETY: no handler is passed; Arke has no console that could send it Ctrl+C.
    let _ = unsafe { SetConsoleCtrlHandler(None, false) };
    let mut process = PROCESS_INFORMATION::default();
    // Not in a job: what is started from the terminal outlives it.
    // SAFETY: every pointer is to a NUL-ended buffer that outlives the call, and the startup info
    // says by its size that the attribute list is there.
    unsafe {
        CreateProcessW(
            PCWSTR(program.as_ptr()),
            Some(PWSTR(command_line.as_mut_ptr())),
            None,
            None,
            false,
            EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT,
            Some(environment.as_ptr().cast()),
            PCWSTR(folder.as_ptr()),
            &raw const info.StartupInfo,
            &raw mut process,
        )
    }?;
    drop(owned(process.hThread));
    Ok(owned(process.hProcess))
}

/// NUL-ended text for the system; text with a NUL of its own would be cut there.
fn system_text(text: &OsStr) -> io::Result<Vec<u16>> {
    let mut wide: Vec<u16> = text.encode_wide().collect();
    if wide.contains(&0) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    wide.push(0);
    Ok(wide)
}

/// The environment block: `own` with `changes` made, in the order Windows wants.
fn environment(
    own: impl Iterator<Item = (OsString, OsString)>,
    changes: &[(String, Option<String>)],
) -> io::Result<Vec<u16>> {
    let replaced = |name: &OsStr| changes.iter().any(|(n, _)| name.eq_ignore_ascii_case(n));
    let mut vars: Vec<(OsString, OsString)> = own.filter(|(name, _)| !replaced(name)).collect();
    vars.extend(
        changes
            .iter()
            .filter_map(|(name, value)| Some((name.into(), value.as_ref()?.into()))),
    );
    vars.sort_by_cached_key(|(name, _)| name.to_ascii_uppercase());
    let mut block = Vec::new();
    for (mut entry, value) in vars {
        entry.push("=");
        entry.push(value);
        block.extend(system_text(&entry)?);
    }
    if block.is_empty() {
        block.push(0);
    }
    block.push(0);
    Ok(block)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_environment_is_arkes_with_the_changes() {
        let own = [
            ("b", "1"),
            ("Path", "x"),
            ("WT_SESSION", "y"),
            ("=C:", r"C:\z"),
        ];
        let own = own.map(|(n, v)| (OsString::from(n), OsString::from(v)));
        let changes = [
            ("A".to_owned(), Some("2".to_owned())),
            ("PATH".to_owned(), Some("z".to_owned())),
            ("wt_session".to_owned(), None),
        ];
        let block = environment(own.into_iter(), &changes).unwrap();
        let text = String::from_utf16(&block).unwrap();
        assert_eq!(text, "=C:=C:\\z\0A=2\0b=1\0PATH=z\0\0");
    }
}
