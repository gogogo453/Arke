// Copyright (C) 2026 gogogo453
// SPDX-License-Identifier: AGPL-3.0-only

//! Tests with a real shell. None loads the user's profile, and nothing typed in one is written to
//! the user's history.

use std::path::{Path, PathBuf};

/// The library's console and event loop stay unused: one loads `conpty.dll` from any folder on
/// `PATH`, the other hands out output with our marks in it.
#[test]
fn the_librarys_own_console_isnt_used() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut folders = vec![src];
    let mut files = 0;
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else if path.extension().is_some_and(|e| e == "rs") && !path.ends_with("tests.rs") {
                files += 1;
                let text = std::fs::read_to_string(&path).unwrap();
                for module in ["tty", "event_loop"] {
                    let named = format!("alacritty_terminal::{module}");
                    let listed = text.lines().any(|line| {
                        line.contains("alacritty_terminal::{") && line.contains(module)
                    });
                    assert!(!text.contains(&named) && !listed, "{}", path.display());
                }
            }
        }
    }
    assert!(files > 5);
}

#[cfg(windows)]
mod shell {
    use std::sync::mpsc::{Receiver, channel};
    use std::time::{Duration, Instant};

    use super::*;
    use crate::{Event, Held, Options, Shell, Size, StartError, State, Terminal};

    /// A computer busy building starts a shell slowly.
    const LONG: Duration = Duration::from_secs(60);

    struct Shown {
        terminal: Terminal,
        events: Receiver<Event>,
        /// The folders of the prompts so far.
        folders: Vec<Option<PathBuf>>,
        ended: bool,
        exit: Option<u32>,
        runs: usize,
        dir: tempfile::TempDir,
    }

    /// The console Arke brings along, and with `ARKE_TEST_SYSTEM_CONSOLE` set Windows' own, which
    /// every test but the one of the newer console's passes too. One folder for all tests: it stays
    /// in use.
    fn console() -> Option<PathBuf> {
        let system = std::env::var_os("ARKE_TEST_SYSTEM_CONSOLE").is_some();
        (!system).then(|| std::env::temp_dir().join("arke-test-console"))
    }

    /// Nothing of this shell's gets into the user's history or zoxide's folders.
    fn options(dir: &Path, first: &str) -> Options {
        Options {
            shell: crate::find().expect("a PowerShell"),
            folder: dir.to_owned(),
            size: Size::new(100, 30),
            go_file: dir.join("go.txt"),
            console: console(),
            arguments: vec!["-NoProfile".to_owned()],
            first: format!(
                "Set-PSReadLineOption -HistorySaveStyle SaveNothing\n\
                 try {{ Set-PSReadLineOption -PredictionSource None }} catch {{ }}\n{first}"
            ),
            environment: vec![(
                "_ZO_DATA_DIR".to_owned(),
                dir.join("zoxide").display().to_string(),
            )],
        }
    }

    fn windows_powershell() -> Shell {
        let root = PathBuf::from(std::env::var_os("SystemRoot").unwrap());
        Shell {
            program: root.join(r"System32\WindowsPowerShell\v1.0\powershell.exe"),
        }
    }

    impl Shown {
        fn new(first: &str) -> Self {
            Self::with(|options| options.first.push_str(first))
        }

        fn with(change: impl FnOnce(&mut Options)) -> Self {
            let dir = tempfile::tempdir().unwrap();
            let mut options = options(dir.path(), "");
            change(&mut options);
            let (say, events) = channel();
            let terminal = Terminal::start(&options, move |event| {
                let _ = say.send(event);
            })
            .unwrap();
            let mut this = Self {
                terminal,
                events,
                folders: Vec::new(),
                ended: false,
                exit: None,
                runs: 0,
                dir,
            };
            this.until("the first prompt", |s| !s.folders.is_empty());
            this
        }

