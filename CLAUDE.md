# CLAUDE.md — Arke (personal fork)

This repository is a **personal fork** of [Koimsurai/Arke](https://github.com/Koimsurai/Arke), a
Windows file manager in Rust (GPUI). It is built and used only by its owners, on their own computers.
There is no compatibility goal with upstream releases, upstream's update channel or upstream's
installer flow.

**What the fork is for:** our own local features and new functionality on top of upstream's Arke.
New upstream versions are taken by hand, by merging `main` into `custom` when the owner wants them.

**What must not be in it:** anything that updates, installs or signs the app over the network: update
checks, downloads of new versions, signing keys and signature checks for them, silent installs, and
the like. Don't add it, and don't let a merge bring it back. Upstream's features for the user's own
servers and devices (SFTP, FTP, WebDAV, network shares, phones) are not meant by this and stay.

**Branches:**
- `main` is always identical to upstream. **Only the owner updates it.** Never commit to it, merge into
  it, reset, pull or push it.
- `custom` holds our changes. All work happens here (or on a branch made from it).

- Security audit of this fork: **[SECURITY_AUDIT.md](SECURITY_AUDIT.md)**. Read it before touching
  networking, updates, file operations or remote (SFTP/WebDAV) code.
- Upstream's contributor guide still applies to code style and tooling: [CONTRIBUTING.md](CONTRIBUTING.md).

## Standing rules for this fork

1. **No silent installs, ever.** Nothing may install, replace, swap or roll back the application
   binary, or run an installer, without an explicit action by the user for that specific
   version, taken right then (no "install on next quit", no "install when idle").
2. **No forced or background version changes.** The running version changes only when the user
   builds/installs a new build themselves.
3. **No network traffic for updates.** The app has no update check, no download of new versions and no
   update UI. An updater of our own may be added only if the owner explicitly asks for one.
4. **No update signing keys in the app**, upstream's or anyone else's.
5. **Unused upstream code may stay.** Dead code in upstream's files is better than merge conflicts, as
   long as the app never calls it. Don't delete upstream's code or tests just because they are unused.
6. Keep `SECURITY_AUDIT.md` up to date when a finding is fixed or a new risk is introduced.
7. **Copyright headers.** Never put `Copyright (C) 2026 Koimsurai` on a file we wrote. A new file of
   ours starts with `// Copyright (C) 2026 gogogo453` and `// SPDX-License-Identifier: AGPL-3.0-only`
   (`cargo xtask headers` adds them; a test in `tools/xtask/src/headers.rs` checks). A file that holds
   code moved from upstream keeps upstream's three header lines, with
   `// Changes: Copyright (C) 2026 gogogo453` below them. Never remove upstream's copyright from
   upstream's code.

## Merging `main` into `custom`

This is the whole instruction for a merge: when the task is to merge upstream or to resolve its
conflicts, follow it without asking for the rules again.

1. **Work only on `custom`.** Check `git branch --show-current` and `git status` first: the owner may have
   started the merge already, and then only the conflicts are left. Otherwise run `git merge main`.
   Take `main` as it is locally; the owner has already brought it up to date.
2. **Keep our functionality.** Never settle a conflict by taking upstream's side of a whole file
   without looking at what we changed in it (`git diff <merge base> custom -- <file>`). The
   "Change log" below says what we changed and why. A file upstream deleted or moved (`UD` in
   `git status`) may hold a change of ours: carry it over to where the code went.
3. **Keep the updater out.** The deleted files (table in "What is removed") show up as modify/delete
   conflicts: keep them deleted. Leave new updater hooks out of code that is otherwise merged: update
   cards and badges, `update_*` settings, `update.*` strings, restarting after an update, silent installer
   flags, keys. Code that merged *without* a conflict can bring them in too, so check it as well.
   That also goes for Arke renaming or swapping its own exe (rule 1), such as `take_name_back`. What
   is left without a caller stays, with `#[expect(dead_code, reason = "...")]` for the lint.
   Look at what upstream changed in the deleted files too (`git diff <merge base> main -- <file>`):
   a fix to install detection belongs in `install_info.rs`, one to quitting in `quit.rs`.
4. **Take upstream's version where we have no changes of our own**, `crates/platform` above all: it is
   identical to upstream.
   `Cargo.lock`: take `main`'s (`git checkout main -- Cargo.lock`), then run `cargo metadata`, which
   puts our dependencies back and drops the updater's.
5. **Remote moves (M2/M3):** look for new callers of `remotes.delete` after a copy. They must go
   through `delete_copied`, or a move can delete originals that weren't fully copied.
6. **New `is_portable()` checks from upstream:** if one guards a change to Windows, use
   `windows_integration::allowed()` there (`git grep -n "is_portable()" -- crates/app/src`).
7. **New uses of `settings.commands` from upstream:** where commands are offered, run or looked up, use
   `settings.all_commands()`, or plugins' commands are missing there
   (`git grep -nE "(settings|s)\.commands\b" -- crates/app/src`).
8. **The terminal:** what closes a window or quits Arke must ask while a command runs in it. In upstream's files that is one
   line each in `workspace/tabs.rs`, `workspace/tabmove.rs`, `workspace/sidebar/actions.rs` (`WindowClose`) and
   `explorer/view/buttons.rs`; quitting asks in our `quit.rs`. A new `window.remove_window()` for a window the user closes
   must be `close_window` instead (`git grep -n "remove_window()" -- crates/app/src`).
   The panel hangs on two lines in `workspace/render.rs` (`over_terminal`, `with_terminal_actions`) and the `terminal` field
   in `workspace.rs`. Dropping files on it hangs on the `Terminal`/`InsertPaths` arms in `explorer/drop_policy.rs`, on `Added::Paths`
   and its arms in `explorer/dnd.rs`, and on an entry in `DROPS` (`tests/source_checks.rs`); inserting the selection's paths on
   `selected_paths` in `explorer/ops.rs`, which upstream builds only for browsers: keep it without that `cfg`.
   If upstream upgrades GPUI, try typing Cyrillic, AltGr and Ctrl+W in the terminal.
   Tell the owner if NuGet has a newer stable console than `crates/terminal/console/VERSION`; take it only if they want it.
9. **Check the result:**
   - Nothing of ours is lost: for each file changed on both sides, compare our changes before
     (`git diff <merge base> custom -- <file>`) and after (`git diff main -- <file>`). They may differ
     only where upstream rewrote code that we removed.
   - These two must print nothing:
     ```
     git ls-files -- "crates/app/src/update*.rs" crates/app/src/platform/http.rs crates/app/src/platform/linux/http.rs crates/app/src/tests/quiet_update.rs crates/app/src/workspace/update_page.rs
     git grep -nE "(windows|linux|platform)::http|get_resumed_via|get_text_via|HttpError|set_update\(|updates_dir" -- crates/app
     ```
   - This may print only comments (today: `quit.rs`, `settings.rs`):
     ```
     git grep -niE "api\.github\.com|releases\.atom|releases/download|minisig|VERYSILENT|SUPPRESSMSGBOXES|update_(quiet|route|sig|auto|channel)|UpdateState" -- crates/app/src
     ```
   - `git diff main --stat -- crates/platform` prints nothing, unless we have since changed that crate
     on purpose.
   - `cargo fmt --check`, `cargo lint`, `cargo test -p xtask` and the tests in "Build & test", without the
     Recycle Bin ones.
10. Update `SECURITY_AUDIT.md` if the merge touches a finding, and add an entry to the "Change log".
11. **Commit or push only when the owner asks.** Tell them what was left out of upstream's changes, which
   tests fail and why, and what was not checked.

## Build & test (Windows)

- Build: `cargo build --release` (the binary is `target/release/arke.exe`). A plain cargo build
  leaves `ARKE_RELEASES_REPO` empty. Since the update mechanism was removed, that variable only
  decides where "Report a problem" / "Suggest an idea" open a GitHub issue form (§ "What remains").
- **The owner's own copy:** `.\tools\build-portable.ps1` builds the release into
  `dist/arke-portable`, always the same path, because the owner's shortcut points there. It replaces
  only `arke.exe`, `arke.previous.exe` and `README.md` (template: `packaging/portable/README.md`)
  and waits for the owner to close a running Arke. `dist/arke-portable/data` holds the owner's
  **live settings**: never delete `dist` or run `git clean` with `-x` or `-X`. Windows may also have
  shortcuts and the folder registration pointing at its `arke.exe`.
- **Portable copies and Windows** (`crates/app/src/windows_integration.rs`, ours): a portable copy may
  change Windows (Start menu, startup, folders and Win+E, jump list) only with a file named
  `windows-integration` next to its exe. Code that asks "may this copy change Windows?" calls
  `windows_integration::allowed()`; `paths::is_portable()` stays for where files are kept, the search
  service (off in every portable copy) and the uninstaller.
- **Plugins** (`crates/app/src/plugins.rs`, ours; [docs/plugins.md](docs/plugins.md)): programs of their own in the
  `plugins` folder next to the settings, off until turned on. Code that offers or looks up the user's commands
  calls `settings.all_commands()`, which has the plugins' too; `settings.commands` is only for editing and storing
  the user's own.
- **Built-in terminal** (`crates/terminal`, `crates/app/src/terminal.rs` and `terminal/`, `workspace/terminal_panel.rs`, ours;
  [docs/terminal.md](docs/terminal.md)): a PowerShell in a panel. Its tests (`cargo test -p arke-terminal`, `tests::terminal`)
  start a real shell, without the profile and with PSReadLine's history and zoxide's database kept out of it: never let a
  test shell write to the owner's. Microsoft's newer console is inside the exe. Its two files are not in
  git (the owner's wish; never commit them): `tools/get-console.ps1` downloads the version pinned in `crates/terminal/console`
  when it isn't there. Run it before building or testing. Change the version only when the owner asks.
- `cargo xtask build` (upstream's packaging) still works and still reads `repo` from
  `release.toml` (`Koimsurai/Arke`). It no longer affects updates, only the issue-form links.
- Tests: `cargo test -p arke-app` (large GPUI build). The `arke-remote` crate's tests alone need
  `--features arke-core/test-support` (normally unified in by the app):
  `cargo test -p arke-remote --features arke-core/test-support`.
- CI runs the app tests with `cargo nextest` (one process per test). Under plain `cargo test`,
  about 90 GPUI tests fail because they share process-wide globals, and they pass when run alone
  (`<test exe> --exact <name>`). Use nextest, or rerun failures one by one, before calling a
  failure real (nextest isn't installed on the owner's PC). `platform::windows::shortcut_tests::a_shortcut_to_a_server_is_read` needs a
  reachable network path and fails on machines without one.
- Lint like CI: `cargo lint` (alias for `clippy --workspace --all-targets -- -D warnings`) and
  `cargo fmt --check`.
- **Do not run tests that use the real Recycle Bin unless the user asks for it.** They are upstream's
  and stay in the code. This also covers ones that are not `#[ignore]`d, so don't run the whole
  `arke-platform` suite: run only the tests related to the change, or leave these out with
  `cargo test -p arke-platform -- --skip recycl --skip undo_puts_moved_renamed_and_recycled_items_back`.
  Four of them (`recycle_progress_counts_only_the_selected_items`,
  `recycle_keeps_going_and_names_what_failed`, `recycling_a_folder_with_unrecyclable_names_says_why`,
  `long_paths_recycle_and_undo_by_their_real_names`) always fail on the owner's PC: Windows asks to
  confirm each recycle there, and nobody answers the dialog. That is not a bug in Arke.
- Tests marked `#[ignore]` that use the **real Recycle Bin** can permanently evict your oldest bin
  items if the bin is full. Don't run `--ignored` on a machine whose bin you care about.

---

## Removal of the auto-update and silent-install mechanism (SECURITY_AUDIT.md M1)

### Why

Audit finding **M1**: release builds made with the project's tooling checked
`api.github.com/repos/Koimsurai/Arke/releases` about once an hour (auto-update was **on by
default**). They downloaded new versions in the background and **installed them silently** at the
next quit or idle moment. The new exe was swapped in, or the Inno Setup installer was run with
`/VERYSILENT /SUPPRESSMSGBOXES /NORESTART`, with no prompt. Even the manual "Download and update"
button ran the installer silently. The only trust root was **upstream's minisign key**, so a fork
build would have silently replaced itself with upstream's binary.

For a personal fork that we build ourselves, all of this is unwanted: it changes the running
version without consent, trusts a third party's key, and makes background network requests. It is
removed rather than reconfigured. The original code stays available in git history (last commit
with it: see "Restoring" below).

### What is removed

| Component | What it did | Action |
|---|---|---|
| `crates/app/src/update_quiet.rs` | "Quiet updates": background download (resume, retries 1/10/60 min, metered-connection check), then **silent install** when Arke quits, when Windows shuts down, 1 minute after the last window closes, or after 1 idle minute in the background. "Restart now" flow. | **Deleted.** The generic quit plumbing it hosted (`QuitReason`, `quit`, `quit_now`, `quit_noted`, `note_quit`, `ops_running`) moved to `crates/app/src/quit.rs`, with the install-on-quit/idle parts dropped. |
| `crates/app/src/update.rs` (network/install parts) | Release check (GitHub REST API, then the `releases.atom` fallback), channel logic (stable/rc/nightly), release picking per arch/kind, resumable download into `%LOCALAPPDATA%\Arke\updates`, `.minisig` and `.sha256` checks, `install`/`swap_in` (exe → `.old`, `.new` → exe), tarball extraction, `restart`, `run_setup` (silent installer), `watch_setup`, `roll_back`, `UpdateState` global, hourly `auto_check`, the signed release-notes fetch. | **Deleted.** What remains of the module was renamed `crates/app/src/install_info.rs` (see "What remains"). |
| `crates/app/src/update_route.rs` | User-configurable mirror prefix or HTTP proxy for update downloads, with fallback to GitHub. | **Deleted.** |
| `crates/app/src/update_sig.rs` | Minisign verification of downloads and notes against the built-in upstream key `RWTaWSr3…` (trusted comment binds file name and version). | **Deleted**, along with the `minisign-verify` (and dev `minisign`) dependency of `arke-app`, and `minisign-verify` from the workspace `Cargo.toml`/`Cargo.lock`. `minisign` stays for `tools/xtask`. |
| `crates/app/src/platform/http.rs`, `platform/linux/http.rs`, `platform/unported.rs` `http` stub | HTTPS GET helpers (WinHTTP; ureq on Linux) used **only** by the updater. | **Deleted.** The download client behind them in `arke-platform` (`http.rs`, `windows/http.rs`, `linux/http.rs`) stays exactly as upstream has it, as **dead code on purpose**: it avoids merge conflicts. The app must never call it. WebDAV has its own transport (`arke-remote`'s `http.rs`; `linux/dav.rs`). |
| After-update restart handoff (`--after-update` argument, `mark_just_updated`, `wait_for_previous`, the start-location override after an update, `clean_up_old` of `arke.exe.old`) | Let the new exe wait for the old one, restore tabs, and clean up the swapped-out binary. | **Deleted.** Start location is now always the user's setting. `--after-update [pid]` is still *accepted and ignored* (`cli::AFTER_UPDATE_ARG`) so an installer run with `/LAUNCH`, or an old taskbar pin, isn't taken for a folder; a pid of 0 still marks a start from Setup. |
| Localized changelog download (`whats_new::fetch_localized_changelog`) | Fetched `arke-<ver>-changelog.<lang>.md(.minisig)` from GitHub for the What's new page. | **Deleted.** What's new shows the changelog compiled into the exe (unchanged). |
| What's new "available update" view | Showed the notes of a found-but-not-installed release. | **Deleted.** |
| Settings › About › Updates UI (`workspace/update_page.rs`) | Channel picker, "Update automatically" toggle, "Check now", "Download and update", "Restart now", download-route row and its text box, sidebar "Restart to update" badge, rail dot, corner "update available" notice card, tray "update available" item, welcome-tip suppression while an update was pending. | **Deleted.** The About › Updates card now only states that this build never checks for, downloads or installs updates (`update.removed`). `open_url` and the plain `button` helper moved to `crates/app/src/workspace/links.rs`. The tray's `TrayCommand::Update` arm is a no-op and `set_update` is never called, so the item never appears (the slot stays in `arke-platform` as upstream has it, dead code on purpose). |
| Settings keys `update_auto`, `update_channel_choice`, `update_route`, `update_checked`, `update_dismissed` | Persisted updater state. | **Removed from `Settings`.** Old `settings.json` files still load: the values land among the unknown keys (`Settings::other`), are written back unchanged and read by nothing. |
| Updater-only platform helpers in the app (`connection_metered`, `shutting_down`, `set_thread_background_priority`, `wait_for_process` re-exports; Linux/unported stubs) | Metered-connection check, shutdown detection, background download priority, waiting for the old process. | **Removed from the app.** The `arke-platform` crate keeps its implementations on purpose: they are general system helpers, not update code. |
| 46 `update.*` UI strings and `whats_new.not_installed(_tag)` in `crates/app/locales/first_run.yml` | Texts of the removed UI. | **Deleted.** Kept: `update.title`, `update.desc` (What's new header), new `update.removed`. |
| `Stores::UPDATE` redraw flag, `UpdateState`/`Quiet` globals | Redrew windows as the update state changed. | **Deleted** (bit `1 << 10` left unused). |

Not removed (deliberately):
- **`installer/arke.iss`** (Inno Setup script) and `cargo xtask build/publish` tooling. They only
  run when *we* run them. The installer is interactive unless someone passes `/VERYSILENT`
  themselves; Arke no longer does.
- **`tools/xtask` signing commands** (`publish`, `sign-check`, `MINISIGN_SECRET_KEY`) and upstream's
  `.github/workflows/release.yml`. These are build-time tooling that never ships in the exe. They
  are needed if we ever publish our own signed releases (see below).
- **Install-kind detection**: is this copy installed by Setup, Scoop, winget or a Linux package
  manager? It is used by Uninstall, the bug report and the taskbar app ID. It contains no network
  or install logic.

### What remains (update-adjacent, all passive)

- `crates/app/src/install_info.rs`: `installed_by_setup`, `setup_install_at`, `SETUP_UNINSTALLER`,
  `PackageManager` (with `uninstall_command`), `package_manager`, `package_manager_for` and the
  Linux package detection behind them. Read-only facts about the installation. (`Version`,
  `update_command`, `repository_missing` went with the updater: only it used them.)
- `crates/app/src/quit.rs`: `quit`, `quit_now`, `note_quit`, `ops_running`, `QuitReason`
  (`User`, `Other`). Quitting no longer installs anything.
- `build_info::RELEASES_REPO` (from `ARKE_RELEASES_REPO`, set by `cargo xtask build`). It is now used
  only for the GitHub issue-form links of "Report a problem" and "Suggest an idea". Empty disables
  those links (plain `cargo build`).
- What's new after a version change: when *you* install a newer build, Arke shows the bundled
  changelog once (`whats_new.rs`), or a corner "Updated to X" notice. No network.
- `platform::takeover::give_back_on_quit`: a portable copy that opens folders for Explorer hands them
  back when it quits (upstream feature, not an update step; upstream's update-specific branch is out).
- The installer (`installer/arke.iss`, upstream's) sets a running exe aside as `arke.exe.kept`. The
  app no longer cleans that up on start (upstream's updater did); the next Setup or uninstall does.
- `SOURCE_URL` link to upstream's GitHub in About (a plain link, opened only on click). Our own
  repository's address is in `crates/app/src/fork.rs`.

### Restoring the original mechanism (not recommended)

The removed code is in git history. To find the last commit that has it:
`git log --diff-filter=D --oneline -- crates/app/src/update_quiet.rs`; the files exist in that
commit's parent. A straight `git revert` of the removal commit would restore everything, including
the silent install and the trust in upstream's key, so **do not do that** without first applying
the rules at the top of this file.

### Implementing our own updater from this fork's GitHub Releases (only if the owner asks)

Not planned: the fork has no updater on purpose (see "Standing rules"). These are notes for the case
that the owner explicitly asks for one, not a to-do.

Requirements (non-negotiable, see "Standing rules"):
- **User-initiated only.** A "Check for updates" button. An optional *check* (never download) at
  startup may exist only as an explicit opt-in that defaults to off.
- **Show before acting**: version, release notes, source URL, file size, then an explicit
  "Download" and a separate explicit "Install and restart". No install on quit, idle or shutdown,
  and no silent installer flags (`/VERYSILENT`, `/SILENT`, `/SUPPRESSMSGBOXES`): run Setup
  interactively, or swap the exe only while the user waits and watches.
- **No downgrade/rollback without asking**, and no channel switching behind the user's back.

Building blocks to re-add (most can be adapted from the removed code in history):
1. **Release source:** `https://api.github.com/repos/<our-owner>/<our-repo>/releases?per_page=30`.
   Unauthenticated limit: 60 requests/hour/IP, so check on demand only. The `releases.atom` fallback
   had no rate limit. Assets are `arke-<version>[-arm64].exe`, `arke-<version>[-arm64]-setup.exe`
   and `…-linux-x86_64.tar.gz`, as named by `cargo xtask build`.
2. **Our own signing key:** `minisign -G -W` (unencrypted, so CI can use it), the public key in a
   new `KEYS` const (only ours), the secret key as the `MINISIGN_SECRET_KEY` repository secret.
   `cargo xtask publish` already signs every asset with a trusted comment
   `file:<asset> version:<ver>`. Verify **both** the signature and that the comment names the
   requested file and version (prevents substituting an older signed build). Use
   `minisign-verify` with `allow_legacy = false`. A `.sha256` alone is **not** an authenticity
   check.
3. **HTTP:** WinHTTP (system certificate store and proxy), HTTPS only, no certificate overrides.
   The deleted `platform/http.rs` wrapper over `arke_platform::windows::http` is the template.
4. **Download hygiene:** download to `%LOCALAPPDATA%\Arke\updates\<name>.part`, resume with Range,
   verify the signature, rename. Before running or swapping, re-verify while holding the file open
   with `FILE_SHARE_READ` only, so it can't be replaced between check and use (as the old
   `check_download` did).
5. **Install:** for an installed copy, start Setup **interactively** (no silent flags) and let the
   user click through. For a portable exe, copy to `arke.exe.new`, then rename the running exe to
   `.old` and `.new` into place, and keep `.old` for rollback if the new exe fails to start. Do it
   only on the user's click, after any running file operations have finished or after asking.
6. **Release workflow:** `.github/workflows/release.yml` is upstream's and expects upstream's
   secrets and naming. Copy and adapt it, or run `cargo xtask build` + `cargo xtask publish`
   locally with `GITHUB_TOKEN` and `MINISIGN_SECRET_KEY` set. Set `repo` in `release.toml` to our
   fork.

### Architectural considerations and limitations

- **Running-exe replacement on Windows:** a running exe can be renamed but not overwritten or
  deleted, hence the `.old`/`.new` dance and cleanup on the next start. An all-users install in
  `Program Files` needs elevation (UAC) for any swap: route it through Setup instead.
- **Arke may run without a window** (tray/background mode, resident process, shell-host and
  thumb-host child processes, the optional `arke-indexd` service in `%ProgramFiles%\Arke`). An
  updater must stop or restart all of them, and must update `arke-indexd` separately: it runs as
  SYSTEM from Program Files and needs elevation.
- **Package-manager installs** (Scoop, winget, Linux packages) must be updated by the package
  manager. `install_info::package_manager()` detects them, and an updater must stay out of the way
  there.
- **Rate limits and offline use:** the GitHub API is limited per IP. Handle 403/429 and offline
  gracefully without retry loops.
- **Privacy:** an update check reveals the IP, `User-Agent: Arke/<version>` and timing to GitHub.
  Disclose this next to the button.
- **What's new** reads the changelog compiled into the exe. Notes for an *available* release must
  come from the signed notes asset, never from the unsigned release body.

---

## Change log of work done in this fork (by Claude Code)

### 2026-12-13

1. **Security audit:** [SECURITY_AUDIT.md](SECURITY_AUDIT.md). No backdoors or telemetry found.
   Findings M1–M3 (Medium) and L1–L5 (Low).
2. **Fixed M2:** downloads that a move deletes the original after are checked against the listed
   size, fail as `RemoteError::Incomplete` when short, and are flushed to disk (`sync_all`) before
   being renamed into place. Originals are re-`stat`ed and deleted only if unchanged.
   (`crates/remote/src/hub.rs` `download_checked`, `crates/app/src/remote_shell.rs`
   `download_tree`/`copy_between`/`delete_copied`.)
3. **Fixed M3:** remote moves delete only what they copied: files one by one if unchanged, then
   folders innermost first if empty (`Remotes::remove_empty_folder`; SFTP `rmdir`, WebDAV listing +
   `DELETE`). Changed or added items stay and are reported (`error.changed_on_server`).
   Tests are in `crates/remote/src/live_tests.rs`, `remote_shell::tests` and `tests/remote.rs`.
4. **Fixed M1:** removed the auto-update and silent-install mechanism as described above
   (about 6,700 lines of updater code and its tests). New files: `install_info.rs`, `quit.rs`,
   `workspace/links.rs`. New test `tests::whats_new::about_says_there_are_no_automatic_updates`.
   Updater tests (`tests/quiet_update.rs`, the update tests in `update.rs` and
   `tests/whats_new.rs`) went with the code; the install-kind tests moved to `install_info.rs`.
5. Committed on branch `custom`: `fix(remote): keep server originals a move didn't fully copy`
   (M2, M3), `feat!: remove the auto-update and silent-install mechanism` (M1), and these docs.

### 2026-12-27 — merged upstream 0.15.1 (`main` @ `cbfdc017`) into `custom`

1. **Updater kept out.** The updater files upstream changed stay deleted (`update*.rs`,
   `platform/http.rs`, `platform/linux/http.rs`, `workspace/update_page.rs`,
   `tests/quiet_update.rs`). New updater hooks were left out of otherwise merged code: starting again
   after an update landed (`landed_while_resident`, `replaced_program`), waiting for an administrator
   install (`admin_setup_running`, `elevation_declined`), a second start told to stay for an update
   (`STAYS_FOR_UPDATE`/`Answer::Stays`), the update card, dot and restart badge, What's new for an
   available release (`Mode::Available`), the `update_*` settings and the `update.*` strings
   (`first_run.yml` keeps only `update.title`, `update.desc`, `update.removed`, now also in
   vi/it/pl/uk/sk/cs).
2. **M2/M3 protection extended** to what upstream added: FTP servers, phones (MTP) and moves from a
   server into a ZIP (`remote_shell/archive_ops.rs`). `Remotes::download_checked` takes the date,
   the expected size and `durable`; `RemoteError::Incomplete` is upstream's unit variant.
   `remote_shell::Copied` records what a move copied, and `delete_copied` deletes only that.
3. **`tools/xtask` tests follow the removal:** they now assert that no update key is built into Arke
   and that signing or `sign-check` stops without one (so `cargo xtask publish` can't sign until we
   add our own key). `i18n/from_files.tsv` lost the entries of removed strings.
4. **Tests:** all pass except ones that depend on the machine, in crates identical to upstream:
   `arke-core` `a_process_started_meanwhile_…` and `system_libarchive_keeps_unicode_names` (Windows 10's
   libarchive has no built-in xz), `arke-indexd` `the_process_runs_as_background_work`, the network
   shortcut test above, and four `arke-platform` Recycle Bin tests (see "Build & test").

### 2026-12-27 — removed the unused leftovers of the updater

1. `arke-platform` stays **exactly as upstream has it**, even where no caller is left: the HTTPS
   download client (`http.rs`, `windows/http.rs`, `linux/http.rs`), the tray's update slot,
   `paths::updates_dir`, `connection_metered`, `shutting_down`, `set_thread_background_priority`,
   `wait_for_process`. So does `arke-remote`'s WinHTTP layer.
2. App: `Settings::whats_new_previewed` (an old file's value stays among the unknown keys),
   "downloaded updates" in the uninstall list, and the bug report's
   "Arke's download (updates itself)", now "own build (updated by hand)".
3. Kept on purpose: the installer's `/LAUNCH` and `/BACKGROUND` branches, `tools/xtask`
   publish/sign and `.github/workflows` (upstream's, not in the exe), and the ignored
   `--after-update` argument.
4. The steps for the next merge are in "Merging `main` into `custom`" above.

### 2026-12-27 — portable build script

1. New `tools/build-portable.ps1` and `packaging/portable/README.md` (see "Build & test"). The script
   is only run by hand, so standing rule 1 holds.

### 2026-12-27 — Windows integration for portable copies

1. New `crates/app/src/windows_integration.rs`: with a `windows-integration` file next to the exe, a
   portable copy may use the options that change Windows. Each stays off until turned on in Settings
   (the jump list has no switch). Without the file, portable mode is as upstream's. `arke-platform` is
   unchanged.
2. `folder_handler.rs`: `--restore-explorer` and the cleanup at a portable copy's start go by this
   copy's own backup in `data` when it made the registration, else by the one in `%APPDATA%\Arke`.
3. `tools/build-portable.ps1` creates the file unless given `-NoWindowsIntegration`.

### 2026-12-27 — About says this is a fork

Settings › About says under the version that this is an unofficial, modified version of Arke, since
when, and links to our repository (`crates/app/src/fork.rs`, `settings.fork_note`, `settings.fork_link`).
NOTICE and section 5 of the license ask for such a note: keep it when merging, and keep upstream's
copyright line. `TRADEMARK.md`: the fork may keep the Arke name and logo only while we don't publish
builds of it.

### 2026-12-27 — More music formats, read by Arke itself

1. `kind_for_extension` (`crates/core/src/filetype.rs`) also takes `aif`, `oga`, `ape`, `wv`, `mka` and
   `ac3` for audio, so they get the Length and Bitrate columns, the tip, cover art, the music icon,
   `type:audio` and Quick Look (which says so when Windows can't play one).
2. **Must not depend on what is installed on the PC:** new `crates/app/src/audio_file.rs` reads the
   length and bitrate of music with the `lofty` crate (new dependency, MIT/Apache-2.0, Windows only).
   `details_of` in `thumb_host.rs` asks it first, in the `--thumb-host` process, and the system's
   property handlers only for what it can't read (`wma`, `mka`, `ac3`, ADPCM `wav`, videos).
3. New `crates/app/src/explorer/audio_bitrate.rs`, called from `media_details_of` in
   `explorer/preview/load.rs`: for `ogg`, `oga`, `opus`, `ape` and `wv` a bitrate above the file's
   average (size over length) is replaced by that average. Ogg headers name a nominal bitrate, and
   Windows 10 and dBpoweramp give the unpacked sound's (1,411 kbps). `arke-platform` is unchanged.
4. `THIRD_PARTY_LICENSES.md` doesn't have `lofty`, `lofty_attr` and `ogg_pager` yet: run
   `cargo xtask licenses` (needs `cargo-about`) before giving a build to anyone.

### 2027-01-02 — merged upstream 0.15.2 (`main` @ `df732548`) into `custom`

1. **Updater kept out.** The updater files upstream changed stay deleted, and their hooks in `lib.rs`
   and `whats_new_page.rs` were left out. Also not called: upstream's `take_name_back`
   (`platform/windows/exe_follow.rs`, upstream #3043), which renames an Arke left running as
   `arke.exe.kept` by a failed Setup back to `arke.exe` in the background. The next Setup does that.
2. **Carried over:** upstream moved `explorer/markdown_view.rs` to `explorer/preview/`, so our
   `links::open_url` went there. The bitrate fix (`audio_bitrate::corrected`) is in upstream's new
   cache in `preview/load.rs`.
3. **`t!` is the app's own macro now** (`texts.rs`), in scope everywhere: no `use rust_i18n::t;` in
   `crates/app`, a source check refuses it.
4. `tests/source_checks.rs` lists our `windows_integration.rs ALLOWED`, missing since that file was added.
5. **Tests:** the only failures left when run alone are the ones named under 0.15.1 (two
   `arke-core` archive tests, the `arke-indexd` one, the network shortcut). The Recycle Bin tests were not run.

### 2027-01-02 — Plugins, first stage: commands

1. New: `crates/app/src/plugins.rs` (the folder, `plugin.json`, running a command), `explorer/plugin_run.rs` (what
   the answers do in the pane), `workspace/settings_panel/plugins.rs` (Settings › Integration › Plugins),
   `locales/plugins.yml`, `tests/plugins.rs`, `docs/plugins.md` and `examples/plugins/checksums`.
2. A plugin is a separate process that gets the request as JSON on standard input and answers with JSON lines:
   `notice`, `error`, `open`, `select`. Never load plugin code into Arke, and never download or update plugins
   (standing rules 1 and 3).
3. `Settings::plugins` holds the ids turned on. It is neither exported nor imported.
4. In upstream's files only the call sites changed: `settings.commands` became `settings.all_commands()` where
   commands are offered or looked up.
5. Left for later, when a plugin needs it: events (folder or selection changed), and plugins' own preview,
   columns or pages.

### 2027-01-02 — Built-in terminal

1. New crate `crates/terminal` (the pseudoconsole, the emulator around `alacritty_terminal`, the script PowerShell runs, keys)
   and in the app `terminal.rs`, `terminal/`, `workspace/terminal_panel.rs`, `workspace/settings_panel/terminal.rs`,
   `locales/terminal.yml`, `tests/terminal.rs`; colors in `crates/ui/src/theme/terminal.rs`. See [docs/terminal.md](docs/terminal.md).
2. Upstream's files have only hooks: `workspace.rs` (`mod`, `use`, a field), `workspace/render.rs` (two lines), `commands.rs`
   (two commands), `settings.rs` and `settings/read.rs` (one field), `settings_panel.rs` and `registry.rs` (a group, two rows),
   `lib.rs`, `theme.rs`, `tests.rs`, `tests/source_checks.rs` (a list entry), `docs/keyboard.md` (a row), and one line each
   where a window closes (see the merging notes).
3. `SECURITY_AUDIT.md` I10. `crates/platform` and `third_party` are unchanged.
4. `THIRD_PARTY_LICENSES.md` doesn't have `alacritty_terminal`, `vte`, `cursor-icon`, `home`, `miow`, `rustix-openpty` and
   `signal-hook` 0.4 yet either: run `cargo xtask licenses` before giving a build to anyone.
5. Left for later: the list at the end of `docs/terminal.md`.

### 2027-01-02 — The terminal's own console

1. Windows 10's console lost Esc in lazygit (tcell 3 reads the key's release, which comes at once, as part of it). Arke now has
   Microsoft's newer console inside and unpacks it to `console` among its files: `crates/terminal/console`,
   `crates/terminal/src/pty/windows/bundled.rs`. It also hands programs the mouse. Windows' own is the fallback.
2. The owner wants nothing more next to `arke.exe`, so it is inside the exe.
3. Settings › About names the console's version (`settings_panel/terminal.rs` `about_console`, one line in `about.rs`).
4. The files are downloaded for a build, not committed: `tools/get-console.ps1`, called by `tools/build-portable.ps1`; `build.rs`
   of `arke-terminal` checks them and builds without them too, with a warning.
5. `THIRD_PARTY_NOTICES.md` (upstream's file) has a section with the license.

### 2027-01-02 — Paths of files in the terminal

1. Files dropped on the terminal, and the command `terminal_insert_selected` (Alt+\`, a button in the panel), put their paths at the
   prompt, quoted for PowerShell, never with Enter. New: `crates/terminal/src/paths.rs` and `crates/app/src/terminal/drop.rs`. What is
   left out and what happens while a command runs: [docs/terminal.md](docs/terminal.md), "Paths of files".
2. Hooks in upstream's files: `explorer/drop_policy.rs`, `explorer/dnd.rs`, `explorer/ops.rs`, `commands.rs` (one command),
   `tests/source_checks.rs` and `docs/keyboard.md` (see the merging notes). `crates/platform` is unchanged.
3. Pasting at the prompt of Windows PowerShell 5.1 no longer loses Cyrillic capitals (`keys::records`).
4. `SECURITY_AUDIT.md` I10 covers names as input to the shell.
