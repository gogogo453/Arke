// Copyright (C) 2026 gogogo453
// SPDX-License-Identifier: AGPL-3.0-only

//! GPUI tests for the built-in terminal (`terminal.rs`, `workspace/terminal_panel.rs`), with a real
//! PowerShell: without the user's profile, and writing neither to their history nor to zoxide's
//! folders. The screen is read as a screen reader reads it.

use gpui::{ClipboardItem, ExternalPaths, FileDropEvent, Modifiers, MouseButton, point, px};

use super::kit::{change, current, draw, wait};
use super::screen::{self, Screen};
use super::*;
use crate::quit::{self, QuitReason};
use crate::terminal::{TerminalGoHere, TerminalInsertSelected, TestShell, ToggleTerminal};

/// Real folders, which the list has too: `one`, `two` and `a [b] c`.
struct Place {
    dir: tempfile::TempDir,
    root: PathBuf,
    fs: Arc<FakeFs>,
    /// What would copy, move or open files.
    system: Arc<FakeShell>,
}

impl Place {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        // The shell says long names where %TEMP% has a short one.
        let root = std::fs::canonicalize(dir.path()).unwrap();
        let root = PathBuf::from(root.to_str().unwrap().trim_start_matches(r"\\?\"));
        let fs = FakeFs::new();
        let names = ["one", "two", "a [b] c"];
        fs.insert_dir(root.clone(), names.map(super::dir).to_vec());
        for name in names {
            std::fs::create_dir(root.join(name)).unwrap();
            fs.insert_dir(root.join(name), vec![file("x.txt", 1)]);
        }
        Self {
            dir,
            root,
            fs,
            system: Arc::default(),
        }
    }

    fn shell(&self) -> TestShell {
        TestShell {
            arguments: vec!["-NoProfile".to_owned()],
            first: "Set-PSReadLineOption -HistorySaveStyle SaveNothing\n\
                    try { Set-PSReadLineOption -PredictionSource None } catch { }\n\
                    function global:prompt { \"$(Split-Path -Leaf $PWD)>\" }"
                .to_owned(),
            environment: vec![(
                "_ZO_DATA_DIR".to_owned(),
                self.dir.path().join("zoxide").display().to_string(),
            )],
        }
    }

    /// A window showing `root`, with a screen reader.
    fn window<'a>(
        &self,
        cx: &'a mut TestAppContext,
    ) -> (Entity<Workspace>, &'a mut VisualTestContext) {
        cx.update(|cx| cx.set_global(self.shell()));
        self.only_window(cx)
    }

    fn only_window<'a>(
        &self,
        cx: &'a mut TestAppContext,
    ) -> (Entity<Workspace>, &'a mut VisualTestContext) {
        let start = self.root.to_str().unwrap();
        let (ws, cx) =
            setup_workspace_with(cx, Arc::clone(&self.fs), Arc::clone(&self.system), start);
        shows(&ws, cx, &self.root);
        screen::connect(cx);
        (ws, cx)
    }

    /// The same with the terminal open at its first prompt.
    fn terminal<'a>(
        &self,
        cx: &'a mut TestAppContext,
    ) -> (Entity<Workspace>, &'a mut VisualTestContext) {
        let (ws, cx) = self.window(cx);
        cx.simulate_keystrokes("ctrl-`");
        let name = self.root.file_name().unwrap().to_str().unwrap();
        says(cx, &format!("{name}>"));
        (ws, cx)
    }
}

/// Waits until the active pane shows `folder`.
fn shows(ws: &Entity<Workspace>, cx: &mut VisualTestContext, folder: &Path) {
    wait(cx, &format!("{} is shown", folder.display()), |cx| {
        let view = ws.update(cx, |ws, _| ws.active_view().clone());
        view.update(cx, |view, _| loaded(folder.to_str().unwrap())(view))
    });
}

/// The terminal's text; `None` while it is closed.
fn text(cx: &mut VisualTestContext) -> Option<String> {
    let screen = Screen::read(cx);
    let text = screen.with_role("Terminal").next();
    text.map(|node| node.value().to_owned())
}

