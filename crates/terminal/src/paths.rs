// Copyright (C) 2026 gogogo453
// SPDX-License-Identifier: AGPL-3.0-only

//! Paths written for PowerShell, to be inserted where a command is typed.

/// `path` as one argument of a PowerShell command: as it is where that is safe, else in single
/// quotes, in which nothing but the quote itself means anything. `None` for a name with control
/// characters: a line break would run what is typed, and the path without them is another one.
///
/// What is left bare is letters, digits after the first character, and the few marks a plain path
/// is made of. Everything else is quoted, known to PowerShell or not.
#[must_use]
pub fn path_argument(path: &str) -> Option<String> {
    if path.is_empty() || path.chars().any(char::is_control) {
        return None;
    }
    let starts_plain = path.starts_with(|c: char| c.is_alphabetic() || c == '\\');
    let plain = |c: char| c.is_alphanumeric() || matches!(c, '\\' | '/' | ':' | '.' | '_' | '-');
    if starts_plain && path.chars().all(plain) {
        return Some(path.to_owned());
    }
    let mut out = String::with_capacity(path.len() + 2);
    out.push('\'');
    for c in path.chars() {
        out.push(c);
        if is_quote(c) {
            out.push(c);
        }
    }
    out.push('\'');
    Some(out)
}

/// What PowerShell takes for a single quote: the typographic ones too.
const fn is_quote(c: char) -> bool {
    matches!(c, '\'' | '\u{2018}' | '\u{2019}' | '\u{201a}' | '\u{201b}')
}

#[cfg(test)]
pub(crate) const NAMES: &[(&str, &str)] = &[
    (r"C:\plain\file-1_2.txt", r"C:\plain\file-1_2.txt"),
    (r"C:\", r"C:\"),
    (r"C:\Документы\ёж.txt", r"C:\Документы\ёж.txt"),
    (
        r"C:\АБВГДЕЁЖЗИЙКЛМНОПРСТУФХЦЧШЩЪЫЬЭЮЯҐЄІЇ",
        r"C:\АБВГДЕЁЖЗИЙКЛМНОПРСТУФХЦЧШЩЪЫЬЭЮЯҐЄІЇ",
    ),
    (r"C:\длинннная ААА", r"'C:\длинннная ААА'"),
    (r"\\server\share\a.txt", r"\\server\share\a.txt"),
    (r"\\server\C$\a b", r"'\\server\C$\a b'"),
    (r"C:\a b.txt", r"'C:\a b.txt'"),
    (r"C:\Мои файлы", r"'C:\Мои файлы'"),
    (r"C:\it's", r"'C:\it''s'"),
    ("C:\\a\u{2018}b", "'C:\\a\u{2018}\u{2018}b'"),
    ("C:\\a\u{2019}b", "'C:\\a\u{2019}\u{2019}b'"),
    ("C:\\a\u{201a}b", "'C:\\a\u{201a}\u{201a}b'"),
    ("C:\\a\u{201b}b", "'C:\\a\u{201b}\u{201b}b'"),
    ("C:\\'\u{2019}'", "'C:\\''\u{2019}\u{2019}'''"),
    // Double quotes mean nothing in single ones. Only the typographic ones can be in a name.
    ("C:\\\u{201c}a\u{201d}", "'C:\\\u{201c}a\u{201d}'"),
    (r"C:\$env:TEMP$(1)", r"'C:\$env:TEMP$(1)'"),
    (r"C:\a`nb", r"'C:\a`nb'"),
    (r"C:\a&b", r"'C:\a&b'"),
    (r"C:\a;exit", r"'C:\a;exit'"),
    (r"C:\(a)", r"'C:\(a)'"),
    (r"C:\[a]{b}", r"'C:\[a]{b}'"),
    (r"C:\a,b", r"'C:\a,b'"),
    (r"C:\a#b", r"'C:\a#b'"),
    (r"C:\a%TEMP%", r"'C:\a%TEMP%'"),
    ("C:\\a\u{2013}b\u{a0}c", "'C:\\a\u{2013}b\u{a0}c'"),
    ("C:\\\u{1f600}", "'C:\\\u{1f600}'"),
    ("-Recurse", "'-Recurse'"),
    ("\u{2013}Recurse", "'\u{2013}Recurse'"),
    ("@args", "'@args'"),
    ("1kb", "'1kb'"),
    ("~", "'~'"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_quoted_where_they_need_it() {
        for &(path, wanted) in NAMES {
            assert_eq!(path_argument(path).as_deref(), Some(wanted), "{path:?}");
        }
    }

    #[test]
    fn a_name_that_could_press_keys_has_no_argument() {
        for path in [
            "",
            "C:\\a\nexit",
            "C:\\a\rexit",
            "C:\\a\tb",
            "C:\\a\u{1b}[201~",
            "C:\\a\u{3}",
            "C:\\a\u{7f}",
            "C:\\a\u{85}b",
            "C:\\a\u{9b}b",
        ] {
            assert_eq!(path_argument(path), None, "{path:?}");
        }
    }
}
