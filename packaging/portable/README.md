# Arke {version}, portable

A personal build of the Arke file manager for Windows x64. Every build writes this file anew, so
don't keep notes in it.

| | |
|---|---|
| Version | {version} |
| Commit | {commit} |
| Branch | {branch} |
| Built | {date} |
| SHA-256 of `arke.exe` | `{sha256}` |

## What is in this folder

| File | What it is | On an update |
|---|---|---|
| `arke.exe` | the program; point your shortcut at it | replaced |
| `arke.previous.exe` | the last version, to go back to (appears after the first update) | replaced |
| `README.md` | this file | replaced |
| `portable` | an empty file that turns portable mode on | not changed |
| `data\` | settings, tabs, search history, log, cache (appears after the first start) | **not touched** |

## How portable differs from a regular Arke

- Everything Arke keeps is in the `data` folder next to `arke.exe`, not in `%APPDATA%\Arke` and
  `%LOCALAPPDATA%\Arke`. It doesn't share settings with a regular copy.
- What would write to Windows is off: the Start menu shortcut, starting at sign-in, opening folders
  in Arke instead of Explorer, the search service.
- The `portable` file or the `data` folder next to `arke.exe` turns this mode on. Without both, Arke
  uses the regular settings in `%APPDATA%\Arke`.
- The folder must be writable, so `Program Files` won't do.
- To move Arke to another computer, close it and copy the whole folder.
- After its window closes, Arke may keep running as an icon near the clock. To quit it fully,
  right-click the icon and choose "Quit Arke".
- This build never checks for, downloads or installs updates.
- `arke.exe` isn't digitally signed, so Windows may show a warning on another computer.

## How it was built

With `tools\build-portable.ps1` from the fork's repository:

```powershell
.\tools\build-portable.ps1
```

1. `cargo build --release --locked -p arke-app --bin arke` builds the repository folder as it is at
   that moment. The code and optimization are those of a packaged Arke release, but About calls it a
   development build, and "Report a problem" and "Suggest an idea" have no link to a GitHub form.
2. The script checks the version and commit inside the new `arke.exe` against the repository.
3. If the Arke in this folder is running, the script asks to close it and waits. It never closes it
   itself.
4. The old `arke.exe` becomes `arke.previous.exe` and the new one takes its place. If the build
   fails, the folder stays as it was.

The C++ runtime is built into `arke.exe`, so nothing else has to be installed.

## Going back to the last version

Close Arke, delete `arke.exe` and rename `arke.previous.exe` to `arke.exe`. The settings stay. The
table at the top then still describes the newer version; About shows the real one.

## Careful

By default this folder is `dist\arke-portable` inside the repository, and git ignores it.
`git clean -fdx` (or `-fdX`) and deleting `dist` erase it together with the settings in `data`.