/// Waits until the last line of the terminal is `line`.
fn says(cx: &mut VisualTestContext, line: &str) {
    let mut last = None;
    let end = Instant::now() + Duration::from_secs(40);
    while last.as_deref().and_then(|text: &str| text.lines().last()) != Some(line) {
        assert!(Instant::now() < end, "no {line:?} in {last:?}");
        std::thread::sleep(Duration::from_millis(5));
        last = text(cx);
    }
}

/// Types `command`, runs it, and waits for the prompt after it.
fn run(cx: &mut VisualTestContext, command: &str, prompt: &str) {
    cx.simulate_input(command);
    cx.simulate_keystrokes("enter");
    says(cx, prompt);
}

/// Waits until the terminal has `line`.
fn has(cx: &mut VisualTestContext, line: &str) {
    wait(cx, line, |cx| {
        text(cx).is_some_and(|text| text.lines().any(|shown| shown == line))
    });
}

/// Types `command`, runs it, and waits for the line `output`.
fn run_for(cx: &mut VisualTestContext, command: &str, output: &str) {
    cx.simulate_input(command);
    cx.simulate_keystrokes("enter");
    has(cx, output);
}

/// Waits until what is typed at the prompt is `line`: whatever the width, and spaces at its end
/// can't be seen.
fn typed(cx: &mut VisualTestContext, line: &str) {
    let mut last = String::new();
    let end = Instant::now() + Duration::from_secs(40);
    while last.rsplit_once('>').map(|(_, typed)| typed) != Some(line) {
        assert!(Instant::now() < end, "no {line:?} in {last:?}");
        std::thread::sleep(Duration::from_millis(5));
        last = text(cx).unwrap_or_default().replace('\n', "");
        last.truncate(last.trim_end().len());
    }
}

/// Whether the panel's bar says `note`.
fn noted(cx: &mut VisualTestContext, note: &str) -> bool {
    Screen::read(cx)
        .with_role("Alert")
        .any(|node| node.label() == note)
}

/// Takes the keyboard to the files, as the command palette does when it closes.
fn to_the_files(cx: &mut VisualTestContext) {
    cx.simulate_keystrokes("ctrl-shift-p escape");
    cx.run_until_parked();
    assert!(!has_keyboard(cx));
}

/// Selects the items `names` in the list.
fn select(ws: &Entity<Workspace>, cx: &mut VisualTestContext, names: &[&str]) {
    let view = ws.update(cx, |ws, _| ws.active_view().clone());
    view.update(cx, |view, cx| {
        view.selection.clear();
        (view.selection).select_names(names.iter().map(|name| Arc::from(*name)));
        cx.notify();
    });
    cx.run_until_parked();
}

/// Lets go of `paths`, dragged from another program, on the terminal. Returns what the cursor
/// showed over it.
fn drop_on_terminal(
    cx: &mut VisualTestContext,
    paths: &[&str],
) -> Option<crate::platform::DropEffect> {
    let position = super::kit::bounds(cx, "terminal-screen").center();
    let _ = crate::platform::sys::take_shown_drop_effect();
    cx.simulate_event(FileDropEvent::Entered {
        position,
        paths: ExternalPaths(paths.iter().map(PathBuf::from).collect()),
    });
    cx.simulate_event(FileDropEvent::Pending { position });
    cx.run_until_parked();
    let shown = crate::platform::sys::take_shown_drop_effect().flatten();
    cx.simulate_event(FileDropEvent::Submit { position });
    cx.run_until_parked();
    shown
}

/// Starts a command that doesn't end.
fn keep_busy(ws: &Entity<Workspace>, cx: &mut VisualTestContext) {
    cx.simulate_input("'on'; Start-Sleep 600");
    cx.simulate_keystrokes("enter");
    says(cx, "on");
    wait(cx, "it runs", |cx| {
        ws.update(cx, |ws, cx| ws.terminal_busy(cx))
    });
}