        fn until(&mut self, what: &str, done: impl Fn(&Self) -> bool) {
            let end = Instant::now() + LONG;
            while !done(self) {
                match self.events.recv_timeout(Duration::from_millis(50)) {
                    Ok(Event::Prompt(folder)) => self.folders.push(folder),
                    Ok(Event::Exited(code)) => (self.ended, self.exit) = (true, code),
                    Ok(Event::Run) => self.runs += 1,
                    _ => {}
                }
                assert!(
                    Instant::now() < end,
                    "{what} didn't come; {:?}, folders {:?}, screen:\n{}",
                    self.terminal.state(),
                    self.folders,
                    self.screen()
                );
            }
        }

        fn screen(&self) -> String {
            self.terminal.frame().text()
        }

        fn shows(&mut self, text: &str) {
            self.until(&format!("{text:?}"), |s| s.screen().contains(text));
        }

        /// Runs a command and waits for the prompt after it.
        fn run(&mut self, command: &str) {
            let prompts = self.folders.len();
            self.terminal.text(command);
            assert!(self.terminal.key("enter", Held::default()));
            self.until(command, |s| s.folders.len() > prompts);
        }

        fn folder(&self) -> Option<&Path> {
            self.folders.last().and_then(|f| f.as_deref())
        }
    }

    fn ctrl() -> Held {
        Held {
            ctrl: true,
            ..Held::default()
        }
    }

    /// A temporary folder's path may be a short one (`RUNNER~1`), and the shell says what it got.
    fn same(a: Option<&Path>, b: &Path) -> bool {
        a.is_some_and(|a| a.canonicalize().unwrap() == b.canonicalize().unwrap())
    }

    #[test]
    fn commands_run_and_folders_are_said() {
        let mut shown = Shown::new("");
        let dir = shown.dir.path().to_owned();
        assert!(same(shown.folder(), &dir), "{:?}", shown.folders);
        assert!(shown.terminal.can_go());
        assert!(!shown.terminal.busy());
        let odd = dir.join("Мои файлы [x] & 'y'");
        std::fs::create_dir(&odd).unwrap();
        shown.run(&format!(
            "Set-Location -LiteralPath '{}'",
            odd.display().to_string().replace('\'', "''")
        ));
        assert!(same(shown.folder(), &odd), "{:?}", shown.folders);
        assert_eq!(shown.runs, 1);
        // Not a folder of the disk.
        shown.run("cd HKCU:");
        assert_eq!(shown.folder(), None);
        shown.run("'при' + 'вет'; $env:TERM_PROGRAM; \"token:$env:ARKE_TERMINAL_TOKEN.\"");
        let screen = shown.screen();
        for wanted in ["\nпривет", "\nArke", "\ntoken:."] {
            assert!(screen.contains(wanted), "{wanted:?} in\n{screen}");
        }
        assert!(!screen.contains("7717"), "{screen}");
    }

    #[test]
    fn a_running_command_is_known_and_ctrl_c_ends_it() {
        let mut shown = Shown::new("");
        shown.terminal.text("ping -t 127.0.0.1\r");
        shown.until("the command", |s| s.terminal.state() == State::Running);
        assert!(shown.terminal.busy());
        assert!(!shown.terminal.can_go());
        let dir = shown.dir.path().to_owned();
        assert!(!shown.terminal.go(&dir));
        shown.shows("127.0.0.1: ");
        let prompts = shown.folders.len();
        shown.terminal.key("c", ctrl());
        shown.until("the prompt", |s| s.folders.len() > prompts);
        assert!(!shown.terminal.busy());
    }

