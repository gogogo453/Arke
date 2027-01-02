# Security & Reliability Audit — Arke (fork)

| | |
|---|---|
| **Audited revision** | `main` @ `cc56eb5e` (workspace version 0.12.3) |
| **Date** | 2026-12-13 |
| **Scope** | All first-party crates (`crates/*`, `tools/*`), build scripts, workspace/Cargo configuration, `Cargo.lock`, vendored/patched crates in `third_party/` (spot-checked), CI-relevant config |
| **Method** | Static source review (targeted reading + repository-wide pattern searches), RustSec advisory matching against `Cargo.lock`, a targeted run of existing unit tests. No source, dependency or config file was modified. The application was **not** run against real data. |
| **Target platform** | Windows (the app's `build.rs` refuses other targets unless `ARKE_UNPORTED=1`). Linux code paths were only skimmed. |

---

## 1. Executive summary

**Verdict: no backdoors, malware, hidden telemetry or covert data exfiltration were found. The project is reasonably safe to use with real data, with the caveats below. Overall risk: LOW–MEDIUM.**

- **Provenance.** The fork's history is identical to upstream: all 1,401 commits are by the upstream author (`Koimsurai` / `timo9378`) plus one Dependabot commit. The fork has no commits of its own, so this audit is effectively an audit of upstream Arke at `cc56eb5e`.
- **Network.** *(Since the M1 fix, the app starts no network traffic on its own.)* As audited, the only network traffic the app started on its own was the **update check against GitHub**. It runs hourly and is on by default, but only in release builds made with `cargo xtask build`. Everything else (WebDAV/SFTP to servers you add, opening links, bug reports) happens only when you act. There is no analytics, crash upload, usage statistics or "phone home" of any kind.
- **Updates are cryptographically sound.** They are minisign-signed with a pinned key, the signed comment binds the file name and version (no rollback or substitution), and the file is checked again and held locked right before it is installed. **But for a fork this matters (M1):** a binary built with the project's release tooling auto-updates from *upstream's* GitHub releases. Upstream's signed binaries silently replace your build at the next quit. *(Fixed: the updater is removed, see M1.)*
- **File operations are carefully engineered.** Copy, move and recycle go through Windows' own `IFileOperation` engine. The custom fast paths (fast Recycle Bin, same-volume rename, permanent delete) have defensive checks: no replacing, links are never followed, ownership checks on the bin folder, and a record is written before anything moves. Archive extraction is safe against zip-slip, never overwrites, and skips links.
- **The data-loss risks found are in remote (SFTP/WebDAV) *moves*** (M2, M3). The server original is permanently deleted after a download that is not checked for completeness against the expected size, and a folder move re-lists and deletes the whole server folder. Anything added to it while the transfer was running is lost.
- **Dependencies:** 917 crates.io packages, no git or unknown sources, **no known vulnerabilities**. One crate has an "unsound" advisory (`heapless`, inside GPUI) and a few are unmaintained (informational).

**Recommended before relying on it:**
1. ~~If you build release binaries of your fork, turn auto-update off, or point `release.toml` at your own repo with your own signing key (M1).~~ Fixed: the updater is removed (M1).
2. Prefer **copy then delete by hand** over **move** when the source is on an SFTP/WebDAV server, unless you run a build with the M2/M3 fixes (see §4.1).

### Findings at a glance

| ID | Severity | Status | Title |
|---|---|---|---|
| M1 | Medium | **Fixed**: updater removed | Fork release builds silently auto-update to upstream binaries (trust root = upstream signing key) |
| M2 | Medium | **Fixed** | Remote→local/remote moves delete the server original after an unchecked, un-fsynced download |
| M3 | Medium | **Fixed** | Remote folder move deletes items added to the server folder during the transfer |
| L1 | Low | Confirmed | Bug-report button puts diagnostics in a GitHub URL (sent on page load, kept in browser history) |
| L2 | Low | Confirmed | Opt-in SYSTEM index service reveals file *names* outside user profiles regardless of NTFS ACLs |
| L3 | Low | Confirmed (conditional) | External-program templates: crafted file names can inject commands if the configured program is a `.bat`/`.cmd` |
| L4 | Low | Theoretical | Permanent-delete walk is path-based (TOCTOU junction swap) |
| L5 | Low | Confirmed | tar.exe fallback's staging folder name is fixed and removed recursively |
| I1–I10 | Info | — | See §2.3 |

No **Critical** or **High** issues were identified.

---

## 2. Security findings

### 2.1 Backdoors / malicious code — none found

These were checked specifically:

| Area | Result | Evidence |
|---|---|---|
| Build scripts | Benign. They emit env vars (version, channel, commit, release repo), pack changelogs/locales with zlib, embed the Windows resource, and add `/DELAYLOAD` link args. The only process they run is `git rev-parse` (app) and `where.exe fxc.exe` (vendored GPUI shader compile, release only). No network access. | `crates/app/build.rs`, `crates/core/build.rs`, `crates/indexd/build.rs`, `crates/platform/build.rs`, `crates/remote/build.rs`, `third_party/gpui-pre/build.rs`, `third_party/gpui-pre-windows/build.rs` |
| Embedded blobs | Only icons, SVGs, What's-new WebP images and compressed docs/locales generated at build time. No long base64/opaque payloads in source. | pattern scan for `include_bytes!` and long base64 literals |
| Hidden switches | Every `ARKE_*` env var is a test/bench/debug toggle (`ARKE_TEST_*`, `ARKE_NO_TRAY`, `ARKE_THEME`, `ARKE_LANG`, …). None enables network, remote control or privilege. | env-var scan across `crates/` |
| Dynamic code loading | No loading of user-supplied code into Arke. *(As audited there was no plugin system; the fork has one since, whose plugins are processes of their own: I9.)* `LoadLibrary` is limited to System32 (`archiveint.dll`, delay-loaded system DLLs). | `crates/core/src/archive/libarchive.rs:65`, `crates/app/build.rs` (`DELAY_LOADED`) |
| Global keyboard hook | A `WH_KEYBOARD_LL` hook exists only to catch **Win+E** when "open folders in Arke" is on and Windows' direct-launch path is active. The callback records only timestamps and whether Win/E/Shift/Ctrl/Alt were held. **It is not a keylogger.** | `crates/platform/src/windows/e_hook.rs:1-40, 688-760, 384-404` |
| Antivirus enumeration | `WSCProductList` is read **only** to fill the user-initiated bug report (see L1). | `crates/platform/src/windows/diagnostics.rs:65-95`, `crates/app/src/workspace/report_page.rs:257` |
| TLS | No certificate-validation bypass anywhere (no `SECURITY_FLAG_IGNORE_*`, no `danger_accept_*`). WinHTTP uses the system store. Linux uses rustls + platform verifier. | repository-wide search; `crates/remote/src/http.rs` |

### 2.2 Vulnerabilities and risky behaviour

#### L2 — Index service reveals file names outside profiles regardless of ACLs (Low, confirmed)
- **Where:** `crates/indexd/src/server.rs:306-332`, `crates/indexd/src/changes.rs:77-120` (`Privacy::allows`), `crates/indexd/src/install.rs:1-10`
- **What:** `arke-indexd` is an **opt-in** Windows service running as SYSTEM. It reads the NTFS MFT/USN journal and streams file listings to the users named at install. The privacy filter hides other users' profile folders (`C:\Users\<other>\…`). Anything outside `C:\Users` is listed whatever its NTFS permissions say: other drives, `C:\ProgramData`, folders whose ACL denies listing to you, and so on. MFT enumeration bypasses directory-list permissions.
- **Impact:** Only on multi-user PCs, and only file/folder **names** (never contents) are revealed to the allowed users. Single-user PCs are unaffected.
- **Hardening present (good):** the binary is copied to `%ProgramFiles%\Arke` and the service path is quoted (`install.rs:346`). It is demand-start, privileges are reduced to `SeChangeNotifyPrivilege`, and the pipe ACL grants only SYSTEM and the allowed SIDs. It uses `FILE_FLAG_FIRST_PIPE_INSTANCE` and `PIPE_REJECT_REMOTE_CLIENTS`, and clients are impersonated at identification level only.
- **Recommendation:** Leave the service uninstalled on shared machines, or extend `Privacy` to check the client's access (e.g. `AccessCheck` against each directory's security descriptor, cached per directory).

