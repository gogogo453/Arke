// Copyright (C) 2026 gogogo453
// SPDX-License-Identifier: AGPL-3.0-only

//! The pseudoconsole's functions: those of Microsoft's newer console, which Arke has inside
//! (`crates/terminal/console`), or the system's.
//!
//! Windows 10's own console is from 2020. Programs that read keys as a terminal sends them may lose
//! Esc in it, and it doesn't pass on that one asks for the mouse. Windows only starts programs from
//! files, so the newer one is unpacked to a folder of Arke's; without it the system's does.

use std::fs::{File, OpenOptions};
use std::io::{self, Read as _};
use std::os::windows::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};

use parking_lot::Mutex;
use windows::Win32::Foundation::{FreeLibrary, HANDLE, HMODULE};
use windows::Win32::Storage::FileSystem::FILE_SHARE_READ;
use windows::Win32::System::Console::{
    COORD, ClosePseudoConsole, CreatePseudoConsole, HPCON, ResizePseudoConsole,
};
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows::core::{HRESULT, PCSTR, PCWSTR, s};

use crate::CONSOLE_VERSION as VERSION;

const LIBRARY: &str = "conpty.dll";
/// The library looks for it next to itself, and takes Windows' console when it isn't there.
const CONSOLE: &str = "OpenConsole.exe";

/// The files and what is in them, signed by Microsoft. `tools/get-console.ps1` downloads them, and
/// `build.rs` compares them with the list.
#[cfg(bundled_console)]
const FILES: &[(&str, &[u8])] = &[
    (CONSOLE, include_bytes!("../../../console/OpenConsole.exe")),
    (LIBRARY, include_bytes!("../../../console/conpty.dll")),
];
/// They weren't there, or this isn't for x64.
#[cfg(not(bundled_console))]
const FILES: &[(&str, &[u8])] = &[];

/// A function as the library gives it, whatever it takes.
type Found = unsafe extern "system" fn() -> isize;
type Create = unsafe extern "system" fn(COORD, HANDLE, HANDLE, u32, *mut HPCON) -> HRESULT;
type Resize = unsafe extern "system" fn(HPCON, COORD) -> HRESULT;
type Close = unsafe extern "system" fn(HPCON);

/// The newer console's functions.
#[derive(Clone, Copy)]
pub(super) struct Bundled {
    create: Create,
    resize: Resize,
    close: Close,
}

/// Whose functions make a console. One is resized and closed by those it was made with.
#[derive(Clone, Copy)]
pub(super) enum Api {
    System,
    Bundled(Bundled),
}

impl Api {
    /// The newer console's, kept in `folder`, or the system's without a folder or when that fails.
    pub(super) fn find(folder: Option<&Path>) -> Self {
        let Some(folder) = folder else {
            return Self::System;
        };
        match bundled(folder) {
            Ok(functions) => Self::Bundled(functions),
            Err(err) => {
                log::warn!("the terminal uses Windows' own console: {err}");
                Self::System
            }
        }
    }

    /// # Safety
    /// Both handles must be open.
    pub(super) unsafe fn create(
        self,
        size: COORD,
        input: HANDLE,
        output: HANDLE,
    ) -> windows::core::Result<HPCON> {
        match self {
            // SAFETY: the caller keeps the handles open.
            Self::System => unsafe { CreatePseudoConsole(size, input, output, 0) },
            Self::Bundled(functions) => {
                let mut console = HPCON::default();
                // SAFETY: as above; the console is written during the call only.
                unsafe { (functions.create)(size, input, output, 0, &raw mut console) }.ok()?;
                Ok(console)
            }
        }
    }

    /// # Safety
    /// `console` must be one of this one's, and open.
    pub(super) unsafe fn resize(self, console: HPCON, size: COORD) -> windows::core::Result<()> {
        match self {
            // SAFETY: the caller's console is open.
            Self::System => unsafe { ResizePseudoConsole(console, size) },
            // SAFETY: as above.
            Self::Bundled(functions) => unsafe { (functions.resize)(console, size) }.ok(),
        }
    }

