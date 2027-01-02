# The built-in terminal (this fork)

PowerShell in a panel under the files, one for each window of Arke. Upstream's Arke has none. Windows only.

## Using it

**Ctrl+\`** opens the panel with the keyboard in it. With the panel open and the keyboard elsewhere, it moves the
keyboard there; with the keyboard in the panel, it closes the panel and gives the keyboard back to the files. The key can be changed in
Settings › Shortcuts ("Open or close the terminal"). On a layout with a letter on that key (Russian) it works all the
same.

Closing the panel only hides it: the shell and what it runs go on. `exit` ends the shell and closes the panel, and opening
it again starts a new one. Switching tabs leaves the terminal alone.

- **Which shell:** PowerShell 7, else Windows PowerShell 5.1. Your profile is loaded.
- **When it starts:** when the panel is first opened. Arke remembers that the panel was open, and its height. If it was open when
  Arke was closed, the first window opens it again and starts a shell. The output isn't kept.
- **Where it starts:** in the folder shown, or in your user folder when a program can't be there (a page, a server, a phone,
  an archive).

### Folders

- **Go to this folder** (the button in the panel, or the command of that name) takes the shell to the folder Arke shows. What is
  typed at the prompt stays. It is off while a command runs, without PSReadLine, and where a program can't go.
- **Arke follows the terminal:** when a command left the shell in another folder (`cd`, `z`, `zi`, `pushd`), the active
  pane goes there, and the keyboard stays in the terminal. Back returns. The chain button in the panel, or Settings, turns
  this off. Arke doesn't follow when you went elsewhere, or to another tab, while the command ran.
- Going to another folder in Arke never moves the shell by itself.

### Paths of files

Two ways to put the full paths of files and folders at the prompt. Both only insert text: what is typed stays, nothing is run,
and no file is copied, moved or opened. The keyboard goes to the terminal.

- **Drop them on the terminal**, from Arke's list, its shelf, or another program such as File Explorer.
- **Insert paths of the selection:** Alt+\`, the page button in the panel, or the command of that name in the palette. It takes
  what is selected in the active pane. The key works from the files and from the terminal, and can be changed in
  Settings › Shortcuts. If the panel is closed it opens, and the paths come as soon as the shell is ready.

Paths are separated by spaces, with one after the last. A path with anything but letters, digits and `\ / : . _ -` in it is put
in single quotes, as PowerShell wants them, so that `$`, `;`, `&` or a quote in a name mean nothing.

What can't be inserted is left out, and the panel's bar says so for a few seconds:

- items a program can't reach by a path: on a server or a phone, in an archive, virtual places. Nothing is downloaded for it;
- names with control characters, such as a line break, which could act as a key;
- more than 32,000 characters at once: then nothing is inserted.

With nothing selected, or a page such as Home shown, the bar says that and nothing is inserted. Files that exist only for the
drag (from an archiver or a mail program) and items of the Recycle Bin can't be dropped here.

**While a command runs**, paths are inserted only if the program told the terminal that it can tell a paste from typing (bracketed
paste). Otherwise the characters would be taken for its keys, so nothing is inserted and the bar says so. The quotes are
PowerShell's there too.

### Keys, mouse, clipboard

With the keyboard in the terminal all keys are the shell's, Ctrl+W, Ctrl+T, Ctrl+F, F5 and Ctrl+1 to 9 among them. Arke
keeps the terminal's three commands, the command palette, and switching to the next and previous tab, whatever their keys are.
After the palette or a switched tab the keyboard is with the files.

| | |
|---|---|
| Ctrl+C | copies the selection, else interrupts |
| Ctrl+Shift+C, Ctrl+Insert | copies |
| Ctrl+V, Ctrl+Shift+V, Shift+Insert | pastes |
| Right click | copies the selection, else pastes, as in the Windows console |
| Shift+PageUp, Shift+PageDown, the wheel | scrolls back and forward |
| Double click, triple click | selects a word, a line |
| Shift with the mouse | selects where a program has the mouse |

Text of more than one line is shown and asked about before it is pasted: each line could run.

### Closing

While a command runs, closing the window or quitting Arke asks first, also with the panel closed. An idle shell just ends.
It doesn't ask when Windows shuts down or another program tells Arke to quit. A program with a window of its own that was
started from the terminal goes on.

### Settings

Settings › Integration › Terminal: following, and the font. By default it is Arke's fixed-width font; prompts with icons need a
Nerd Font. Colors come from Arke's theme, light and dark. The size follows Arke's text size.

## Limits

- Ctrl+Z in Arke doesn't undo what commands did to files.
- Under a layout that isn't Latin, Ctrl with a letter does what it does in English, except for keys your profile binds to a
  script block.
- On Windows 10, Alt with a letter works under such a layout only if the shell was started under a Latin one.
- With Windows 10's own console (see "The console" below for when that one is used), programs don't get the mouse, over a
  pager the wheel scrolls Arke's history, and lazygit and others lose Esc.
- 10,000 lines are kept above the screen.
- In an inserted path `[` and `]` are still wildcards to commands that take them in `-Path`: use `-LiteralPath`. To run a script by
  a path in quotes, put `&` in front of it.
- Windows PowerShell 5.1 with Windows 10's own console loses Cyrillic capitals from what is pasted or inserted under a Cyrillic
  layout.
- The shell can't be another one, and there is one terminal for a window.

## The console

Between a terminal and the programs in it stands Windows' console, which hands them the keys. Windows 10's is from 2020, and
loses some: programs that use tcell 3, lazygit among them, don't get Esc. So Arke has Microsoft's newer one inside, the same
as in Windows Terminal (package [Microsoft.Windows.Console.ConPTY](https://www.nuget.org/packages/Microsoft.Windows.Console.ConPTY),
MIT license). When a terminal first opens, Arke unpacks it to the folder `console` among its files (`data\console` in a
portable copy, else `%LOCALAPPDATA%\Arke\console`). If that fails, Windows' own console is used, and the log says why. Only the
build for x64 has it. Settings › About says which version is inside.

The two files aren't in the repository, only which ones they are: `VERSION` and `SHA256SUMS` in `crates/terminal/console`.
`.\tools\get-console.ps1` downloads them there from NuGet and checks their sums and Microsoft's signatures; when they are there
already, it does nothing. `tools/build-portable.ps1` runs it before each build. A plain `cargo build` doesn't: without the
files it warns, and the terminal uses Windows' own console. With files other than those listed it stops.

Neither Windows nor Arke updates it. To take a newer version:

1. `.\tools\get-console.ps1 -Update` takes the newest stable version, or `-Version 1.2.3` the one named, and changes `VERSION`
   and `SHA256SUMS`. Commit those.
2. `cargo test -p arke-terminal`, then a build as usual. The new Arke unpacks the new version and removes the old one's folder.

Do it when a program misbehaves in the terminal, or when Microsoft fixed a security problem in the console. To go back, take
the old `VERSION` and `SHA256SUMS` from git and run the script without options.

## How it is built

- **`crates/terminal`** (`arke-terminal`) knows nothing of Arke or GPUI. `pty` runs a program in a pseudoconsole (ConPTY;
  `pty/windows/bundled.rs` unpacks and loads the newer console),
  `shell` finds PowerShell and makes its command line, `marks` takes our marks out of the output, `screen` is the emulator
  (around `alacritty_terminal`'s `Term`), `keys` makes the bytes for keys and the mouse, `paths` quotes a path
  for PowerShell, `lib.rs` ties them together.
- **`crates/app/src/terminal.rs`** and `terminal/`: the panel (`panel.rs`), drawing (`grid.rs`), starting (`start.rs`), which
  drags it takes (`drop.rs`), and its questions (`question.rs`). Colors: `crates/ui/src/theme/terminal.rs`.
- **`crates/app/src/workspace/terminal_panel.rs`:** the panel's place in the window, which keys the window keeps, following,
  and what is asked at closing.
- `workspace/settings_panel/terminal.rs`, `locales/terminal.yml`, `tests/terminal.rs`.

What to know before changing it:

- **The script** (`shell/integration.ps1`) runs after the profile. It wraps `PSConsoleHostReadLine`, where PSReadLine reads each
  command, and leaves `prompt` as the profile made it. Without PSReadLine it wraps `prompt`, and only the folder is known.
  Nothing in it may break the prompt.
- **Marks** are `ESC ] 7717 ; <token> ; prompt ; <folder, base64> BEL` and `… ; run BEL`. They overtake the text around them, so
  they say what the state is, never where on the screen something is. Windows 10 holds a mark back until something is drawn,
  hence the `ESC 7 ESC 8` behind it.
- **Going to a folder:** the path is written to a file of the terminal's, and the key Ctrl+Alt+Shift+F12 is sent. The handler reads
  and deletes the file, and does nothing without one. Arke never types a command.
- **Inserted paths** go the way of a paste (`insert_paths` in `panel.rs`). Every path must pass `path_argument`: it refuses control
  characters, without which no Enter can come from a name, and PowerShell takes typographic quotes (U+2018 to U+201B) for a quote
  too. At the prompt, characters outside ASCII go as key records (`keys::records`), or the PSReadLine of Windows PowerShell 5.1
  loses Cyrillic capitals.
- **Drops** go through upstream's drop policy like all others (`drop_policy.rs` `Target::Terminal`, decided in our `drop.rs`). The
  answer to the other program is never "move", or it could delete its originals.
- **Keys** are taken by `cx.intercept_keystrokes`, before actions. Keys that type text are left to the system's text input
  (`EntityInputHandler`), or dead keys, AltGr and input methods break.
- **Don't use `alacritty_terminal`'s `tty` and `event_loop`.** `tty` loads `conpty.dll` by name alone, from anywhere on `PATH`. A test
  checks that they aren't named. Ours is loaded by its full path, after its content was compared with what Arke has inside. Don't copy from Zed's terminal: it is GPL-3.0.
- **The integration API must not reach it:** the commands are `command!(files …)`.
- The shell isn't in a job that ends its children: what is started from it must outlive it.

**Tests** start a real PowerShell. They use `-NoProfile`, turn PSReadLine's history off and point `_ZO_DATA_DIR` at a temporary
folder. Keep that in new ones: a test must not write to the history or zoxide's database. With `ARKE_TEST_SYSTEM_CONSOLE=1`
those of `arke-terminal` run on Windows' own console.

## Ideas for later

A "show in Arke" button; several terminals, search in the output, links to files, other shells.