fn has_keyboard(cx: &mut VisualTestContext) -> bool {
    Screen::read(cx)
        .focused()
        .is_some_and(|node| node.role() == "Terminal")
}

fn asked(cx: &mut VisualTestContext) -> bool {
    Screen::read(cx).find(&t!("terminal.busy_title")).is_some()
}

/// Keys and text go to the shell while it has the keyboard, Arke's shortcuts among them; the
/// panel's key closes it, and opens it with everything still there.
#[gpui::test]
fn the_terminal_has_the_keyboard(cx: &mut TestAppContext) {
    let place = Place::new();
    let (ws, cx) = place.terminal(cx);
    assert!(has_keyboard(cx));
    run_for(cx, "'x' * 3; $global:kept = 'КЕПТ'.ToLower()", "xxx");
    // Ctrl+W deletes a word there, and closes no tab; neither does Ctrl+T open one.
    cx.simulate_input("'a' + 'b'");
    cx.simulate_keystrokes("ctrl-w ctrl-t f5 backspace backspace");
    cx.simulate_keystrokes("escape");
    assert_eq!(ws.update(cx, |ws, cx| tab_paths(ws, cx).len()), 1);
    // The command palette stays Arke's.
    cx.simulate_keystrokes("ctrl-shift-p");
    cx.run_until_parked();
    assert!(!has_keyboard(cx), "the palette has it");
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    // It gives the keyboard to the files, and the terminal's key gives it to the terminal.
    assert!(!has_keyboard(cx));
    cx.simulate_keystrokes("ctrl-`");
    assert!(has_keyboard(cx));

    cx.simulate_keystrokes("ctrl-`");
    assert_eq!(text(cx), None);
    assert!(!has_keyboard(cx));
    // On a Russian keyboard the key is a letter. Known only where that is the layout.
    let russian = arke_terminal::us_key("Ё").is_some();
    cx.simulate_keystrokes(if russian { "ctrl-Ё" } else { "ctrl-`" });
    assert!(text(cx).is_some_and(|text| text.contains("xxx")));
    run_for(cx, "$kept + 1", "кепт1");
    assert!(current(cx).terminal.open);
}

/// Without the terminal nothing of it is there: no panel, no shell.
#[gpui::test]
fn no_shell_starts_with_the_window(cx: &mut TestAppContext) {
    let place = Place::new();
    // Without a `TestShell` starting one panics.
    let (ws, cx) = place.only_window(cx);
    draw(cx);
    assert_eq!(text(cx), None);
    assert!(ws.update(cx, |ws, cx| !ws.terminal_busy(cx)));
}

/// The pane goes where the shell goes, in the active tab, and the keyboard stays. Not with that
/// turned off, and not when the user went elsewhere while the command ran.
#[gpui::test]
fn the_pane_follows_the_shell(cx: &mut TestAppContext) {
    let place = Place::new();
    let (ws, cx) = place.terminal(cx);
    run(cx, "cd 'a `[b`] c'", "a [b] c>");
    shows(&ws, cx, &place.root.join("a [b] c"));
    assert!(has_keyboard(cx));
    run(cx, "cd ../one", "one>");
    shows(&ws, cx, &place.root.join("one"));

    change(cx, |s| s.terminal.follow = false);
    run(cx, "cd ../two", "two>");
    cx.run_until_parked();
    shows(&ws, cx, &place.root.join("one"));
    change(cx, |s| s.terminal.follow = true);

    cx.simulate_input("sleep 2; cd ..");
    cx.simulate_keystrokes("enter");
    wait(cx, "it runs", |cx| {
        ws.update(cx, |ws, cx| ws.terminal_busy(cx))
    });
    let elsewhere = place.root.join("a [b] c");
    let to = elsewhere.clone();
    let view = ws.update(cx, |ws, _| ws.active_view().clone());
    view.update(cx, |view, cx| view.navigate(to, NavKind::New, cx));
    shows(&ws, cx, &elsewhere);
    let name = place.root.file_name().unwrap().to_str().unwrap().to_owned();
    says(cx, &format!("{name}>"));
    shows(&ws, cx, &elsewhere);
}