    /// # Safety
    /// `console` must be one of this one's, and open. It isn't afterwards.
    pub(super) unsafe fn close(self, console: HPCON) {
        match self {
            // SAFETY: the caller's console is open, and not used any more.
            Self::System => unsafe { ClosePseudoConsole(console) },
            // SAFETY: as above.
            Self::Bundled(functions) => unsafe { (functions.close)(console) },
        }
    }
}

/// The library stays loaded, so its functions stay good. The files stay open: as long as Arke runs,
/// nothing can put others in their place.
struct Loaded {
    functions: Bundled,
    _files: Vec<File>,
}

fn bundled(folder: &Path) -> io::Result<Bundled> {
    static LOADED: Mutex<Option<Loaded>> = Mutex::new(None);
    let mut loaded = LOADED.lock();
    if let Some(loaded) = &*loaded {
        return Ok(loaded.functions);
    }
    let (library, files) = unpack(folder)?;
    let functions = load(&library)?;
    remove_others(folder);
    *loaded = Some(Loaded {
        functions,
        _files: files,
    });
    drop(loaded);
    Ok(functions)
}

/// Puts the files in a folder of their version's in `folder`, unless they are there. Gives the
/// library's path, and the files open so that nobody can write to them.
fn unpack(folder: &Path) -> io::Result<(PathBuf, Vec<File>)> {
    if FILES.is_empty() {
        return Err(io::ErrorKind::Unsupported.into());
    }
    // A relative path would depend on the folder Arke is in.
    if !folder.is_absolute() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let folder = folder.join(VERSION);
    std::fs::create_dir_all(&folder)?;
    let files = (FILES.iter())
        .map(|(name, wanted)| put(&folder.join(name), wanted))
        .collect::<io::Result<_>>()?;
    Ok((folder.join(LIBRARY), files))
}

/// The file at `path` with `wanted` in it, written first if it isn't there or has something else.
fn put(path: &Path, wanted: &[u8]) -> io::Result<File> {
    if let Some(file) = open(path, wanted)? {
        return Ok(file);
    }
    // Under another name first: a second Arke never finds half a file.
    let new = path.with_extension(format!("{}.new", std::process::id()));
    std::fs::write(&new, wanted)?;
    let renamed = std::fs::rename(&new, path);
    if renamed.is_err() {
        let _ = std::fs::remove_file(&new);
    }
    // A second Arke may have been faster, and holds its own.
    match open(path, wanted)? {
        Some(file) => Ok(file),
        None => Err(renamed
            .err()
            .unwrap_or_else(|| io::ErrorKind::InvalidData.into())),
    }
}

/// The file at `path`, if it has exactly `wanted` in it. While it is open nobody can write to it,
/// rename or delete it.
fn open(path: &Path, wanted: &[u8]) -> io::Result<Option<File>> {
    let opened = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ.0)
        .open(path);
    let mut file = match opened {
        Ok(file) => file,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err),
    };
    if file.metadata()?.len() != wanted.len() as u64 {
        return Ok(None);
    }
    let mut found = Vec::with_capacity(wanted.len());
    file.read_to_end(&mut found)?;
    Ok((found == wanted).then_some(file))
}

fn load(library: &Path) -> io::Result<Bundled> {
    let path = super::system_text(library.as_os_str())?;
    // What it needs itself comes from System32 only.
    // SAFETY: the path ends with a NUL and outlives the call; the file is Microsoft's own, as
    // `unpack` checked, and is held open since.
    let module =
        unsafe { LoadLibraryExW(PCWSTR(path.as_ptr()), None, LOAD_LIBRARY_SEARCH_SYSTEM32) }?;
    functions(module).ok_or_else(|| {
        // SAFETY: nothing of the library is used.
        let _ = unsafe { FreeLibrary(module) };
        io::ErrorKind::InvalidData.into()
    })
}

