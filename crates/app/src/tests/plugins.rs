// Copyright (C) 2026 gogogo453
// SPDX-License-Identifier: AGPL-3.0-only

//! GPUI tests for plugins (`plugins.rs`): off until turned on in Settings, then in the menus, the
//! palette and the shortcuts, and what their answers do in the pane.

use super::kit::{change, draw_and_click as click, wait};
use super::*;
use crate::settings::Settings;

/// A plugins folder with one plugin, whose program is a batch file that says `says`.
fn plugin(says: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let own = dir.path().join("marks");
    std::fs::create_dir(&own).unwrap();
    let manifest = r#"{
        "id": "marks", "name": "Marks", "run": "marks.cmd",
        "commands": [
            { "id": "mark", "name": "Mark it", "types": ["txt"] },
            { "id": "all", "name": "Mark all", "on": ["background"] }
        ]
    }"#;
    std::fs::write(own.join("plugin.json"), manifest).unwrap();
    // `echo` takes the quotes as they are.
    let script = format!("@echo off\r\nfindstr \"^\" >> asked.txt\r\necho {says}\r\n");
    std::fs::write(own.join("marks.cmd"), script).unwrap();
    dir
}

fn take(cx: &mut VisualTestContext, dir: &tempfile::TempDir) {
    let found = crate::plugins::read_folder(dir.path());
    assert_eq!(found.broken, []);
    cx.update(|_, cx| crate::plugins::take(found, cx));
    cx.run_until_parked();
}

/// The requests the plugin in `dir` got.
fn asked(dir: &tempfile::TempDir) -> Vec<serde_json::Value> {
    let text = std::fs::read_to_string(dir.path().join("marks").join("asked.txt"));
    text.unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect()
}