/// The button takes the shell to the folder shown, with what was typed kept, and that moves no
/// pane. A page isn't a folder to go to.
#[gpui::test]
fn the_shell_goes_to_the_folder_shown(cx: &mut TestAppContext) {
    let place = Place::new();
    let (ws, cx) = place.terminal(cx);
    let odd = place.root.join("a [b] c");
    let to = odd.clone();
    let view = ws.update(cx, |ws, _| ws.active_view().clone());
    view.update(cx, |view, cx| view.navigate(to, NavKind::New, cx));
    shows(&ws, cx, &odd);
    cx.simulate_keystrokes("ctrl-` ctrl-`");
    assert!(has_keyboard(cx), "closed and opened");
    cx.simulate_input("'typed'");
    let name = place.root.file_name().unwrap().to_str().unwrap().to_owned();
    says(cx, &format!("{name}>'typed'"));
    screen::click(cx, &t!("terminal.go_here"));
    says(cx, "a [b] c>'typed'");
    cx.simulate_keystrokes("enter");
    says(cx, "a [b] c>");
    shows(&ws, cx, &odd);

    open_home(cx, false);
    let screen = Screen::read(cx);
    let go = screen.named(&t!("terminal.go_here"));
    assert!(
        go.json()["aria"]["disabled"].as_bool().unwrap_or_default(),
        "{}",
        go.json()
    );
    cx.dispatch_action(TerminalGoHere);
    says(cx, "a [b] c>");
}

/// Several lines are only pasted once the user agreed, having seen them.
#[gpui::test]
fn several_lines_are_pasted_after_a_question(cx: &mut TestAppContext) {
    let place = Place::new();
    let (_ws, cx) = place.terminal(cx);
    let name = place.root.file_name().unwrap().to_str().unwrap().to_owned();
    cx.write_to_clipboard(ClipboardItem::new_string("'one line'".into()));
    cx.simulate_keystrokes("ctrl-v");
    says(cx, &format!("{name}>'one line'"));
    cx.simulate_keystrokes("escape");
    says(cx, &format!("{name}>"));
    cx.write_to_clipboard(ClipboardItem::new_string("'1st'\n'2nd'\n".into()));
    cx.simulate_keystrokes("ctrl-v");
    assert!(Screen::read(cx).find(&t!("terminal.paste_title")).is_some());
    cx.simulate_keystrokes("escape");
    assert!(Screen::read(cx).find(&t!("terminal.paste_title")).is_none());
    says(cx, &format!("{name}>"));
    cx.simulate_keystrokes("shift-insert");
    screen::click(cx, &t!("terminal.paste"));
    wait(cx, "both lines", |cx| {
        text(cx).is_some_and(|text| text.contains("1st") && text.contains("2nd"))
    });
    assert!(Screen::read(cx).find(&t!("terminal.paste_title")).is_none());
}

/// What is selected with the pointer is copied by Ctrl+C, which without a selection interrupts.
#[gpui::test]
fn a_selection_is_copied_and_ctrl_c_interrupts(cx: &mut TestAppContext) {
    let place = Place::new();
    let (ws, cx) = place.terminal(cx);
    run_for(cx, "cls; 'some words'", "some words");
    let name = place.root.file_name().unwrap().to_str().unwrap().to_owned();
    says(cx, &format!("{name}>"));
    let text = text(cx).unwrap();
    assert!(text.starts_with("some words"), "{text:?}");
    let at =
        super::kit::bounds(cx, "terminal-screen").origin + gpui::point(gpui::px(4.), gpui::px(4.));
    super::kit::double_click_at(cx, at);
    cx.write_to_clipboard(ClipboardItem::new_string("before".into()));
    cx.simulate_keystrokes("ctrl-c");
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied.as_deref(), Some("some"));
    keep_busy(&ws, cx);
    cx.simulate_keystrokes("ctrl-c");
    says(cx, &format!("{name}>"));
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied.as_deref(), Some("some"));
}