    #[test]
    fn going_to_a_folder_keeps_what_is_typed() {
        for shell in [crate::find().unwrap(), windows_powershell()] {
            let name = shell.program.display().to_string();
            let mut shown = Shown::with(|options| options.shell = shell);
            let to = shown.dir.path().join("Папка [1] a'b");
            std::fs::create_dir(&to).unwrap();
            shown.terminal.text("echo half-typed");
            shown.shows("echo half-typed");
            assert!(shown.terminal.go(&to), "{name}");
            shown.until(&name, |s| same(s.folder(), &to));
            shown.shows("Папка [1] a'b> echo half-typed");
            assert!(!shown.dir.path().join("go.txt").exists(), "{name}");
            assert_eq!(shown.runs, 0);
            // The line goes on where it was.
            shown.run("-more");
            shown.shows("\nhalf-typed-more");
            // From the registry too.
            shown.run("cd HKCU:");
            assert_eq!(shown.folder(), None);
            assert!(shown.terminal.go(&to));
            shown.until(&name, |s| same(s.folder(), &to));
            // The key does nothing by itself, nor with a folder that isn't there.
            let missing = shown.dir.path().join("missing");
            assert!(shown.terminal.go(&missing));
            shown.until("the file", |s| !s.dir.path().join("go.txt").exists());
            shown.terminal.text("\x1b[24;8~");
            shown.run("echo still");
            assert!(same(shown.folder(), &to), "{name}: {:?}", shown.folders);
        }
    }

    /// The path goes to the shell as it is, whatever is in it.
    #[test]
    fn a_folder_isnt_read_as_a_command() {
        let mut shown = Shown::new("");
        let to = shown.dir.path().join("$(New-Item made -Type File);'`a");
        std::fs::create_dir(&to).unwrap();
        assert!(shown.terminal.go(&to));
        shown.until("the folder", |s| same(s.folder(), &to));
        shown.run("echo done");
        assert!(!shown.dir.path().join("made").exists());
        assert!(!to.join("made").exists());
    }

    #[test]
    fn a_forged_mark_in_a_file_says_nothing() {
        let mut shown = Shown::new("");
        // `\\host\share`, and a real folder.
        let forged = "a\x1b]7717;prompt;XFxob3N0XHNoYXJl\x07b\
                      \x1b]7717;00000000000000000000000000000000;prompt;QzpcV2luZG93cw==\x07c\
                      \x1b]7717;run\x07d";
        std::fs::write(shown.dir.path().join("forged.txt"), forged).unwrap();
        shown.run("Get-Content -Raw forged.txt; cmd /c type forged.txt");
        shown.shows("abcd");
        assert!(
            same(shown.folder(), shown.dir.path()),
            "{:?}",
            shown.folders
        );
        assert_eq!((shown.folders.len(), shown.runs), (2, 1));
    }

    #[test]
    fn the_last_commands_result_is_kept() {
        // What PSReadLine and the user's prompt are told of the last command.
        let mut shown = Shown::new(
            "$read = $function:PSConsoleHostReadLine\n\
             function global:PSConsoleHostReadLine { $global:seen = \"<$?>\"; & $read }\n\
             function global:prompt { \"[$?,$LASTEXITCODE]> \" }\n",
        );
        shown.run("cmd /c exit 7");
        shown.shows("\n[False,7]>");
        shown.run("\"seen $seen $LASTEXITCODE\"");
        shown.shows("\nseen <False> 7");
        shown.shows("\n[True,7]>");
        shown.run("\"seen $seen\"; \"errors: $($Error.Count)\"");
        shown.shows("\nseen <True>");
        shown.shows("\nerrors: 0");
    }

    #[test]
    fn without_psreadline_the_folder_is_said_and_nothing_more() {
        let mut shown = Shown::new("Remove-Module PSReadLine\n");
        assert!(!shown.terminal.can_go());
        assert!(!shown.terminal.busy());
        shown.terminal.text("cd \\; ping -n 3 127.0.0.1\r");
        assert!(shown.terminal.busy(), "Enter starts a command");
        shown.until("the prompt", |s| s.folders.len() == 2);
        assert!(!shown.terminal.busy());
        assert_eq!(shown.folder().and_then(Path::parent), None);
        shown.run("cmd /c exit 3");
        shown.run("\"<$?,$LASTEXITCODE>\"");
        shown.shows("3>");
    }