/// Its commands are in the menus of what they are for once it is on, and running one sends it the
/// items; the item it made is listed and selected.
#[gpui::test]
#[cfg_attr(not(windows), ignore = "runs a batch file")]
fn a_plugin_adds_commands_once_it_is_on(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\w", vec![file("a b.txt", 1), file("c.png", 1)]);
    let (view, cx) = setup(cx, Arc::clone(&fs), Arc::default(), r"C:\w");
    wait_until(cx, &view, "load", loaded(r"C:\w"));
    let dir = plugin(r#"{"notice":"marked","select":["new.txt"]}"#);
    take(cx, &dir);
    let mine = |cx: &mut VisualTestContext, row: Option<usize>| -> Vec<String> {
        right_click(&view, cx, row);
        let labels = menu_labels(&view, cx).expect("the menu is open");
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        let mut labels = labels;
        labels.retain(|l| l.starts_with("Mark "));
        labels
    };
    assert!(mine(cx, Some(0)).is_empty(), "off until turned on");
    change(cx, |s| s.turn_plugin("marks", true));
    assert_eq!(mine(cx, Some(0)), ["Mark it"]);
    assert!(mine(cx, Some(1)).is_empty());
    assert_eq!(mine(cx, None), ["Mark all"]);
    // Turned off in the menus as any entry is.
    change(cx, |s| {
        s.menu_hidden.push("cmd:plugin:marks/all".into());
    });
    assert!(mine(cx, None).is_empty());

    // What the plugin makes: the list shows it once it is read again.
    fs.insert_dir(
        r"C:\w",
        vec![file("a b.txt", 1), file("c.png", 1), file("new.txt", 1)],
    );
    right_click(&view, cx, Some(0));
    popup_menus::highlight_row(cx, "Mark it");
    cx.simulate_keystrokes("enter");
    wait_until(cx, &view, "the item it made, selected", |v| {
        v.notice.text.as_deref() == Some("marked") && v.selection.contains("new.txt")
    });
    let [request] = asked(&dir).try_into().expect("one request");
    assert_eq!(
        request,
        serde_json::json!({
            "v": 1, "command": "mark", "folder": r"C:\w", "items": [r"C:\w\a b.txt"]
        })
    );

    change(cx, |s| s.turn_plugin("marks", false));
    assert!(mine(cx, Some(0)).is_empty());
}

/// The palette and a shortcut run a plugin's command, and no longer once it is off; the shortcut
/// is there again with it.
#[gpui::test]
#[cfg_attr(not(windows), ignore = "runs a batch file")]
fn a_plugins_command_runs_from_the_palette_and_a_shortcut(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\w", vec![file("a.txt", 1)]);
    let (ws, cx) = setup_workspace_with(cx, fs, Arc::default(), r"C:\w");
    let view = ws.update(cx, |ws, _| ws.active_view().clone());
    wait_until(cx, &view, "load", loaded(r"C:\w"));
    let dir = plugin(r#"{"error":"no marks"}"#);
    take(cx, &dir);
    change(cx, |s| {
        s.turn_plugin("marks", true);
        s.shortcuts
            .insert("cmd:plugin:marks/mark".into(), vec!["ctrl-alt-w".into()]);
    });
    cx.simulate_keystrokes("home ctrl-shift-p");
    cx.simulate_input("mark it");
    cx.run_until_parked();
    cx.simulate_keystrokes("enter");
    wait(cx, "run from the palette", |_| asked(&dir).len() == 1);
    wait_until(cx, &view, "its error, with its name", |v| {
        v.error.as_deref() == Some("Mark it: no marks")
    });
    cx.simulate_keystrokes("ctrl-alt-w");
    wait(cx, "run by the shortcut", |_| asked(&dir).len() == 2);

    change(cx, |s| s.turn_plugin("marks", false));
    cx.simulate_keystrokes("ctrl-alt-w");
    cx.run_until_parked();
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(asked(&dir).len(), 2, "off: not run");
    change(cx, |s| s.turn_plugin("marks", true));
    cx.simulate_keystrokes("ctrl-alt-w");
    wait(cx, "on again", |_| asked(&dir).len() == 3);
}

/// A folder to open is shown in the pane the command was run from.
#[gpui::test]
#[cfg_attr(not(windows), ignore = "runs a batch file")]
fn a_plugin_opens_a_folder(cx: &mut TestAppContext) {
    let target = tempfile::tempdir().unwrap();
    let path = target.path().to_str().unwrap().to_owned();
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\w", vec![file("a.txt", 1)]);
    fs.insert_dir(&path, vec![file("x.txt", 1), file("y.txt", 1)]);
    let (view, cx) = setup(cx, fs, Arc::default(), r"C:\w");
    wait_until(cx, &view, "load", loaded(r"C:\w"));
    let answer = serde_json::json!({ "open": path, "select": "y.txt" });
    let dir = plugin(&answer.to_string());
    take(cx, &dir);
    change(cx, |s| s.turn_plugin("marks", true));
    right_click(&view, cx, Some(0));
    popup_menus::highlight_row(cx, "Mark it");
    cx.simulate_keystrokes("enter");
    wait_until(cx, &view, "the folder", loaded(&path));
    wait_until(cx, &view, "its item", |v| v.selection.contains("y.txt"));
}

/// Settings › Integration: a plugin is listed, off, with a switch; a folder that isn't a plugin
/// says why.
#[gpui::test]
fn plugins_are_turned_on_in_settings(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\w", vec![file("a.txt", 1)]);
    let (_ws, cx) = setup_workspace(cx, fs, r"C:\w");
    let dir = plugin("{}");
    take(cx, &dir);
    cx.dispatch_action(crate::workspace::OpenSettings);
    cx.run_until_parked();
    settings_category(cx, &t!("settings.page_integration"));
    assert!(settings(cx).plugins.is_empty());
    click(cx, "plugin-marks");
    assert_eq!(settings(cx).plugins, ["marks"]);
    click(cx, "plugin-marks");
    assert!(settings(cx).plugins.is_empty());

    std::fs::create_dir(dir.path().join("empty")).unwrap();
    let found = crate::plugins::read_folder(dir.path());
    cx.update(|_, cx| crate::plugins::take(found, cx));
    cx.run_until_parked();
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    assert!(cx.debug_bounds("row-text empty").is_some());
}

/// Settings from a file neither turn a plugin on nor off, and an export doesn't name them.
#[test]
fn imported_settings_leave_the_plugins() {
    let on = |id: &str| Settings {
        plugins: vec![id.into()],
        ..Settings::default()
    };
    let exported = crate::settings::export_json(&on("theirs")).unwrap();
    assert!(!String::from_utf8(exported).unwrap().contains("theirs"));
    let (mine, before) = (on("mine"), on("before"));
    assert_eq!(mine.imported(on("theirs")).plugins, ["mine"]);
    assert_eq!(mine.imported(Settings::default()).plugins, ["mine"]);
    assert_eq!(mine.before_import(before).plugins, ["mine"]);
}

/// The menu editor knows a plugin's command: it is a row there, and a change to something else
/// leaves the order as built, so nothing is stored for it.
#[gpui::test]
fn the_menu_editor_has_a_plugins_command(cx: &mut TestAppContext) {
    let print = crate::menu_rows::Row {
        text: "Print".into(),
        submenu: false,
        enabled: true,
        access: None,
        icon: None,
        apart: false,
    };
    let items = vec![crate::menu_rows::Place::Row(print)];
    crate::menu_rows::remember(".txt", None, items, true);
    let cx = menu_customize::menu_order_page(cx);
    let dir = plugin("{}");
    take(cx, &dir);
    change(cx, |s| s.turn_plugin("marks", true));
    menu_customize::refresh(cx);
    let row = "menu-editor entry cmd:plugin:marks/mark";
    assert!(super::kit::drawn(cx, row));
    click(cx, "menu-editor-pin item Print");
    let s = settings(cx);
    assert_eq!(s.menu_pinned, ["Print"]);
    assert!(s.menu_layout.is_empty(), "{:?}", s.menu_layout);
}