fn functions(module: HMODULE) -> Option<Bundled> {
    // SAFETY: the library is loaded, and the name ends with a NUL.
    let find = |name: PCSTR| unsafe { GetProcAddress(module, name) };
    let create = find(s!("ConptyCreatePseudoConsole"))?;
    let resize = find(s!("ConptyResizePseudoConsole"))?;
    let close = find(s!("ConptyClosePseudoConsole"))?;
    // SAFETY: the type is the one the package's `conpty.h` declares for this name.
    let create = unsafe { std::mem::transmute::<Found, Create>(create) };
    // SAFETY: as above.
    let resize = unsafe { std::mem::transmute::<Found, Resize>(resize) };
    // SAFETY: as above.
    let close = unsafe { std::mem::transmute::<Found, Close>(close) };
    Some(Bundled {
        create,
        resize,
        close,
    })
}

/// Removes other versions' folders, except one that another Arke uses. Only our two files are
/// deleted, and then the folder if nothing else is in it.
fn remove_others(folder: &Path) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        let is_folder = entry.file_type().is_ok_and(|kind| kind.is_dir());
        if !is_folder || entry.file_name() == VERSION {
            continue;
        }
        let old = entry.path();
        // The console first: that one is held by an Arke that uses it, and then both stay.
        let removed =
            [CONSOLE, LIBRARY]
                .iter()
                .all(|name| match std::fs::remove_file(old.join(name)) {
                    Err(err) => err.kind() == io::ErrorKind::NotFound,
                    Ok(()) => true,
                });
        if removed {
            let _ = std::fs::remove_dir(&old);
        }
    }
}

#[cfg(all(test, bundled_console))]
mod tests {
    use super::*;

    #[test]
    fn the_files_are_unpacked_and_kept_as_they_are() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(VERSION).join(CONSOLE);
        let whole = || {
            let (_, files) = unpack(dir.path()).unwrap();
            assert_eq!(files.len(), 2);
            for (name, wanted) in FILES {
                let found = std::fs::read(dir.path().join(VERSION).join(name)).unwrap();
                assert!(found == *wanted, "{name}");
            }
            files
        };
        let files = whole();
        // Open, they can be read and nothing else.
        assert!(std::fs::write(&path, "x").is_err());
        assert!(std::fs::remove_file(&path).is_err());
        drop(files);
        // Others in their place are written anew, also of the same length.
        for other in [b"x".to_vec(), vec![0; FILES[0].1.len()]] {
            std::fs::write(&path, other).unwrap();
            drop(whole());
        }
        let left = std::fs::read_dir(dir.path().join(VERSION)).unwrap().count();
        assert_eq!(left, 2, "nothing half-written stays");
    }

    #[test]
    fn a_place_that_doesnt_do_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("file");
        std::fs::write(&file, "").unwrap();
        assert!(unpack(&file).is_err());
        assert!(unpack(Path::new("console")).is_err());
        assert!(matches!(Api::find(None), Api::System));
    }

    #[test]
    fn only_other_versions_are_removed() {
        let dir = tempfile::tempdir().unwrap();
        let make = |version: &str, names: &[&str]| {
            let folder = dir.path().join(version);
            std::fs::create_dir(&folder).unwrap();
            for name in names {
                std::fs::write(folder.join(name), "").unwrap();
            }
            folder
        };
        let ours = make(VERSION, &[CONSOLE, LIBRARY]);
        let old = make("1.0", &[CONSOLE, LIBRARY]);
        let more = make("1.1", &[CONSOLE, LIBRARY, "mine.txt"]);
        let used = make("1.2", &[CONSOLE, LIBRARY]);
        let held = open(&used.join(CONSOLE), b"").unwrap();
        assert!(held.is_some());
        remove_others(dir.path());
        assert!(ours.join(CONSOLE).exists() && ours.join(LIBRARY).exists());
        assert!(!old.exists());
        assert!(more.join("mine.txt").exists());
        assert!(used.join(LIBRARY).exists());
    }
}
