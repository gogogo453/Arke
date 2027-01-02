// Copyright (C) 2026 gogogo453
// SPDX-License-Identifier: AGPL-3.0-only

//! The shell: where PowerShell is, and how it is started so that it tells Arke what it does
//! (`shell/integration.ps1`).

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use crate::keys::Held;

/// A PowerShell found on this computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shell {
    /// Its full path: a bare name could start a program of the folder being shown.
    pub program: PathBuf,
}

/// The shell to start: PowerShell 7, else the Windows PowerShell each Windows has. Reads the
/// registry and the disk, so not from the UI thread.
#[must_use]
pub fn find() -> Option<Shell> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let installed = std::env::var_os("ProgramFiles")
        .map(|dir| PathBuf::from(dir).join(r"PowerShell\7\pwsh.exe"));
    let system = std::env::var_os("SystemRoot")
        .map(|dir| PathBuf::from(dir).join(r"System32\WindowsPowerShell\v1.0\powershell.exe"));
    registered()
        .into_iter()
        .chain(installed)
        .chain(on_path(&path, "pwsh.exe"))
        .chain(system)
        .find(|program| program.is_absolute() && program.is_file())
        .map(|program| Shell { program })
}

/// The places `name` can be in on `path`. Entries that aren't full paths depend on the folder Arke
/// is in, so they are left out.
fn on_path(path: &OsStr, name: &str) -> Vec<PathBuf> {
    std::env::split_paths(path)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(name))
        .collect()
}

/// Where PowerShell 7's installer says it is.
#[cfg(windows)]
fn registered() -> Option<PathBuf> {
    use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
    use windows::core::{PCWSTR, w};
    let mut text = [0_u16; 1024];
    let mut bytes = u32::try_from(size_of_val(&text)).ok()?;
    // SAFETY: the buffer and its size in bytes are valid for the call, which ends the text with a NUL.
    let read = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\pwsh.exe"),
            PCWSTR::null(),
            RRF_RT_REG_SZ,
            None,
            Some(text.as_mut_ptr().cast()),
            Some(&raw mut bytes),
        )
    };
    read.ok().ok()?;
    let end = text.iter().position(|&c| c == 0)?;
    let path = String::from_utf16(&text[..end]).ok()?;
    Some(PathBuf::from(path.trim_matches('"')))
}

#[cfg(not(windows))]
fn registered() -> Option<PathBuf> {
    None
}

/// The environment variables the script reads, and removes.
pub(crate) const TOKEN: &str = "ARKE_TERMINAL_TOKEN";
pub(crate) const GO: &str = "ARKE_TERMINAL_GO";
pub(crate) const LETTERS: &str = "ARKE_TERMINAL_LETTERS";

/// The key that takes the shell to the folder in its file (Ctrl+Alt+Shift+F12, as the script has it).
pub(crate) const GO_KEY: &[u8] = b"\x1b[24;8~";

/// Keys Windows 10's console has no bytes for, or takes for others. At the prompt they are sent as
/// keys nobody presses (Ctrl+Alt+Shift with F9 to F11), to which the script binds their functions.
pub(crate) fn prompt_key(key: &str, held: Held) -> Option<&'static [u8]> {
    match (key, held.ctrl, held.alt, held.shift) {
        ("enter", false, false, true) => Some(b"\x1b[20;8~"),
        ("backspace", true, false, false) => Some(b"\x1b[21;8~"),
        ("space", true, false, false) => Some(b"\x1b[23;8~"),
        _ => None,
    }
}

/// The letters the installed keyboard layouts have on the keys of A to Z, where they aren't Latin:
/// pairs of the layout's letter and the Latin one, with spaces between. Where two layouts have a
/// letter on different keys, the first layout's counts.
#[cfg(windows)]
pub(crate) fn letters() -> String {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetKeyboardLayoutList, HKL, MAPVK_VK_TO_VSC, MapVirtualKeyExW, ToUnicodeEx,
    };
    /// Leaves the keyboard's state as it is.
    const UNCHANGED: u32 = 1 << 2;
    let mut layouts = [HKL::default(); 32];
    // SAFETY: the list is written within its length during the call only.
    let count = unsafe { GetKeyboardLayoutList(Some(&mut layouts)) };
    let count = usize::try_from(count).unwrap_or_default();
    let mut pairs: Vec<(char, char)> = Vec::new();
    for &layout in layouts.iter().take(count) {
        for latin in 'a'..='z' {
            let key = u32::from(latin.to_ascii_uppercase());
            // SAFETY: a plain lookup by numbers.
            let scan = unsafe { MapVirtualKeyExW(key, MAPVK_VK_TO_VSC, Some(layout)) };
            let mut text = [0_u16; 4];
            // SAFETY: the key state has the 256 bytes the call reads; the text is written within
            // its length.
            let written =
                unsafe { ToUnicodeEx(key, scan, &[0; 256], &mut text, UNCHANGED, Some(layout)) };
            let letter = char::from_u32(u32::from(text[0]));
            if let (1, Some(letter)) = (written, letter)
                && letter.is_alphabetic()
                && !letter.is_ascii()
                && !pairs.iter().any(|&(known, _)| known == letter)
            {
                pairs.push((letter, latin));
            }
        }
    }
    let pairs: Vec<String> = pairs.iter().map(|(a, b)| format!("{a}{b}")).collect();
    pairs.join(" ")
}

#[cfg(not(windows))]
pub(crate) fn letters() -> String {
    String::new()
}