/// The shell's own end closes the panel; opening it starts a new one.
#[gpui::test]
fn exit_closes_the_panel(cx: &mut TestAppContext) {
    let place = Place::new();
    let (_ws, cx) = place.terminal(cx);
    cx.simulate_input("$old = 1; exit");
    cx.simulate_keystrokes("enter");
    wait(cx, "the panel closes", |cx| text(cx).is_none());
    assert!(!has_keyboard(cx));
    assert!(!current(cx).terminal.open);
    cx.dispatch_action(ToggleTerminal);
    let name = place.root.file_name().unwrap().to_str().unwrap().to_owned();
    says(cx, &format!("{name}>"));
    run_for(cx, "\"old: $old.\"", "old: .");
}

/// A window closes without a question while the shell waits, and asks while a command runs.
#[gpui::test]
fn closing_asks_only_while_a_command_runs(cx: &mut TestAppContext) {
    let place = Place::new();
    let (ws, cx) = place.terminal(cx);
    assert!(cx.simulate_close(), "idle");
    keep_busy(&ws, cx);
    assert!(!cx.simulate_close());
    assert!(asked(cx));
    cx.simulate_keystrokes("escape");
    assert!(!asked(cx));
    // Also with the panel closed, and by the last tab.
    cx.dispatch_action(ToggleTerminal);
    cx.dispatch_action(ToggleTerminal);
    ws.update_in(cx, |ws, window, cx| ws.close_tab(0, window, cx));
    assert!(asked(cx));
    assert_eq!(cx.windows().len(), 1);
    screen::click(cx, &t!("terminal.busy_close"));
    cx.run_until_parked();
    assert!(cx.windows().is_empty());
}

/// Quitting asks too, in the window with the command; not when another program wants it.
#[gpui::test]
fn quitting_asks_while_a_command_runs(cx: &mut TestAppContext) {
    let place = Place::new();
    let (ws, cx) = place.terminal(cx);
    keep_busy(&ws, cx);
    cx.update(|_, cx| quit::quit(QuitReason::User, cx));
    cx.run_until_parked();
    assert!(asked(cx) && !quit::quit_noted());
    screen::click(cx, &t!("confirm.cancel"));
    assert!(!asked(cx) && !quit::quit_noted());
    cx.update(|_, cx| quit::quit(QuitReason::User, cx));
    cx.run_until_parked();
    screen::click(cx, &t!("terminal.busy_quit"));
    assert!(quit::quit_noted());
}

/// A terminal left open comes back with the first window, and doesn't take the keyboard.
#[gpui::test]
fn an_open_terminal_comes_back(cx: &mut TestAppContext) {
    let place = Place::new();
    cx.update(|cx| {
        let store = crate::settings::SettingsStore::global(cx);
        store.update(cx, |s, cx| {
            s.loaded = true;
            s.update(|st| st.terminal.open = true, cx);
        });
    });
    let (_ws, cx) = place.window(cx);
    let name = place.root.file_name().unwrap().to_str().unwrap().to_owned();
    says(cx, &format!("{name}>"));
    assert!(!has_keyboard(cx));
}

/// Settings › About names the console this build has inside, and its version; nothing without one.
#[gpui::test]
fn about_says_which_console_is_inside(cx: &mut TestAppContext) {
    let place = Place::new();
    let (_ws, cx) = place.only_window(cx);
    cx.simulate_resize(gpui::size(gpui::px(1400.), gpui::px(3000.)));
    cx.dispatch_action(crate::workspace::OpenSettings);
    cx.run_until_parked();
    settings_category(cx, &t!("settings.about"));
    cx.run_until_parked();
    let Some(version) = arke_terminal::console_version() else {
        assert_eq!(cx.debug_bounds("about-console"), None);
        return;
    };
    assert_eq!(version, include_str!("../../../terminal/console/VERSION"));
    let line = t!("terminal.about_console", version = version);
    assert!(line.contains(version));
    let screen = Screen::read(cx);
    assert!(screen.nodes().any(|node| node.value() == line), "{line}");
    let drawn = cx
        .debug_bounds("about-console")
        .expect("the console's line");
    let fork = cx.debug_bounds("about-fork").expect("the fork's line");
    assert!(fork.bottom() <= drawn.top(), "{fork:?} {drawn:?}");
}