    #[test]
    fn strict_mode_and_stopping_on_errors_dont_break_the_prompt() {
        let mut shown =
            Shown::new("Set-StrictMode -Version Latest\n$global:ErrorActionPreference = 'Stop'\n");
        shown.run("Get-Item missing");
        shown.run("cd \\");
        assert_eq!(shown.folder().and_then(Path::parent), None);
        let to = shown.dir.path().to_owned();
        assert!(shown.terminal.go(&to));
        shown.until("the folder", |s| same(s.folder(), &to));
    }

    /// As fzf's key for folders does.
    #[test]
    fn a_key_that_changes_the_folder_says_so() {
        let mut shown = Shown::new(
            "Set-PSReadLineKeyHandler -Chord F8 -ScriptBlock { Set-Location \\; \
             [Microsoft.PowerShell.PSConsoleReadLine]::InvokePrompt() }\n",
        );
        shown.terminal.key("f8", Held::default());
        shown.until("the folder", |s| {
            s.folder().is_some_and(|f| f.parent().is_none())
        });
    }

    /// PSReadLine reads Ctrl with a letter by the keyboard layout in use, which may have no Latin
    /// letters: then Ctrl+C typed a letter. Passes whatever the layout is as the test runs.
    #[test]
    fn ctrl_letters_work_with_any_layout() {
        let mut shown = Shown::new("");
        shown.terminal.text("echo one two");
        shown.terminal.key("w", ctrl());
        shown.terminal.text("end");
        shown.shows("> echo one end");
        shown.terminal.key("c", ctrl());
        shown.until("the next prompt", |s| s.folders.len() == 2);
        assert_eq!(shown.runs, 0);
        shown.terminal.key("r", ctrl());
        shown.shows("bck-i-search");
    }

    #[test]
    fn keys_reach_the_shell() {
        let mut shown = Shown::new("");
        let keys = |shown: &Shown, keys: &[(&str, Held)]| {
            for (key, held) in keys {
                assert!(shown.terminal.key(key, *held), "{key}");
            }
        };
        let none = Held::default();
        let shift = Held {
            shift: true,
            ..none
        };
        shown.terminal.text("echo one two");
        // A word back, its deletion, the line's ends.
        shown.shows("echo one two");
        keys(&shown, &[("backspace", ctrl())]);
        shown.until("one word less", |s| !s.screen().contains("two"));
        keys(&shown, &[("left", ctrl()), ("delete", none)]);
        shown.shows("echo ne");
        shown.terminal.text("О");
        keys(&shown, &[("end", none), ("backspace", none)]);
        shown.terminal.text("Ж");
        keys(&shown, &[("home", none), ("right", ctrl())]);
        shown.terminal.text("я");
        shown.shows("echo яОneЖ");
        // The selection with Shift, Ctrl+Delete for a word.
        keys(&shown, &[("end", shift), ("delete", none)]);
        shown.terminal.text("a bb");
        keys(&shown, &[("home", none), ("delete", ctrl())]);
        shown.shows(">  яa bb");
        keys(&shown, &[("escape", none)]);
        shown.until("an empty line", |s| !s.screen().contains("echo"));
        // Completion forward and back again, and the list Ctrl+Space shows.
        for name in ["aa1", "aa2", "aa3"] {
            std::fs::write(shown.dir.path().join(name), "").unwrap();
        }
        shown.terminal.text("gi aa");
        keys(&shown, &[("tab", none), ("tab", none), ("tab", shift)]);
        shown.shows(r"gi .\aa1");
        keys(&shown, &[("escape", none)]);
        shown.terminal.text("gi aa");
        keys(&shown, &[("space", ctrl())]);
        shown.shows("aa3");
        // A line more, not run.
        keys(&shown, &[("escape", none)]);
        shown.until("the list to go", |s| !s.screen().contains("aa3"));
        keys(&shown, &[("escape", none)]);
        shown.until("an empty line", |s| !s.screen().contains("gi"));
        shown.terminal.text("'a");
        keys(&shown, &[("enter", shift)]);
        shown.run("b'.Length");
        shown.shows("\n3");
    }