#### L3 — External program templates and batch files (Low, confirmed but conditional)
- **Where:** `crates/app/src/external.rs:25-30, 606-636`; `crates/app/src/platform/windows.rs:2120-2128` (`Command::new(program).raw_arg(args)`)
- **What:** In the optional "External copy program" and "External preview program" settings, paths are quoted and `"` is refused. That is correct for programs started directly with `CreateProcess`. If the user configures a **`.bat`/`.cmd`**, Windows runs it through `cmd.exe`, and `raw_arg` bypasses Rust's batch-file escaping. A file named e.g. `x&calc.exe&.txt` (a legal name, which could come from an archive, a download or a server) would then run a command when it is handed to the template.
- **Impact:** Command execution as the user. It requires the user to have configured a batch-file wrapper.
- **Recommendation:** Refuse `.bat`/`.cmd` (and anything that isn't a PE executable) as the template program, or refuse paths containing `&|<>^%!` when the program is a script.

#### L1 — Bug report sends diagnostics through a URL (Low, confirmed; user-initiated)
- **Where:** `crates/app/src/workspace/report_page.rs:237-271` (`compose`), `292-345` (`issue_url`), `crates/app/src/workspace/update_page.rs:465-483`
- **What:** "Report a problem" builds a GitHub new-issue URL and opens it in the browser. The `log=` query parameter carries the Windows version, a settings summary, shell-integration state, installed security products, disk list and the tail of the log, up to about 7.5 KB. File names are scrubbed (`crates/core/src/scrub.rs`) and volume labels can be masked. The content still reaches github.com **as soon as the page loads, before you press Submit**, and stays in browser history and sync.
- **Recommendation:** Review the text first (it is also copied to the clipboard). Upstream could fill only version/arch in the URL and leave the log for the user to paste.

#### L4 — Permanent-delete tree walk is path-based (Low, theoretical)
- **Where:** `crates/platform/src/windows/purge.rs:1-19, 371-412`, `crates/platform/src/windows/purge/walk.rs:248-275`
- **What:** Shift+Delete and "empty bin" use a custom parallel walk. Links are correctly removed as links (`NAME_SURROGATE` reparse tags → `Kind::DirLink`). Each folder is re-opened **by path** after it was listed, though. A local attacker who can write inside the tree could swap a sub-folder for a junction between listing and removal and send the deletion elsewhere. This is the same class of race as Rust's own CVE-2022-21658 in `remove_dir_all`.
- **Impact:** It needs a hostile process with write access to the folder being deleted. The impact is larger if the delete runs elevated.
- **Recommendation:** Open directories with `FILE_FLAG_OPEN_REPARSE_POINT` and enumerate/delete relative to the handle (`NtCreateFile` with `RootDirectory`, or `FILE_DISPOSITION_INFO_EX` on handles), checking that each handle is not a reparse point.

#### L5 — Fixed staging-folder name removed recursively (Low, confirmed)
- **Where:** `crates/core/src/archive/bsdtar.rs:375-381, 500-504`
- **What:** The tar.exe fallback (RAR on systems without `archiveint.dll`) extracts into `<dest>\.arke-tar-<pid>` and removes that folder with `remove_dir_all` on drop. `create_dir_all` succeeds if a folder of that exact name already exists, so a pre-existing folder with the same name and PID would be deleted with all its contents.
- **Impact:** Extremely unlikely by accident, but it is unconditional recursive deletion of a path that wasn't verified to be new.
- **Recommendation:** Use `create_dir` (fail if it exists) with a random suffix, or `tempfile::Builder::tempdir_in`.

### 2.3 Informational

| ID | Note | Where |
|---|---|---|
| I1 | **Integration API** (`WM_COPYDATA` and `arke.exe --api`) lets local processes of the same user read window state, open folders, search the index and run commands. Commands flagged `changes_files` are refused. An `open` of a UNC path makes Arke probe `\\host\share`, which can send NTLM credentials to that host. A local process is already required. | `crates/app/src/api.rs:532-610, 692-710` |
| I2 | **Single-instance pipe** is well protected: DACL `D:P(A;;GA;;;SY)(A;;GA;;;<user SID>)`, `PIPE_REJECT_REMOTE_CLIENTS`, client SID must equal the owner. | `crates/app/src/platform/windows/pipe.rs:90-135` |
| I3 | **Third-party code via the shell.** Thumbnails, property handlers and context-menu verbs come from installed shell extensions, as in Explorer. They run in child "host" processes (`--thumb-host`, shell host) under a job object, which limits crash and hang impact but is not a sandbox. | `crates/app/src/thumb_host.rs:1-20`, `crates/app/src/shell_host.rs` |
| I4 | **Elevation** uses `ShellExecuteEx("runas")` and the elevated `IFileOperation` (`FOFX_REQUIREELEVATION`) with `FOF_WANTNUKEWARNING` for recycles. No custom elevated broker accepts commands from unelevated code. | `crates/platform/src/windows.rs:172-215`, `crates/platform/src/windows/fileops/engine.rs:615-630` |
| I5 | **System integration** is opt-in. "Open folders in Arke"/Win+E (registry verb plus the hook above), autostart (default **off**, `settings.rs:1410`), and "Get access permanently" (adds an ACE to a folder's DACL after UAC, as Explorer's "Continue" does: `crates/platform/src/windows/folder_access.rs`). A portable copy may use the options that change Windows only with a `windows-integration` file next to its exe (this fork, `crates/app/src/windows_integration.rs`); the search service stays off there. Uninstall reverts takeover and removes `%LOCALAPPDATA%\Arke` and optionally `%APPDATA%\Arke`, guarded by `check_folder` (the name must be `Arke`, never a profile or root). | `crates/app/src/uninstall.rs:300-330, 382-400, 628-646` |
| I6 | **Credentials.** SFTP/WebDAV passwords are kept in Windows Credential Manager under an `Arke:` prefix. SSH host keys are TOFU in Arke's own `known_hosts`. Changed keys are refused and host certificates rejected. WebDAV refuses Basic auth over plain HTTP except to loopback or a per-location opt-in. Redirects never go https→http and never forward credentials to another host. | `crates/remote/src/creds.rs`, `crates/remote/src/known_hosts.rs`, `crates/remote/src/sftp.rs:75-96`, `crates/remote/src/dav.rs:5-6, 255-270`, `crates/remote/src/redirect.rs:1-7` |
| I7 | **Previews do not fetch remote content.** Markdown images load only from the document's folder (no `http(s)://`, no UNC, no absolute paths). Office XML is read without DTD or entity expansion (quick-xml). | `crates/app/src/explorer/preview/load.rs` (`markdown_picture`), `crates/app/src/explorer/preview/markdown.rs` |
| I8 | **Stale doc comment.** `update.rs:499` and `update_quiet.rs:4-6` say downloads are "verified against SHA-256". The real check is the minisign signature (`update.rs:556-571`), which is stronger. | — |
| I9 | **Plugins** (this fork, added 2027-01-02). A plugin is a program the user puts in the `plugins` folder; it runs with all the user's rights, network included, and is **not sandboxed**. Its own process only protects Arke from crashes. Hardening: off until turned on in Settings, started only when one of its commands is used, never turned on by imported settings, nothing downloaded or updated by Arke. Paths go to it as JSON on standard input, never on a command line, so file names can't inject commands into a batch file (compare L3). Its answers can only show a message, open a local folder or select items; message length and line length are limited. Remaining risk: a plugin is trusted by its `id`, so whoever can write to the `plugins` folder can change what an enabled one runs (they could change the settings or a portable `arke.exe` as well). An `open` of a UNC path makes Arke contact that host, as in I1. | `crates/app/src/plugins.rs`, `crates/app/src/explorer/plugin_run.rs`, `docs/plugins.md` |
| I10 | **Built-in terminal** (this fork, added 2027-01-02). A PowerShell with all the user's rights, started only when the panel is opened (or was left open). What it runs is the user's doing; the risk is in what its **output** could make Arke do, since any file printed there may hold escape sequences. Hardening: output can only draw, set the title (plain text, shortened) and report the shell's state. That report decides which folder Arke follows to, and a forged one could send it to `\\host\share` (compare I1), so it must carry a random token of this terminal; the script takes the token out of the environment before anything else starts. The clipboard can't be read or set by output (OSC 52 off both ways), no link is opened. Queries in the output are answered only with numbers (the cursor's place, the kind of terminal, which modes are on), limited in length and number; the title and other text are never sent back to the shell. Pasted text loses its control characters, and more than one line is shown and asked about first. Paths of dropped or selected files (added 2027-01-02) are put at the prompt as text, and a file's name can be anyone's choice: a name with a control character is refused, so none can press Enter, and one with anything but letters, digits and `\ / : . _ -` goes in PowerShell's single quotes, its own quotes doubled, the typographic ones PowerShell also takes included. Nothing is run until the user presses Enter, no file is touched, and a running program gets paths only as a bracketed paste. PowerShell is started by full path, never from the folder shown, and without an execution policy of ours. `alacritty_terminal`'s `tty` module is not used: it loads `conpty.dll` by name alone, from anywhere on `PATH`. Arke has Microsoft's newer console inside (`conpty.dll`, `OpenConsole.exe`, signed by Microsoft; not in the repository: `tools/get-console.ps1` downloads them from NuGet for a build and checks the signatures, and both it and the build compare them with the SHA-256 sums in the repository) and unpacks it among its own files. Each is compared byte by byte with the one inside, held open against changes from then on, and loaded by its full path, with its own dependencies from System32 only. That copy gets no fixes through Windows Update: a fixed version has to be taken by hand, and nothing is downloaded by Arke. The integration API can't reach the terminal. Remaining risk: programs running as the user can read the shell's memory or its environment as it starts, token included; they could do all the rest directly. | `crates/terminal/src`, `crates/app/src/terminal`, `crates/app/src/workspace/terminal_panel.rs`, `docs/terminal.md` |

---

## 3. Network activity

> **Update (2026-12-13):** M1 is fixed by removing the whole auto-update and silent-install mechanism (see M1 in §3 and `CLAUDE.md`). Rows N1–N5 below, and the "Updates replacing the exe" row in §4.2, describe the code *as audited*. None of that code exists any more, so the app starts no network traffic on its own.
>
> **Update (2026-12-27):** upstream 0.15.1 was merged. Its new updater code (choosing a version, waiting for administrator approval, an install held back for a running Arke, the "update available" page and card) was left out, and the merged code was searched for release URLs, silent installer flags and signing keys: none in `crates/`. N6 now also covers **FTP/FTPS**, again only for servers the user adds. Plain `ftp://` is unencrypted: password and files are readable on the way. This was a review of the merge, not a new audit of the 1,427 upstream commits. The updater's download client (`crates/platform/src/windows/http.rs`, `linux/http.rs`) is still in the source as upstream has it, but nothing in the app calls it: the only HTTP code in use is WebDAV's (`crates/remote/src/http.rs`; `crates/platform/src/linux/dav.rs` on Linux).
>
> **Update (2027-01-02):** upstream 0.15.2 was merged. Its changes to the updater were left out, and the same searches again found no release URLs, silent installer flags or signing keys in `crates/app`. Also not used: `take_name_back` (`crates/app/src/platform/windows/exe_follow.rs`), with which Arke renames its own exe back after a failed Setup. Nothing else in the merge starts network traffic. Upstream's build of Arke for browsers (`web/`, `crates/app/src/web*`, `crates/remote/src/sftp_web.rs`) is not part of the Windows exe, and `docs/privacy.md` describes upstream's builds, whose update check this fork doesn't have. This was a review of the merge, not a new audit.

Complete inventory of outbound communication found in first-party code. All HTTP goes through WinHTTP (`crates/platform/src/windows/http.rs`, `crates/remote/src/http.rs`), HTTPS-only for app traffic (`https_url()`), with `User-Agent: Arke/<version>` and no other identifying headers.

| # | Purpose | Trigger | Destination | Data sent | Where |
|---|---|---|---|---|---|
| N1 | **Update check** | **Automatic**: at startup and about hourly (`CHECK_EVERY_SECS = 50*60`) when `update_auto` (default **true**), the build has a releases repo and no package manager owns the install. Also manual. | `api.github.com/repos/<repo>/releases?per_page=30`; fallback `github.com/<repo>/releases.atom` | Standard GET: IP, User-Agent `Arke/<version>`. No identifiers, file names or system data. | `crates/app/src/update.rs:276-297, 1530-1556`, `settings.rs:1396` |
| N2 | Signed release notes | After N1 finds a release | `github.com/<repo>/releases/download/v<ver>/arke-<ver>-notes.md(.minisig)` | As N1 | `update.rs:306-333` |
| N3 | Localized changelog | What's new page in a non-English UI, after an update | `github.com/<repo>/releases/download/v<ver>/arke-<ver>-changelog.<lang>.md(.minisig)` | As N1, plus the UI language implied by the file name | `crates/app/src/whats_new.rs:194-207` |
| N4 | **Update download** | Automatic with auto-update (not on metered connections), else manual | `github.com/<repo>/releases/download/...` (exe/setup/tarball, `.minisig`, `.sha256`) | As N1; HTTP Range for resume | `update.rs:513-592`, `crates/app/src/update_quiet.rs` |
| N5 | Optional download route | Only if the user types a mirror prefix or proxy in Settings › About (empty by default; Arke ships none) | user-chosen mirror/proxy; falls back to GitHub | As N1–N4 | `crates/app/src/update_route.rs:1-15` |
| N6 | WebDAV / SFTP / phones (WPD) | Only locations the user adds and opens | user's servers | Credentials, file listings and contents, as the feature requires | `crates/remote/src/*` |
| N7 | Links | User clicks (About, release page, Markdown links: only `http(s)`/`mailto`) | default browser via `rundll32 url.dll,FileProtocolHandler` | URL only | `update_page.rs:465-483`, `explorer/markdown_view.rs:466-476` |
| N8 | Bug report / idea | User clicks | browser → `github.com/<repo>/issues/new?...` | See **L1** | `report_page.rs:292-349` |
| N9 | Network shares | Browsing `\\server\share`, mapped drives (SMB) | user's servers | normal SMB | OS |

**When N1–N4 are off:** `build_info::RELEASES_REPO` comes from `ARKE_RELEASES_REPO` at build time (`crates/app/build.rs:300-307`). It is **empty for a plain `cargo build`**, which disables all update traffic (`update.rs:278-280`, `1540`). `cargo xtask build` sets it from `release.toml` (`repo = "Koimsurai/Arke"`, `tools/xtask/src/main.rs:1244`).

**Not present:** analytics, telemetry, crash upload, usage statistics, license/activation checks, advertising, remote configuration, or any non-GitHub endpoint. GPUI's HTTP hook is the `NullHttpClient` default; Arke never calls `with_http_client` (`third_party/gpui-pre/src/app.rs:246`). `gpui-pre-http-client` has no transport dependency.

**Local logs:** `%LOCALAPPDATA%\Arke\arke.log` (512 KB rotation) holds paths and errors. It never leaves the machine except through L1. `crates/app/src/crashlog.rs:1-14`.

### M1 — Fork release builds silently auto-update to upstream (Medium, confirmed)
- **Where:** `release.toml:3`, `tools/xtask/src/main.rs:365, 1244`, `crates/app/src/update_sig.rs:18`, `crates/app/src/settings.rs:1396`, `crates/app/src/update.rs:1534-1551`, `crates/app/src/update_quiet.rs:1-20`
- **What:** A fork binary built with the project's tooling (`cargo xtask build`) embeds `Koimsurai/Arke` as its update source and trusts **only** upstream's minisign key. Auto-update is on by default. New releases download in the background and are swapped in at the next quit or idle moment without a prompt (not while windows are open or operations run, and not for admin installs).
- **Impact:** Any changes your fork carries are silently replaced by upstream's binary. You are trusting upstream's maintainer and signing key for future code that runs with your user rights and touches your files. The cryptography is sound (signature, file-name and version binding, file locked between check and install), so a third party cannot inject updates. The trust decision is the concern.
- **Recommendation:** For fork builds, set `repo` in `release.toml` to your fork and replace `KEYS` in `update_sig.rs` with your own key. Or build without `ARKE_RELEASES_REPO` (plain `cargo build --release`), or turn off "Update automatically" in Settings › About.
- **Status: fixed by removal.** Under this fork's rules (personal use, self-built binaries, never a silent or forced install), the mechanism was removed rather than re-pointed:
  - Deleted: `update.rs` (check, channels, download, signature/hash checks, exe swap, silent Setup run with `/VERYSILENT /SUPPRESSMSGBOXES /NORESTART`, rollback, hourly `auto_check`), `update_quiet.rs` (background download and install on quit, shutdown or idle), `update_route.rs`, `update_sig.rs` (upstream's key), the app's `platform/http.rs` wrappers, the Updates UI (`workspace/update_page.rs`, sidebar badge, rail dot, corner notice, tray item), the localized changelog download (N3), and the five `update_*` settings. `minisign-verify` is gone from the dependency tree.
  - Kept, all passive: install-kind detection (`install_info.rs`), the quit plumbing (`quit.rs`), the bundled What's new, the issue-form links that use `RELEASES_REPO`. Arke now starts **no network traffic on its own** at all: N1–N5 no longer exist, and only user-initiated traffic (N6 onward) remains.
  - Settings › About › Updates now says the build never checks for, downloads or installs updates. A test asserts that none of the old update controls are drawn.
  - `CLAUDE.md` documents what was removed, why, how to find it in git history, and the requirements for any future updater (user-initiated only, our own repo and key, no silent installer flags, no install on quit or idle).

---

## 4. Data-loss risks

### 4.1 Confirmed issues

#### M2 — Remote moves delete the server original after an unchecked, un-fsynced download (Medium)
- **Where:** `crates/app/src/remote_shell.rs:1225-1247` (`remotes.delete(&from, …)` after `download_tree`/`copy_between`), `crates/app/src/remote_shell.rs:139-169` (`download_tree`), `crates/remote/src/hub.rs:483-515` (`download_file`), `hub.rs:520-556` (`download_to`: loop ends at `n == 0`)
- **What:** When moving from an SFTP/WebDAV server, each file is streamed until the server reports EOF (SFTP) or the response ends (WebDAV), then renamed into place. Then **the server original is deleted permanently** (servers have no Recycle Bin):
  - The byte count is never compared with the size from the listing/`stat` (`Entry::size`) or with `Content-Length`.
  - The local file is never flushed to disk (`sync_all`/`FlushFileBuffers`) before the remote delete.
  - The `whole` flag only covers skipped folder links. It does not mean "every byte arrived".
- **Failure scenario:** A server or proxy that ends a stream early but cleanly (a file being rewritten on the server, a buggy server or middlebox, a WebDAV response cut without a transport error), or a power loss/BSOD just after the delete, leaves a truncated or empty local copy and no original.
- **Recommendation:** Compare bytes received with the expected size (and `Content-Length` for DAV) and treat a mismatch as a failure. Call `File::sync_all()` before the rename and before deleting the source. Ideally re-`stat` the source just before deleting and refuse if size or mtime changed. Until fixed: copy, verify, then delete by hand.
- **Status: fixed.**
  - New `Remotes::download_checked` (`crates/remote/src/hub.rs`) counts the bytes that arrive. Fewer than the listed size is now `RemoteError::Incomplete`: the partial file is removed and an existing target is left as it was. With `durable`, the file is flushed with `sync_all()` before it is renamed into place.
  - `download_tree` (server→local) uses it with the listed size and `durable` set for moves. `copy_between` (server→server) uses it with the size check.
  - Before deleting, each original is re-`stat`ed and deleted only if its size and modification time still match what was copied (`delete_copied` in `crates/app/src/remote_shell.rs`). When either listing has no modification time (WebDAV's `getlastmodified` is optional), the original is kept and reported, since a change can't be ruled out.
  - **Residual:** "more bytes than listed" is accepted on purpose, because WebDAV listings may omit `getcontentlength` (it then reads as 0). A server that omits the size therefore gets no truncation check, though the re-`stat` before deletion still applies. For server→server moves, the upload's arrival on the destination is not re-verified.
  - **Since the 0.15.1 merge (2026-12-27)** the same checks cover moves from **FTP** servers and from **phones** (MTP, where any size mismatch counts as incomplete), and moves from a server **into a ZIP** (`crates/app/src/remote_shell/archive_ops.rs`; upstream's new code deleted the whole server original there). A phone file that has no modification time at all is compared by size alone. An FTP server without MLSD lists times to the minute (files older than about half a year to the day), so a same-size edit within that minute or day can't be seen.
  - Tests: `live_tests::a_download_short_of_its_listed_size_fails` (remote crate).

#### M3 — Remote folder move deletes items added during the transfer (Medium)
- **Where:** `crates/app/src/remote_shell.rs:1236, 1245`, `crates/remote/src/hub.rs:435-470` (`delete` → `delete_sftp` **re-lists** each folder at delete time), `crates/remote/src/dav.rs:436-447` (WebDAV `DELETE` on a collection removes everything server-side)
- **What:** A folder move copies the files listed at the start, then deletes the **whole** source folder as it is *now*. Files created or updated in that server folder while a long transfer ran are deleted without ever being copied.
- **Failure scenario:** Moving a shared NAS folder that others (or a sync job, camera upload, etc.) write to.
- **Recommendation:** Delete only the items that were transferred (files one by one, then folders with a non-recursive `rmdir` that fails if anything is left). For WebDAV, avoid collection `DELETE` after a move, or check with a fresh `PROPFIND` that the contents match what was copied.
- **Status: fixed.**
  - Moves now record what they copied (`Copied`: each file with its listed size and time, and each folder). They then delete only that (`delete_copied`): files one by one, only while unchanged, then folders innermost first, only if empty, via the new `Remotes::remove_empty_folder`.
  - The emptiness check counts items `list` normally hides. Over SFTP the removal is `rmdir`, which the server refuses for a non-empty folder.
  - Anything changed or added during the move stays on the server, and the move reports the new `error.changed_on_server` message for that item.
  - A cancel during the deletes keeps the remaining originals.
  - Over SFTP, if something arrives between the emptiness check and `rmdir`, the server's refusal is re-checked with a listing and reported as "kept on the server", not as an error.
  - **Residual:** WebDAV has no non-recursive delete, so there it is a listing immediately followed by `DELETE` (a window of one round trip instead of the whole transfer).
  - **Since the 0.15.1 merge (2026-12-27)** `Remotes::remove_empty_folder` also handles FTP (`RMD`, which servers refuse for a non-empty folder) and phones. MTP has no non-recursive delete, so as with WebDAV the folder is listed right before it is deleted.
  - **Not covered (found 2026-12-27, was there before the merge):** items *cut* on a server or phone and pasted in **another program** (Explorer). There `delete_moved` (`crates/app/src/platform/windows/remote_clip.rs`) deletes the originals with a plain `Remotes::delete` once their streams reached the end, without comparing the size read with the listed one and without re-checking the original first; a folder is deleted whole, with anything added to it meanwhile. Prefer copy for that until it is fixed.
  - Tests (0.15.1 merge): `remote_shell::tests::a_move_from_an_ftp_server_deletes_only_what_it_copied`, `…::a_folder_moved_off_a_phone_goes_from_it`, `tests::archive_in::items_move_from_a_server_into_a_zip` (app).
  - Tests: `live_tests::only_an_empty_folder_is_removed_over_sftp` and `…_over_webdav` (remote crate); `remote_shell::tests::a_move_deletes_only_what_it_copied`, `tests::remote::a_folder_moved_from_a_server_arrives_and_leaves` (app).

### 4.2 Areas reviewed and found sound

| Area | Why it is considered safe | Evidence |
|---|---|---|
| **Copy/move conflicts** | Copies and moves go through `IFileOperation`. Arke settles every name with the user first; the engine is handed `FOF_RENAMEONCOLLISION` (never overwrite) unless the user chose "Replace" for exactly those files, which then run on their own with `FOF_NOCONFIRMATION`. A progress-sink guard refuses targets taken in the meantime. | `crates/platform/src/windows/fileops/engine.rs:807-838`, `crates/platform/src/types.rs:466-583` |
| **Same-volume fast move** | `MoveFileExW` with no flags (fails rather than replaces, never copies). Skips links, cloud placeholders, name clashes (long or 8.3), and moves into self or into a descendant. Everything else goes to the engine. | `crates/platform/src/windows/fast_move.rs:1-25` |
| **Fast Recycle Bin** (default on) | Only on local fixed NTFS drives where this user's bin folder exists, is not a link and is owned by the user or SYSTEM (held open without delete-share for the batch). Not when Group Policy is set, not for unknown `$I` layouts, and never for links or sync-client items. The `$I` record is written in full (`create_new`) **before** the `$R` rename, and the rename never replaces. Items too big for the bin are kept back and Arke asks. Making room deletes oldest items first, never items of the current batch, and only after re-checking the real bin size, as Windows does. | `crates/platform/src/windows/fast_recycle.rs:1-46, 542-700`, `crates/platform/src/windows/bin_evict.rs:1-12, 161-194` |
| **No silent permanent delete instead of recycle** | Network, removable, `subst` and "delete immediately" drives are detected before running and Arke asks as for a permanent delete. Oversize items are measured and asked about. The non-elevated engine run keeps Windows' confirmations (only `FOF_SILENT \| FOF_NOERRORUI` are added). The elevated run adds `FOF_WANTNUKEWARNING`. | `crates/app/src/explorer/ops.rs:1951-1985`, `crates/platform/src/windows/recycle.rs:40-76`, `crates/platform/src/windows/fileops/perform.rs:150-226`, `engine.rs:930-947` |
| **Permanent delete** | Links and junctions are removed as links and never entered. Dangling links are fine. Failures are collected and the rest continues. Only after Arke's confirmation. (See L4 for the residual race.) | `crates/platform/src/windows/purge.rs:1-19, 371-412, 485-500` |
| **Undo** | Undoing a copy **recycles** the copies (never permanently deletes them). Putting items back never replaces anything. | `crates/platform/src/windows/fileops/undo.rs:1-60` |
| **Archive extraction** | Every format goes through `safe_relative_path` (rejects absolute paths, `..`, drive letters and ADS, sanitizes reserved names) and `Places::clear` (never writes into or through an existing link). Files are opened with `create_new` (never overwrite). Symlink, hardlink and device entries are skipped. Partial files from a cancel or truncated stream are removed (they were created by this extraction). The disk-space check aborts cleanly. The tar.exe fallback is used only as a decoder through the same checks, and is located by absolute System32 path. | `crates/core/src/archive.rs:1-18, 1149-1290, 1354-1370, 1560-1575`, `crates/core/src/archive/bsdtar.rs:1-60` |
| **Untrusted names from other sources** | Dropped virtual files (`FILEGROUPDESCRIPTOR`) and server listings are split and sanitized: `.`/`..` dropped, separators and reserved characters replaced, device names prefixed. | `crates/platform/src/windows/virtual_drop.rs:459-610`, `crates/remote/src/hub.rs:93-111` |
| **Remote downloads onto existing files** | Written to a temp file beside the target and renamed only on success. Partial files are removed on failure. | `crates/remote/src/hub.rs:483-515` |
| **Local→server moves** | Local originals go to the **Recycle Bin**, not permanent deletion. | `crates/app/src/remote_shell.rs:1266-1277` |
| **Updates replacing the exe** | Staged as `.new`, then two renames. The old exe is kept as `.old` and rolled back if the new one can't start. | `crates/app/src/update.rs:668-720, 1443-1460` |

### 4.3 Residual risks not fully verified
- Behaviour of the hand-written fast paths under real-time antivirus, filter drivers, and unusual file systems (ReFS, Dev Drive, third-party NTFS drivers). The code falls back to the engine on any error, but this was not tested.
- Batch rename (`RenameMany`) is passed to `IFileOperation::RenameItem` and inherits Windows' handling of name swaps. Not exercised.
- Settings file writes (`%APPDATA%\Arke\settings.json`) were not checked for atomicity. Corruption there loses preferences, not user files.

---

## 5. Dependency audit

**Inventory:** 936 packages in `Cargo.lock`, of which 917 come from crates.io and the rest are workspace/vendored path crates. **No git sources** and no alternative registries. Supply-chain controls are good:

- `.cargo/config.toml`: `global-min-publish-age = "7 days"` (new releases are skipped for a week, so a compromised publish has time to be yanked).
- `deny.toml`: license allowlist, `unknown-registry = "deny"`, `unknown-git = "deny"`, wildcards denied, advisories checked in CI.
- Patched GPUI/AccessKit/xim-ctext copies in `third_party/` with recorded patches, plus a `cargo xtask gpui-patches check` that diffs them against the SHA-256-verified pristine crates.io package.
- Toolchain pinned (`rust-toolchain.toml`: 1.100.0).

**RustSec matching** (advisory-db cloned 2026-12-13, matched against every locked version):

| Advisory | Crate | Kind | Reached via | Assessment |
|---|---|---|---|---|
| RUSTSEC-2026-0574…0582 | `heapless 0.9.3` | unsound (9 advisories, fixed in 0.9.4) | `gpui-pre`, `gpui-pre-sum-tree` | Low. UI-internal containers, not fed by file data. **Update to ≥ 0.9.4** when GPUI allows. |
| RUSTSEC-2026-0543 | `chrono 0.4.45` | unmaintained | gpui, `russh-sftp` | Info |
| RUSTSEC-2024-0436 | `paste 1.0.15` | unmaintained (proc-macro) | `pulp`, `rav1e` | Info |
| RUSTSEC-2026-0206 / 0192 | `rustybuzz 0.20.1`, `ttf-parser 0.25.1` | unmaintained | `usvg`, `fontdb`, gpui | Info. They parse fonts and SVG icons, not user files. |
| RUSTSEC-2026-0370…0372 | `zvariant*`, `zbus_names` | unmaintained | Linux-only (zbus) | Not in the Windows build |

**No vulnerability advisories (`informational = vuln`) match any locked version.**

**Capability-relevant dependencies:**

| Crate | Capability | Used for | Notes |
|---|---|---|---|
| `windows` 0.62 | everything Win32 | platform layer | Microsoft |
| `russh` 0.65 + `russh-sftp` 3 + `ring` + `tokio` | network | SFTP (user-initiated) | host-key TOFU enforced in Arke |
| `ureq` 3.5 + `rustls` | network | **Linux only** update/WebDAV | Not in the Windows build |
| `zip` 9, `tar`, `sevenz-rust2`, `ruzstd`, `flate2`, `lopdf`, `quick-xml`, `image`, `jpeg-decoder`, `lofty` (ours, 2026-12-27) | parse untrusted files | archives, previews, thumbnails, content search, music length and bitrate | Pure Rust; the usual parser-DoS risk. `lofty` runs only in the `--thumb-host` process, reads no tags or pictures and writes nothing. Extraction safety is enforced by Arke itself (§4.2). |
| `minisign-verify` | crypto | update verification | `allow_legacy = false` (`update_sig.rs:57`) |
| `embed-resource`, `cc` | build-time process execution | `rc.exe`, C build of `ring` | expected |
| `gpui-pre*` 0.3.14 (21 crates) | UI framework, proc-macros | whole UI | **Unofficial weekly snapshot of Zed's GPUI republished on crates.io** (`Cargo.toml` comment). Metadata names Zed, but the crates.io owner could not be verified offline. Four crates are vendored and patch-checked. `gpui-pre-macros`, `-util`, `-scheduler` and others are pulled unvetted from crates.io. `gpui-pre-util` spawns processes only through helper wrappers used by Linux/macOS platform code. |

**Recommendation:** Run `cargo deny check` and `cargo audit` in your fork's CI (upstream's `deny.toml` is ready). Pin trust in the `gpui-pre` publisher, or vendor all `gpui-pre-*` crates. Bump `heapless`.

---

## 6. General reliability

- **Unsafe code:** about 2,280 `unsafe {}` blocks, almost all Win32/COM FFI in `crates/platform` (1,678). Lints **deny** undocumented unsafe blocks, multiple unsafe ops per block, and unsafe ops in unsafe fns (`Cargo.toml` `[workspace.lints]`), so each block carries a `// SAFETY:` justification. Spot-checks of the riskiest parsers of **external data** found correct bounds checks before every `read_unaligned`/`from_raw_parts`:
  - virtual-drop descriptors (`virtual_drop.rs:440-510`)
  - inotify events (`core/src/tree_watch.rs:400-460`)
  - Credential Manager enumeration (`remote/src/creds.rs:103-155`)
  - HGLOBAL reads bounded by `GlobalSize`

  `indexd` (SYSTEM) parses MFT/USN records produced by the NTFS driver, not by users. It was not exhaustively reviewed (`indexd/src/mft.rs`, `usn.rs`; 33 unsafe blocks).
- **Panics:** `unwrap_used`, `expect_used` and `panic` are warned workspace-wide. The release profile deliberately keeps unwinding ("a panic on a worker thread should fail that job, not the whole app"). Panics are logged with the thread name, and hard crashes log the faulting module (`crashlog.rs`).
- **Locks:** `parking_lot` only (std `Mutex` is disallowed in `clippy.toml`), so there is no poisoning cascade.
- **Error handling:** file operations collect per-item failures and continue. Cancel and pause are checked per item. Stuck I/O on dead shares is cut (`windows/stuck_io.rs`).
- **Tests (developer note):** tests that use the **real Recycle Bin** are all `#[ignore]` (`fast_recycle.rs:2331-2979`, `app/src/tests/live_recycle.rs`). Running them with `--ignored` on a full bin would trigger eviction of your **oldest real bin items** (permanent, as Windows does). Don't run ignored tests on a machine with bin contents you care about.

### Tests run during this audit
- `cargo test --offline -p arke-core --lib archive` (build output redirected to a scratch directory; project tree untouched): **65 passed, 0 failed, 1 ignored** (`split_sets::real_sets_extract`, which needs external sample archives). The passing tests include `never_overwrites_and_rejects_path_traversal`, `extracting_leaves_links_there_alone`, `tar_exe_fallback_extracts_safely` and `cancelling_on_several_threads_leaves_only_whole_files`, which confirm the archive-safety claims in §4.2 at runtime.

---

## 7. Recommended actions

**Before using with important data**
1. **(M1, fixed by removal)** For fork release builds, re-point updates to your own repo and key, or build without `ARKE_RELEASES_REPO`, or turn "Update automatically" off.
2. **(M2/M3)** Fixed. Until you build and run a version with the fix, avoid *Move* from SFTP/WebDAV servers: copy, verify, then delete manually.
3. **(L2)** Don't install the "Arke Index" service on multi-user machines.
4. **(L3)** Don't configure a `.bat`/`.cmd` as the external copy or preview program.

**Code fixes (for the fork or upstream)**
| Priority | Fix |
|---|---|
| 1 | ~~M2~~ (fixed): size check against the listing and `Content-Length`; `sync_all()` before the rename and before the remote delete; re-`stat` the source before deleting. |
| 2 | ~~M3~~ (fixed): delete only what was transferred, bottom-up, with non-recursive `rmdir`. No collection `DELETE` after a move. |
| 3 | ~~M1~~ (fixed by removal): make the update source and key a fork-time configuration with no upstream default, or default auto-*install* to off and keep auto-*check*. |
| 4 | L3: refuse script interpreters or batch files as template programs, or escape for `cmd.exe`. |
| 5 | L4: handle-relative, reparse-checked recursive delete. |
| 6 | L5: unique, newly created staging directory. |
| 7 | L1: don't put the log in the issue URL. |
| 8 | Bump `heapless` to ≥ 0.9.4. Add `cargo audit`/`cargo deny` to the fork's CI. |

---

## 8. Limitations — what could not be verified

- **Coverage:** about 470k lines of first-party Rust plus about 150k vendored. Review was targeted: every network, process, privilege and destructive file path was found by repository-wide search and traced, but not every line was read. Linux-specific code (`platform/src/linux/*`, `pkexec` admin helper, fanotify `indexd`) was only skimmed, because the shipped product is Windows-only.
- **No dynamic analysis:** the app was not run, and no network capture or Procmon trace was taken. Network claims rest on code paths (WinHTTP/`russh`/`ureq` call sites, GPUI's null HTTP client).
- **Published binaries were not compared** with this source. A reproducible-build check would be needed to trust upstream's release `.exe` (which M1 installs).
- **Proc-macros and crates.io sources** (`gpui-pre-macros`, `rust-i18n` macros, `windows` macros, and so on) were not reviewed. The crates.io owners of `gpui-pre*` were not verified (offline).
- **`indexd` MFT/USN parsing** (runs as SYSTEM when installed) was not exhaustively reviewed for memory safety.
- **Tests:** only the archive subset of `arke-core` was run. The full suite (GPUI and Windows-integration tests, some of which touch HKCU and the shell) was not run, to avoid side effects on this machine.