/// Files of another program let go on the terminal have their paths inserted after what is typed,
/// and nothing else happens: no Enter, no copy. What the shell can't reach is left out and said.
#[gpui::test]
fn files_dropped_from_another_program_are_inserted(cx: &mut TestAppContext) {
    let place = Place::new();
    let (ws, cx) = place.terminal(cx);
    cx.simulate_input("echo ");
    to_the_files(cx);
    assert!(!has_keyboard(cx));
    let shown = drop_on_terminal(cx, &[r"Z:\plain.txt", r"Z:\it's $(1)", r"\\srv\share\a b"]);
    assert_eq!(shown, Some(crate::platform::DropEffect::Link));
    let first = r"echo Z:\plain.txt 'Z:\it''s $(1)' '\\srv\share\a b'";
    typed(cx, first);
    assert!(has_keyboard(cx), "typing goes on there");
    assert!(!noted(cx, &t!("terminal.left_out")));

    drop_on_terminal(
        cx,
        &[
            "sftp://me@host/a.txt",
            "archive://C:/t/pack.zip!/a.txt",
            r"Z:\b",
            "::{645FF040-5081-101B-9F08-00AA002F954E}",
            "Z:\\c\nexit",
        ],
    );
    typed(cx, &format!(r"{first} Z:\b"));
    assert!(noted(cx, &t!("terminal.left_out")));
    drop_on_terminal(cx, &["sftp://me@host/a.txt"]);
    assert!(noted(cx, &t!("terminal.no_path")));
    typed(cx, &format!(r"{first} Z:\b"));
    assert!(place.system.ops().is_empty());
    assert!(ws.update(cx, |ws, cx| !ws.terminal_busy(cx)));
}

/// An item dragged from Arke's own list: the panel shows it takes it, and only its path goes there.
#[gpui::test]
fn an_item_dragged_from_the_list_is_inserted(cx: &mut TestAppContext) {
    let place = Place::new();
    let (ws, cx) = place.terminal(cx);
    let view = ws.update(cx, |ws, _| ws.active_view().clone());
    let (bounds, row) = view.update(cx, |v, _| (v.list_bounds_for_test(), v.row_height()));
    let start = point(bounds.left() + px(60.), bounds.top() + row * 0.5);
    let over = super::kit::bounds(cx, "terminal-screen").center();
    // Shift would move it into a folder.
    let held = Modifiers::shift();
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    for to in [
        start + point(px(30.), px(4.)),
        over,
        over + point(px(1.), px(0.)),
    ] {
        cx.simulate_mouse_move(to, Some(MouseButton::Left), held);
    }
    cx.run_until_parked();
    assert!(cx.update(|_, cx| cx.has_active_drag() && crate::explorer::drop_over("terminal", cx)));
    cx.simulate_mouse_up(over + point(px(1.), px(0.)), MouseButton::Left, held);
    let path = place.root.join("a [b] c");
    typed(cx, &format!("'{}'", path.display()));
    assert!(has_keyboard(cx));
    assert!(place.system.ops().is_empty());
    shows(&ws, cx, &place.root);
}

/// The command inserts the paths of the selection, from the files, from the terminal, and by its
/// button; with nothing selected, or a page shown, it says so and leaves the keyboard alone.
#[gpui::test]
fn the_selections_paths_are_inserted(cx: &mut TestAppContext) {
    let place = Place::new();
    let (ws, cx) = place.terminal(cx);
    let (one, odd) = (place.root.join("one"), place.root.join("a [b] c"));
    let (one, odd) = (one.display(), odd.display());
    select(&ws, cx, &["one", "a [b] c"]);
    cx.simulate_keystrokes("alt-`");
    let both = format!("'{odd}' {one}");
    typed(cx, &both);
    to_the_files(cx);
    select(&ws, cx, &["one"]);
    cx.simulate_keystrokes("alt-`");
    typed(cx, &format!("{both} {one}"));
    assert!(has_keyboard(cx));
    cx.simulate_keystrokes("escape");
    typed(cx, "");
    screen::click(cx, &t!("terminal.insert_selected"));
    typed(cx, &one.to_string());
    assert!(has_keyboard(cx));

    to_the_files(cx);
    select(&ws, cx, &[]);
    cx.dispatch_action(TerminalInsertSelected);
    assert!(noted(cx, &t!("terminal.none_selected")));
    assert!(!has_keyboard(cx));
    select(&ws, cx, &["one"]);
    open_home(cx, false);
    cx.dispatch_action(TerminalInsertSelected);
    assert!(noted(cx, &t!("terminal.none_selected")));
    typed(cx, &one.to_string());
}