/// The key `key`, a character the layout in use has, is on a US keyboard ("Ё" is on that of "`"):
/// shortcuts are made for that one. `None` when it is a US one already, or on none of its keys.
#[cfg(windows)]
#[must_use]
pub fn us_key(key: &str) -> Option<&'static str> {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetKeyboardLayout, VIRTUAL_KEY, VK_OEM_1, VK_OEM_2, VK_OEM_3, VK_OEM_4, VK_OEM_5, VK_OEM_6,
        VK_OEM_7, VK_OEM_COMMA, VK_OEM_MINUS, VK_OEM_PERIOD, VK_OEM_PLUS, VkKeyScanExW,
    };
    const LETTERS: &str = "abcdefghijklmnopqrstuvwxyz";
    let mut units = [0; 2];
    let mut characters = key.chars();
    let (Some(character), None) = (characters.next(), characters.next()) else {
        return None;
    };
    if character.is_ascii() {
        return None;
    }
    let &mut [unit] = character.encode_utf16(&mut units) else {
        return None;
    };
    // SAFETY: a plain lookup by a number; thread 0 is the calling one.
    let layout = unsafe { GetKeyboardLayout(0) };
    // SAFETY: likewise, with the layout just given.
    let found = unsafe { VkKeyScanExW(unit, layout) };
    if found == -1 {
        return None;
    }
    // The low byte is the key, the high one the modifiers it takes.
    let key = found.to_le_bytes()[0];
    if key.is_ascii_uppercase() {
        let at = usize::from(key - b'A');
        return LETTERS.get(at..=at);
    }
    Some(match VIRTUAL_KEY(u16::from(key)) {
        VK_OEM_1 => ";",
        VK_OEM_2 => "/",
        VK_OEM_3 => "`",
        VK_OEM_4 => "[",
        VK_OEM_5 => "\\",
        VK_OEM_6 => "]",
        VK_OEM_7 => "'",
        VK_OEM_COMMA => ",",
        VK_OEM_MINUS => "-",
        VK_OEM_PERIOD => ".",
        VK_OEM_PLUS => "=",
        _ => return None,
    })
}

#[cfg(not(windows))]
#[must_use]
pub fn us_key(_: &str) -> Option<&'static str> {
    None
}

/// What the shell is started with. The script goes along as `-Command`, after the profile: a file
/// would be subject to the execution policy, and lifting that would lift it for the user's own
/// commands too. `first` runs before it.
pub(crate) fn arguments(extra: &[String], first: &str) -> Vec<String> {
    let mut arguments = vec!["-NoLogo".to_owned()];
    arguments.extend_from_slice(extra);
    arguments.push("-NoExit".to_owned());
    arguments.push("-Command".to_owned());
    arguments.push(format!("{first}\n{}", script()));
    arguments
}

/// The script without its comments and indents.
fn script() -> String {
    let lines: Vec<&str> = include_str!("shell/integration.ps1")
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .collect();
    lines.join("\n")
}

/// The command line that gives `program` exactly `arguments`, by the rules of Microsoft's C
/// runtime (which .NET follows too).
pub(crate) fn command_line(program: &Path, arguments: &[String]) -> OsString {
    let mut line = OsString::from("\"");
    line.push(program);
    line.push("\"");
    for argument in arguments {
        line.push(" ");
        line.push(quoted(argument));
    }
    line
}

fn quoted(argument: &str) -> String {
    if !argument.is_empty() && !argument.contains([' ', '\t', '\n', '"']) {
        return argument.to_owned();
    }
    let mut out = String::from("\"");
    let mut backslashes = 0;
    for c in argument.chars() {
        if c == '\\' {
            backslashes += 1;
            continue;
        }
        // Backslashes count double only before a quote, which takes one more.
        let times = if c == '"' {
            backslashes * 2 + 1
        } else {
            backslashes
        };
        out.extend(std::iter::repeat_n('\\', times));
        backslashes = 0;
        out.push(c);
    }
    out.extend(std::iter::repeat_n('\\', backslashes * 2));
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments_are_quoted_as_the_c_runtime_reads_them() {
        for (argument, wanted) in [
            ("-NoExit", "-NoExit"),
            ("", "\"\""),
            ("a b", "\"a b\""),
            (r#"say "x""#, r#""say \"x\"""#),
            (r"C:\a b\", r#""C:\a b\\""#),
            (r#"\" \\"#, r#""\\\" \\\\""#),
            ("a\nb", "\"a\nb\""),
        ] {
            assert_eq!(quoted(argument), wanted, "{argument:?}");
        }
    }

    #[test]
    fn the_script_fits_a_command_line() {
        let script = script();
        assert!(!script.contains("\n#"), "{script}");
        // 32,767 characters for the whole line, with room for the program's path.
        let line = command_line(Path::new("pwsh.exe"), &arguments(&[], ""));
        assert!(line.len() < 16_000, "{}", line.len());
    }

    #[test]
    #[cfg(windows)]
    fn only_full_paths_are_looked_in() {
        let places = on_path(OsStr::new(r".;C:\a;;b\c;\d;D:\e"), "pwsh.exe");
        assert_eq!(
            places,
            [
                PathBuf::from(r"C:\a\pwsh.exe"),
                PathBuf::from(r"D:\e\pwsh.exe")
            ]
        );
    }

    #[test]
    #[cfg(windows)]
    fn a_shell_is_found() {
        let shell = find().expect("every Windows has a PowerShell");
        assert!(shell.program.is_absolute());
        assert!(shell.program.is_file());
    }
}