    #[test]
    fn the_shell_ends_by_itself_or_with_the_terminal() {
        let mut shown = Shown::new("");
        shown.terminal.text("exit 5\r");
        shown.until("the end", |s| s.ended);
        assert_eq!(shown.exit, Some(5));
        assert_eq!(shown.terminal.state(), State::Exited);
        shown.terminal.text("nobody reads this\r");

        // With a command still running, which ends as well.
        let mut shown = Shown::new("");
        shown.terminal.text("ping -t 127.0.0.1\r");
        shown.shows("127.0.0.1: ");
        let Shown {
            terminal, events, ..
        } = shown;
        drop(terminal);
        let end = Instant::now() + LONG;
        loop {
            match events.recv_timeout(Duration::from_millis(100)) {
                Ok(Event::Exited(_)) => break,
                _ => assert!(Instant::now() < end, "the shell goes on"),
            }
        }
    }

    /// A program with a window of its own (here: no console) outlives the terminal.
    #[test]
    fn what_was_started_stays() {
        let mut shown = Shown::new("");
        shown.run(
            "$p = Start-Process ping '-n 60 127.0.0.1' -WindowStyle Hidden -PassThru; \
             \"pid=$($p.Id).\"",
        );
        let screen = shown.screen();
        let pid = screen
            .lines()
            .find_map(|line| line.strip_prefix("pid=")?.strip_suffix('.'))
            .unwrap_or_else(|| panic!("no pid in\n{screen}"))
            .to_owned();
        shown.terminal.text("exit\r");
        shown.until("the end", |s| s.ended);
        let ended = std::process::Command::new("taskkill")
            .args(["/F", "/PID", &pid])
            .output()
            .unwrap();
        assert!(ended.status.success(), "{pid} was gone already: {ended:?}");
    }

    #[test]
    fn much_output_neither_stops_the_screen_nor_gets_lost() {
        let mut shown = Shown::new("");
        let prompts = shown.folders.len();
        shown.terminal.text("1..30000; 'the ' + 'end'\r");
        let mut longest = Duration::ZERO;
        let end = Instant::now() + LONG;
        while shown.folders.len() == prompts {
            let asked = Instant::now();
            let _ = shown.terminal.frame();
            longest = longest.max(asked.elapsed());
            while let Ok(event) = shown.events.try_recv() {
                if let Event::Prompt(folder) = event {
                    shown.folders.push(folder);
                }
            }
            std::thread::sleep(Duration::from_millis(4));
            assert!(Instant::now() < end);
        }
        shown.shows("\nthe end");
        assert!(longest < Duration::from_millis(500), "waited {longest:?}");
        assert!(shown.terminal.frame().history <= 10_000);
    }

    /// Which Windows 10's console keeps to itself.
    #[cfg(bundled_console)]
    #[test]
    fn a_program_gets_the_mouse_and_the_whole_screen() {
        if console().is_none() {
            return;
        }
        let mut shown = Shown::new("");
        let at = crate::Spot { row: 0, column: 0 };
        let click = crate::Mouse::Down(crate::Button::Left);
        assert!(!shown.terminal.mouse(click, at, Held::default()));
        shown.run("echo before");
        // Put together there, so that the command itself doesn't show it.
        shown.terminal.text(
            "$e = [char]27; [Console]::Write(\"$e[?1049h$e[?1000h$e[?1006h\" + 'full' + 'screen'); \
             $null = [Console]::ReadLine(); [Console]::Write(\"$e[?1006l$e[?1000l$e[?1049l\")\r",
        );
        shown.shows("fullscreen");
        assert!(shown.terminal.wants_mouse());
        assert!(!shown.screen().contains("before"), "{}", shown.screen());
        assert!(shown.terminal.mouse(click, at, Held::default()));
        let prompts = shown.folders.len();
        shown.terminal.key("enter", Held::default());
        shown.until("the prompt", |s| s.folders.len() > prompts);
        shown.shows("before");
        assert!(!shown.terminal.wants_mouse());
    }

