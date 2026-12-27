// Copyright (C) 2026 Koimsurai
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Whether this copy of Arke may change Windows: the Start menu and startup shortcuts, the taskbar
//! jump list, and opening folders and Win+E in place of File Explorer.
//!
//! Upstream's portable mode turns all of that off (#345). This fork adds a permission for it: a
//! file named `windows-integration` next to `arke.exe`, beside what makes the copy portable. Its
//! settings still stay in the `data` folder, and each option is still a switch of its own in
//! Settings, off until it is turned on. A portable copy without the file changes nothing in Windows,
//! as upstream's. A copy that isn't portable is always allowed, and needs no file.
//!
//! The search service stays off in every portable copy: it installs itself into Program Files and
//! runs as SYSTEM.

use std::path::Path;
use std::sync::OnceLock;

/// Names of the file that allows it (the second for a file Explorer shows without its extension).
const MARKERS: [&str; 2] = ["windows-integration", "windows-integration.txt"];

/// Whether this copy may change Windows. Looked up once per process, like portable mode itself.
pub(crate) fn allowed() -> bool {
    static ALLOWED: OnceLock<bool> = OnceLock::new();
    *ALLOWED.get_or_init(|| allowed_for(crate::paths::portable_dir()))
}

/// The answer for a copy whose portable data folder is `data` (`None`: not portable). Only on
/// Windows does the file count.
fn allowed_for(data: Option<&Path>) -> bool {
    let Some(data) = data else {
        return true;
    };
    cfg!(windows)
        && data
            .parent()
            .is_some_and(|exe_dir| MARKERS.iter().any(|name| exe_dir.join(name).is_file()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_that_is_not_portable_needs_no_file() {
        assert!(allowed_for(None));
    }

    #[cfg(windows)]
    #[test]
    fn a_portable_copy_needs_the_file_next_to_its_exe() {
        for name in MARKERS {
            let dir = tempfile::tempdir().unwrap();
            let data = dir.path().join("data");
            std::fs::create_dir(&data).unwrap();
            assert!(!allowed_for(Some(&data)), "portable alone");

            // In the data folder, or as a folder, it isn't the file.
            std::fs::write(data.join(name), "").unwrap();
            std::fs::create_dir(dir.path().join(name)).unwrap();
            assert!(!allowed_for(Some(&data)));

            std::fs::remove_dir(dir.path().join(name)).unwrap();
            std::fs::write(dir.path().join(name), "").unwrap();
            assert!(allowed_for(Some(&data)), "{name}");
        }
    }
}