/// With the panel closed the command opens it, and the paths wait for the first prompt.
#[gpui::test]
fn the_selections_paths_open_the_terminal(cx: &mut TestAppContext) {
    let place = Place::new();
    let (ws, cx) = place.window(cx);
    select(&ws, cx, &["one", "two"]);
    cx.dispatch_action(TerminalInsertSelected);
    assert!(has_keyboard(cx));
    let (one, two) = (place.root.join("one"), place.root.join("two"));
    typed(cx, &format!("{} {}", one.display(), two.display()));
    // Closed, the shell goes on, and gets them at once.
    cx.simulate_keystrokes("escape ctrl-`");
    assert_eq!(text(cx), None);
    select(&ws, cx, &["two"]);
    cx.dispatch_action(TerminalInsertSelected);
    typed(cx, &two.display().to_string());
}

/// What is selected on a server isn't inserted as if it were a file here.
#[gpui::test]
fn a_servers_items_arent_inserted(cx: &mut TestAppContext) {
    let place = Place::new();
    let server = PathBuf::from("sftp://me@host/docs");
    place.fs.insert_dir(server.clone(), vec![file("a.txt", 1)]);
    let (ws, cx) = place.terminal(cx);
    let view = ws.update(cx, |ws, _| ws.active_view().clone());
    view.update(cx, |view, cx| {
        view.navigate(server.clone(), NavKind::New, cx);
    });
    shows(&ws, cx, &server);
    select(&ws, cx, &["a.txt"]);
    cx.dispatch_action(TerminalInsertSelected);
    assert!(noted(cx, &t!("terminal.no_path")));
    typed(cx, "");
}

/// A running command gets no paths, which it could take for keys; one that tells a paste from
/// keys gets them.
#[gpui::test]
fn a_running_command_gets_paths_only_as_a_paste(cx: &mut TestAppContext) {
    let place = Place::new();
    let (ws, cx) = place.terminal(cx);
    select(&ws, cx, &["one"]);
    keep_busy(&ws, cx);
    cx.simulate_keystrokes("alt-`");
    assert!(noted(cx, &t!("terminal.insert_busy")));
    drop_on_terminal(cx, &[r"Z:\a"]);
    assert!(noted(cx, &t!("terminal.insert_busy")));
    cx.simulate_keystrokes("ctrl-c");
    let name = place.root.file_name().unwrap().to_str().unwrap().to_owned();
    says(cx, &format!("{name}>"));
    assert!(!text(cx).unwrap().contains(r"Z:\a"));

    if arke_terminal::console_version().is_none() {
        return;
    }
    cx.simulate_input(
        "[Console]::Write([char]27 + '[?2004h'); 'asks'; \"got <$([Console]::ReadLine())>\"; \
         [Console]::Write([char]27 + '[?2004l')",
    );
    cx.simulate_keystrokes("enter");
    has(cx, "asks");
    drop_on_terminal(cx, &[r"Z:\a"]);
    wait(cx, "the path", |cx| {
        text(cx).is_some_and(|text| text.contains(r"Z:\a"))
    });
    cx.simulate_keystrokes("enter");
    wait(cx, "what it got", |cx| {
        text(cx).is_some_and(|text| text.contains("got <") && text.contains(r"Z:\a"))
    });
}
