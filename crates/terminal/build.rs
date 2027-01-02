// Copyright (C) 2026 gogogo453
// SPDX-License-Identifier: AGPL-3.0-only

//! Finds out whether Microsoft's console is there to go into Arke. Its two files aren't in the
//! repository: `tools/get-console.ps1` downloads them to `console/`. Nothing is downloaded here.

// A build script stops the build by panicking.
#![expect(clippy::panic, reason = "a wrong file must stop the build")]

use std::fmt::Write as _;
use std::path::Path;

use sha2::{Digest as _, Sha256};

const FOLDER: &str = "console";
const GET: &str = r".\tools\get-console.ps1";

fn main() {
    println!("cargo:rustc-check-cfg=cfg(bundled_console)");
    // The folder and what is in it. Naming a file that isn't there would build anew every time.
    println!("cargo:rerun-if-changed={FOLDER}");
    println!("cargo:rerun-if-changed=build.rs");
    let target = |what: &str| std::env::var(format!("CARGO_CFG_TARGET_{what}"));
    if target("OS").as_deref() != Ok("windows") || target("ARCH").as_deref() != Ok("x86_64") {
        return;
    }
    let sums = std::fs::read_to_string(Path::new(FOLDER).join("SHA256SUMS"))
        .unwrap_or_else(|err| panic!("{FOLDER}/SHA256SUMS: {err}"));
    let mut files = 0;
    for line in sums.lines() {
        let Some((wanted, name)) = line.split_once("  ") else {
            panic!("{FOLDER}/SHA256SUMS: {line:?} isn't a sum and a name");
        };
        let Ok(bytes) = std::fs::read(Path::new(FOLDER).join(name)) else {
            println!(
                "cargo:warning=The terminal will use Windows' own console: {name} isn't in \
                 crates/terminal/{FOLDER}. To get it, run {GET}"
            );
            return;
        };
        let mut sum = String::new();
        for byte in Sha256::digest(&bytes) {
            let _ = write!(sum, "{byte:02x}");
        }
        assert!(
            sum == wanted,
            "crates/terminal/{FOLDER}/{name} isn't the file SHA256SUMS lists. Run {GET}"
        );
        files += 1;
    }
    assert!(files == 2, "{FOLDER}/SHA256SUMS lists {files} files, not 2");
    println!("cargo:rustc-cfg=bundled_console");
}