    /// What `path_argument` writes is one argument, the path itself, and inserting it runs nothing.
    fn paths_come_back(mut shown: Shown) {
        let out = shown.dir.path().join("out.txt");
        shown.run(&format!(
            "function global:put {{ [IO.File]::WriteAllLines('{}', [string[]]$args) }}",
            out.display().to_string().replace('\'', "''")
        ));
        let (prompts, runs) = (shown.folders.len(), shown.runs);
        shown.terminal.text("put ");
        for (path, _) in crate::paths::NAMES {
            let written = crate::path_argument(path).unwrap();
            shown.terminal.paste(&format!("{written} "));
        }
        shown.shows("'~'");
        assert_eq!((shown.folders.len(), shown.runs), (prompts, runs));
        assert!(!out.exists());
        shown.terminal.key("enter", Held::default());
        shown.until("the prompt", |s| s.folders.len() > prompts);
        let got = std::fs::read_to_string(out).unwrap();
        let got: Vec<&str> = got.lines().collect();
        let wanted: Vec<&str> = crate::paths::NAMES.iter().map(|(path, _)| *path).collect();
        assert_eq!(got, wanted);
    }

    #[test]
    fn a_path_inserted_is_one_argument() {
        paths_come_back(Shown::new(""));
    }

    /// With Windows 10's own console its PSReadLine loses Cyrillic capitals under a Cyrillic layout.
    #[cfg(bundled_console)]
    #[test]
    fn a_path_inserted_is_one_argument_in_windows_powershell() {
        if console().is_none() {
            return;
        }
        paths_come_back(Shown::with(|options| options.shell = windows_powershell()));
    }

    /// As much as the panel inserts at most goes in within a time one waits for.
    #[test]
    fn many_paths_are_inserted_soon() {
        let mut shown = Shown::new("");
        let paths = r"C:\some\folder\file.txt ".repeat(32_000 / 25);
        shown.terminal.paste(&format!("{paths}'end'"));
        shown.shows("'end'");
        assert_eq!(shown.runs, 0);
    }

    /// Only a program that asked for it is told pasted text from keys.
    #[test]
    fn a_program_says_whether_it_takes_pastes() {
        let mut shown = Shown::new("");
        assert!(!shown.terminal.takes_paste());
        shown
            .terminal
            .text("[Console]::Write([char]27 + '[?2004h'); 'asked'; $null = [Console]::ReadLine(); [Console]::Write([char]27 + '[?2004l')\r");
        shown.shows("\nasked");
        // Windows 10's own console keeps that to itself.
        if console().is_some() && crate::console_version().is_some() {
            shown.until("the mode", |s| s.terminal.takes_paste());
        }
        let prompts = shown.folders.len();
        shown.terminal.key("enter", Held::default());
        shown.until("the prompt", |s| s.folders.len() > prompts);
        assert!(!shown.terminal.takes_paste());
    }

    #[test]
    fn the_shell_learns_its_size() {
        let mut shown = Shown::new("");
        shown.terminal.resize(Size::new(63, 17));
        // The console takes the size in on a thread of its own.
        shown.run("Start-Sleep -Milliseconds 300; \"size $([Console]::WindowWidth)x$([Console]::WindowHeight)\"");
        shown.shows("size 63x17");
        shown.terminal.resize(Size::new(2, 1));
        shown.terminal.resize(Size::new(120, 40));
        shown.run("echo fine");
        shown.shows("fine");
    }

    #[test]
    fn a_shell_that_isnt_there_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let mut options = options(dir.path(), "");
        options.folder = dir.path().join("missing");
        let started = Terminal::start(&options, |_| {});
        assert!(matches!(started, Err(StartError::System(_))));
        options.folder = dir.path().to_owned();
        options.shell.program = dir.path().join("pwsh.exe");
        let started = Terminal::start(&options, |_| {});
        assert!(matches!(started, Err(StartError::System(_))));
    }
}
