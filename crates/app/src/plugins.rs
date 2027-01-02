// Copyright (C) 2026 gogogo453
// SPDX-License-Identifier: AGPL-3.0-only

//! Plugins: folders in Arke's `plugins` folder, each with a `plugin.json` that names a program and
//! the commands it adds (`docs/plugins.md` is the whole interface). A command of a plugin that is
//! turned on is one of the user's own commands to the menus, the palette and the shortcuts
//! ([`Settings::all_commands`]); running it starts the plugin's program, which gets the request on
//! its standard input and answers on its standard output, one JSON object per line.
//!
//! - A plugin is a process of its own: no code of it is ever loaded into Arke.
//! - Nothing of a plugin runs until the user turned it on (`Settings::plugins`), and then only when
//!   one of its commands is used. Settings brought in from a file never turn one on.
//! - Arke only reads the folder: it installs, downloads and updates nothing there.

use std::borrow::Cow;
use std::io::{BufRead as _, BufReader, Read, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;

use gpui::App;
use parking_lot::RwLock;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::custom_commands::{CustomCommand, types_of};
use crate::settings::{Settings, SettingsStore};

/// The file that makes a folder a plugin.
const MANIFEST: &str = "plugin.json";
/// The longest `plugin.json` read.
const MANIFEST_MAX: u64 = 256 * 1024;
/// The longest line of an answer: a program that writes more without a line break is not listened
/// to any further.
const LINE_MAX: u64 = 1024 * 1024;
/// How much of a name or a message is shown.
const TEXT_MAX: usize = 400;
/// How much of the end of what a plugin writes to its standard error is kept.
const STDERR_KEPT: usize = 4096;
/// The version of the request and the answers.
const VERSION: u64 = 1;
/// Before a plugin's command in [`CustomCommand::id`]: `plugin:<plugin>/<command>`.
const ID: &str = "plugin:";

// ─── What is in the folder

/// `plugin.json`, as written. Fields it doesn't know are ignored.
#[derive(Deserialize)]
struct Manifest {
    id: String,
    name: String,
    #[serde(default)]
    description: String,
    run: Run,
    commands: Vec<ManifestCommand>,
}

/// The program, alone or with arguments.
#[derive(Deserialize)]
#[serde(
    untagged,
    expecting = "\"run\" must be a program or a list: a program and its arguments"
)]
enum Run {
    Program(String),
    Line(Vec<String>),
}

#[derive(Deserialize)]
struct ManifestCommand {
    id: String,
    name: String,
    /// The files it is for, by extension: every file when empty.
    #[serde(default)]
    types: Vec<String>,
    /// What it is offered on.
    #[serde(default = "files_only")]
    on: Vec<Target>,
    /// Whether it takes several items at once.
    #[serde(default = "yes")]
    multiple: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Target {
    Files,
    Folders,
    /// The empty space of a folder.
    Background,
}

fn files_only() -> Vec<Target> {
    vec![Target::Files]
}

const fn yes() -> bool {
    true
}

/// Why a folder isn't a plugin Arke can use. For who writes the plugin, so in English as the rest
/// of what a program reports.
#[derive(Debug, thiserror::Error)]
enum ManifestError {
    #[error("{MANIFEST}: {0}")]
    Read(#[from] std::io::Error),
    #[error("{MANIFEST} is too large")]
    TooLarge,
    #[error("{MANIFEST}: {0}")]
    Json(#[from] serde_json::Error),
    #[error("{MANIFEST}: \"{0}\" is not an id (letters, digits, '-', '_' and '.')")]
    Id(String),
    #[error("{MANIFEST}: \"{0}\" is empty")]
    Empty(&'static str),
    #[error("{MANIFEST}: two commands have the id \"{0}\"")]
    Twice(String),
    #[error("another plugin has the id \"{0}\"")]
    Taken(String),
}

/// A plugin that can be turned on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Plugin {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) description: String,
    /// Its commands, as the menus and the palette take them.
    pub(crate) commands: Vec<CustomCommand>,
    dir: PathBuf,
    program: PathBuf,
    args: Vec<String>,
}

/// What the plugins folder holds.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Found {
    pub(crate) plugins: Vec<Plugin>,
    /// The folders that can't be used, by name, each with why.
    pub(crate) broken: Vec<(String, String)>,
}

/// What was last found. What draws from it follows the settings, which are notified as it changes
/// ([`load`]).
static FOUND: RwLock<Option<Arc<Found>>> = RwLock::new(None);

/// Where plugins are: next to the settings, so in the `data` folder of a portable copy.
pub(crate) fn folder() -> Option<PathBuf> {
    crate::paths::roaming_file("plugins")
}

/// What was last found in the plugins folder.
pub(crate) fn found() -> Arc<Found> {
    FOUND.read().clone().unwrap_or_default()
}

/// Reads the plugins folder, off the UI thread; what was found is in the menus and in Settings
/// right after.
pub(crate) fn load(cx: &App) {
    let Some(dir) = folder() else {
        return;
    };
    let read = crate::ask::on_thread("plugins-read", move || read_folder(&dir));
    cx.spawn(async move |cx| {
        if let Some(found) = read.await {
            cx.update(|cx| {
                take(found, cx);
                let settings = &SettingsStore::global(cx).read(cx).settings;
                let keys = crate::custom_commands::keys(&settings.all_commands());
                let keys: Vec<String> = keys.into_iter().map(str::to_owned).collect();
                // For the first menu, as `app_main` does for the user's own commands.
                crate::explorer::spawn_thread("plugin-icons-load", move || {
                    crate::menu_pin_looks::load(&keys);
                });
            });
        }
    })
    .detach();
}

/// Takes `found` as what the folder holds.
pub(crate) fn take(found: Found, cx: &mut App) {
    for (folder, why) in &found.broken {
        log::info!("plugin folder {folder} left out: {why}");
    }
    *FOUND.write() = Some(Arc::new(found));
    SettingsStore::global(cx).update(cx, |_, cx| cx.notify());
}

/// The plugins in `dir`, in the order of their folders' names. None when there is no such folder.
pub(crate) fn read_folder(dir: &Path) -> Found {
    let mut found = Found::default();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return found;
    };
    let mut folders: Vec<PathBuf> = entries
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| path.is_dir())
        .collect();
    folders.sort();
    for folder in folders {
        let taken = |id: &str| found.plugins.iter().any(|p| p.id == id);
        let read = read_plugin(&folder).and_then(|plugin| {
            if taken(&plugin.id) {
                Err(ManifestError::Taken(plugin.id))
            } else {
                Ok(plugin)
            }
        });
        match read {
            Ok(plugin) => found.plugins.push(plugin),
            Err(err) => {
                let name = folder.file_name().unwrap_or_default().to_string_lossy();
                found.broken.push((name.into_owned(), err.to_string()));
            }
        }
    }
    found
}

fn read_plugin(dir: &Path) -> Result<Plugin, ManifestError> {
    let mut bytes = Vec::new();
    std::fs::File::open(dir.join(MANIFEST))?
        .take(MANIFEST_MAX + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MANIFEST_MAX {
        return Err(ManifestError::TooLarge);
    }
    // As Notepad and Windows PowerShell save it.
    let json = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&bytes);
    plugin_of(dir, serde_json::from_slice(json)?)
}

fn plugin_of(dir: &Path, manifest: Manifest) -> Result<Plugin, ManifestError> {
    let filled = |what: &'static str, text: &str| {
        let text = shown(text);
        if text.is_empty() {
            Err(ManifestError::Empty(what))
        } else {
            Ok(text)
        }
    };
    let id = checked_id(manifest.id)?;
    let (program, args) = match manifest.run {
        Run::Program(program) => (program, Vec::new()),
        Run::Line(line) => {
            let mut line = line.into_iter();
            (line.next().unwrap_or_default(), line.collect())
        }
    };
    if program.trim().is_empty() {
        return Err(ManifestError::Empty("run"));
    }
    let program = program_in(dir, &program);
    let mut commands: Vec<CustomCommand> = Vec::with_capacity(manifest.commands.len());
    for command in manifest.commands {
        let own = checked_id(command.id)?;
        let whole = format!("{ID}{id}/{own}");
        if commands.iter().any(|c| c.id == whole) {
            return Err(ManifestError::Twice(own));
        }
        let on = |target| command.on.contains(&target);
        commands.push(CustomCommand {
            id: whole,
            name: filled("name", &command.name)?,
            // What the menus go by: the program for its icon, the placeholder for how many items
            // it takes. It is never run as a command line ([`call`]).
            run: format!(
                "\"{}\" {}",
                program.display(),
                if command.multiple {
                    "{sources}"
                } else {
                    "{file}"
                }
            ),
            files: on(Target::Files),
            folders: on(Target::Folders),
            background: on(Target::Background),
            types: types_of(&command.types.join(",")),
            ..CustomCommand::default()
        });
    }
    if commands.is_empty() {
        return Err(ManifestError::Empty("commands"));
    }
    Ok(Plugin {
        id,
        name: filled("name", &manifest.name)?,
        description: shown(&manifest.description),
        commands,
        dir: dir.to_path_buf(),
        program,
        args,
    })
}

/// `id`, when it is one: it becomes part of keys in the settings.
fn checked_id(id: String) -> Result<String, ManifestError> {
    let fits = (1..=64).contains(&id.len())
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
    if fits {
        Ok(id)
    } else {
        Err(ManifestError::Id(id))
    }
}

/// The program `name` of the plugin in `dir`: the file there, or else a program of the system's
/// (`powershell.exe`), which is found when it is started. A path is taken from `dir`.
fn program_in(dir: &Path, name: &str) -> PathBuf {
    let own = dir.join(name);
    if own.is_file() || Path::new(name).components().count() > 1 {
        own
    } else {
        PathBuf::from(name)
    }
}

/// `text` of a plugin as Arke shows it: on one line, without control characters, not endless.
fn shown(text: &str) -> String {
    let words: Vec<&str> = text
        .split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|word| !word.is_empty())
        .collect();
    let line = words.join(" ");
    match line.char_indices().nth(TEXT_MAX) {
        Some((end, _)) => format!("{}…", &line[..end]),
        None => line,
    }
}

// ─── What is turned on

impl Settings {
    /// The user's own commands, then those of the plugins that are turned on: what the menus, the
    /// palette and the shortcuts offer. Only the first are the user's to edit
    /// ([`Settings::commands`]).
    pub(crate) fn all_commands(&self) -> Cow<'_, [CustomCommand]> {
        if self.plugins.is_empty() {
            return Cow::Borrowed(&self.commands);
        }
        let found = found();
        let of_plugins = found
            .plugins
            .iter()
            .filter(|plugin| self.plugin_on(&plugin.id))
            .flat_map(|plugin| plugin.commands.iter());
        Cow::Owned(self.commands.iter().chain(of_plugins).cloned().collect())
    }

    /// Whether the user turned the plugin `id` on.
    pub(crate) fn plugin_on(&self, id: &str) -> bool {
        self.plugins.iter().any(|on| on == id)
    }

    /// Turns the plugin `id` on or off. Its shortcuts and places in the menus stay for when it is
    /// turned on again.
    pub(crate) fn turn_plugin(&mut self, id: &str, on: bool) {
        self.plugins.retain(|other| other != id);
        if on {
            self.plugins.push(id.to_owned());
        }
    }
}

// ─── Running a command

/// A plugin's command, ready to run.
pub(crate) struct Call {
    plugin: Plugin,
    /// The command's id, as the manifest has it.
    command: String,
}

/// The plugin's command that `command` of [`Settings::all_commands`] is; `None` for the user's own
/// and for one whose plugin isn't on.
pub(crate) fn call(settings: &Settings, command: &CustomCommand) -> Option<Call> {
    let (id, own) = command.id.strip_prefix(ID)?.split_once('/')?;
    let found = found();
    let plugin = found
        .plugins
        .iter()
        .find(|p| p.id == id && settings.plugin_on(id) && p.commands.contains(command))?;
    Some(Call {
        plugin: plugin.clone(),
        command: own.to_owned(),
    })
}

/// What a plugin asks for in its answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Reply {
    Notice(String),
    Error(String),
    /// Show this folder, with these items selected.
    Open {
        folder: PathBuf,
        select: Vec<Arc<str>>,
    },
    /// Select these items of the folder the command was run in.
    Select(Vec<Arc<str>>),
}

impl Call {
    /// Runs the command on `items` in the folder `dir` and hands each answer to `each` as it
    /// comes. Returns once the program has ended, which may take as long as it likes: on a thread
    /// of its own.
    ///
    /// # Errors
    /// When the program couldn't be started.
    pub(crate) fn run(
        &self,
        items: &[PathBuf],
        dir: &Path,
        mut each: impl FnMut(Reply),
    ) -> std::io::Result<()> {
        let request = self.request(items, dir)?;
        let mut command = Command::new(&self.plugin.program);
        command
            .args(&self.plugin.args)
            .current_dir(&self.plugin.dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        // For `--api`, the integration API.
        if let Ok(exe) = crate::paths::own_exe() {
            command.env("ARKE_EXE", exe);
        }
        let mut child = crate::platform::sys::without_console(&mut command).spawn()?;
        // Written and read at the same time: a program that answers before it has read everything
        // would otherwise wait for Arke, and Arke for it.
        if let Some(mut stdin) = child.stdin.take() {
            crate::explorer::spawn_thread("plugin-request", move || {
                // An error means it didn't want the request.
                let _ = stdin.write_all(request.as_bytes());
            });
        }
        let (tail_tx, tail_rx) = flume::bounded(1);
        if let Some(stderr) = child.stderr.take() {
            crate::explorer::spawn_thread("plugin-stderr", move || {
                let _ = tail_tx.send(last_line(stderr));
            });
        }
        let mut told = false;
        if let Some(stdout) = child.stdout.take() {
            each_line(stdout, |line| {
                for reply in replies(line) {
                    told |= matches!(reply, Reply::Error(_));
                    each(reply);
                }
            });
        }
        let status = child.wait()?;
        if !status.success() && !told {
            // A process it left running may hold its standard error open.
            let wait = std::time::Duration::from_secs(1);
            let said = tail_rx.recv_timeout(wait).unwrap_or_default();
            let code = status.code().unwrap_or(-1);
            let mut text = t!("plugins.ended", code = code).into_owned();
            if !said.is_empty() {
                text = format!("{text} {said}");
            }
            each(Reply::Error(text));
        }
        Ok(())
    }

    /// The request, on one line. Only ASCII, so a program reads it right whatever encoding it
    /// takes its input to be in.
    fn request(&self, items: &[PathBuf], dir: &Path) -> std::io::Result<String> {
        let text = |path: &Path| {
            path.to_str().map(str::to_owned).ok_or_else(|| {
                let what = format!("{}: not valid Unicode", path.display());
                std::io::Error::new(std::io::ErrorKind::InvalidInput, what)
            })
        };
        let items: Vec<String> = items.iter().map(|i| text(i)).collect::<Result<_, _>>()?;
        let request = json!({
            "v": VERSION,
            "command": self.command,
            "folder": text(dir)?,
            "items": items,
        });
        Ok(ascii(&request.to_string()) + "\n")
    }
}

/// `json` with every character that isn't ASCII escaped. Those are only in its strings.
fn ascii(json: &str) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(json.len());
    for c in json.chars() {
        if c.is_ascii() {
            out.push(c);
        } else {
            for unit in c.encode_utf16(&mut [0; 2]) {
                let _ = write!(out, "\\u{unit:04x}");
            }
        }
    }
    out
}

/// Hands each line of `output` to `each`, until it ends or a line is longer than [`LINE_MAX`].
fn each_line(output: impl Read, mut each: impl FnMut(&[u8])) {
    let mut output = BufReader::new(output);
    let mut line = Vec::new();
    loop {
        line.clear();
        match output.by_ref().take(LINE_MAX).read_until(b'\n', &mut line) {
            Ok(0) | Err(_) => return,
            Ok(_) if line.len() as u64 == LINE_MAX && !line.ends_with(b"\n") => {
                log::info!("a plugin's answer is too long: the rest is left");
                return;
            }
            Ok(_) => each(&line),
        }
    }
}

/// The last line with something on it of what `output` gives, read to its end.
fn last_line(mut output: impl Read) -> String {
    let mut kept: Vec<u8> = Vec::new();
    let mut piece = [0; 1024];
    while let Ok(read @ 1..) = output.read(&mut piece) {
        kept.extend_from_slice(&piece[..read]);
        kept.drain(..kept.len().saturating_sub(STDERR_KEPT));
    }
    let text = String::from_utf8_lossy(&kept);
    let last = text.lines().rev().map(shown).find(|line| !line.is_empty());
    last.unwrap_or_default()
}

/// What a line of a plugin's output asks for. Nothing when it isn't a JSON object: a script may
/// print other things too.
fn replies(line: &[u8]) -> Vec<Reply> {
    let line = line.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(line);
    let Ok(Value::Object(said)) = serde_json::from_slice::<Value>(line) else {
        return Vec::new();
    };
    let text = |key: &str| {
        let text = shown(said.get(key)?.as_str()?);
        (!text.is_empty()).then_some(text)
    };
    let select: Vec<Arc<str>> = match said.get("select") {
        // One name alone too: some languages write a list of one item that way.
        Some(Value::String(name)) => name_of(name).into_iter().collect(),
        Some(Value::Array(names)) => names
            .iter()
            .filter_map(|name| name_of(name.as_str()?))
            .collect(),
        _ => Vec::new(),
    };
    let mut asked = Vec::new();
    match said.get("open").and_then(Value::as_str) {
        Some(path) => asked.push(open(PathBuf::from(path), select)),
        None if !select.is_empty() => asked.push(Reply::Select(select)),
        None => {}
    }
    // After it: a pane that goes to another folder drops the message it had.
    asked.extend(text("notice").map(Reply::Notice));
    asked.extend(text("error").map(Reply::Error));
    asked
}

/// The item `name` names: a full path stands for its name.
fn name_of(name: &str) -> Option<Arc<str>> {
    Some(Path::new(name).file_name()?.to_string_lossy().into())
}

/// Shows `path`: a folder, or the folder of a file with the file selected. Asks the disk.
fn open(path: PathBuf, mut select: Vec<Arc<str>>) -> Reply {
    if !path.is_absolute() {
        return Reply::Error(format!("\"open\": not a full path: {}", path.display()));
    }
    match std::fs::metadata(&path) {
        Ok(what) if what.is_dir() => Reply::Open {
            folder: path,
            select,
        },
        Ok(_) => {
            if select.is_empty() {
                select.extend(path.to_str().and_then(name_of));
            }
            let folder = path.parent().unwrap_or(&path).to_path_buf();
            Reply::Open { folder, select }
        }
        Err(err) => Reply::Error(format!("{}: {err}", path.display())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A plugins folder with a folder for each name, holding that `plugin.json`.
    fn plugins(each: &[(&str, &str)]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        for (name, manifest) in each {
            std::fs::create_dir(dir.path().join(name)).unwrap();
            std::fs::write(dir.path().join(name).join(MANIFEST), manifest).unwrap();
        }
        dir
    }

    const IMAGES: &str = r#"{
        "id": "images", "name": "Image tools", "description": "Converts\npictures",
        "run": "images.exe", "later": 1,
        "commands": [
            { "id": "webp", "name": "To WebP", "types": [".PNG", "jpg"] },
            { "id": "here", "name": "Gallery", "on": ["folders", "background"], "multiple": false }
        ]
    }"#;

    #[test]
    fn a_manifest_gives_the_commands() {
        let dir = plugins(&[("a", IMAGES)]);
        let found = read_folder(dir.path());
        assert_eq!(found.broken, []);
        let [plugin] = found.plugins.as_slice() else {
            panic!("{found:?}");
        };
        assert_eq!((&*plugin.id, &*plugin.name), ("images", "Image tools"));
        assert_eq!(plugin.description, "Converts pictures", "on one line");
        // Not in its folder: one of the system's.
        assert_eq!(plugin.program, Path::new("images.exe"));
        let [webp, here] = plugin.commands.as_slice() else {
            panic!("{plugin:?}");
        };
        assert_eq!(webp.key(), "cmd:plugin:images/webp");
        let png = (PathBuf::from("a.png"), false);
        let jpg = (PathBuf::from("b.JPG"), false);
        let folder = (PathBuf::from("d"), true);
        assert!(webp.suits(&[png.clone(), jpg]));
        assert!(!webp.suits(std::slice::from_ref(&folder)) && !webp.suits(&[]));
        assert!(here.suits(std::slice::from_ref(&folder)) && here.suits(&[]));
        assert!(!here.suits(&[folder.clone(), folder]), "one at a time");
        assert!(!here.suits(&[png]));
    }

    /// The program is the plugin's own file where there is one.
    #[test]
    fn the_program_is_taken_from_the_plugins_folder() {
        let dir = plugins(&[("a", IMAGES)]);
        let own = dir.path().join("a").join("images.exe");
        std::fs::write(&own, "").unwrap();
        assert_eq!(read_folder(dir.path()).plugins[0].program, own);
        let nested = program_in(dir.path(), "bin/tool.exe");
        assert_eq!(nested, dir.path().join("bin/tool.exe"));
    }

    #[test]
    fn what_is_wrong_is_said_and_the_others_still_load() {
        let with = |id: &str, run: &str, commands: &str| {
            format!(r#"{{"id":"{id}","name":"N","run":{run},"commands":[{commands}]}}"#)
        };
        let one = r#"{"id":"x","name":"X"}"#;
        let dir = plugins(&[
            ("1", "{"),
            ("2", &with("a/b", r#""p""#, one)),
            ("3", &with("a", "[]", one)),
            ("4", &with("a", r#""p""#, "")),
            ("5", &with("a", r#""p""#, &format!("{one},{one}"))),
            ("6", &with("good", r#"["p", "-x"]"#, one)),
            ("7", &with("good", r#""p""#, one)),
            ("8", &with("a", "3", one)),
        ]);
        std::fs::create_dir(dir.path().join("9")).unwrap();
        std::fs::write(dir.path().join("a file"), "").unwrap();
        let found = read_folder(dir.path());
        let ids: Vec<&str> = found.plugins.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, ["good"]);
        assert_eq!(found.plugins[0].args, ["-x"]);
        let folders: Vec<&str> = found.broken.iter().map(|(name, _)| &**name).collect();
        assert_eq!(folders, ["1", "2", "3", "4", "5", "7", "8", "9"]);
        let why = |name: &str| &found.broken.iter().find(|(n, _)| n == name).unwrap().1;
        assert!(why("2").contains("a/b"));
        assert!(why("3").contains("\"run\""));
        assert!(why("5").contains("\"x\""));
        assert!(why("7").contains("\"good\""));
        assert!(why("8").contains("\"run\""), "{}", why("8"));
        assert_eq!(read_folder(&dir.path().join("none")), Found::default());
    }

    #[test]
    fn answers_are_read() {
        let names = |names: &[&str]| names.iter().map(|n| Arc::from(*n)).collect::<Vec<_>>();
        assert_eq!(
            replies(b"{\"notice\":\"Made 3\\nfiles\",\"select\":[\"a.webp\",5,\"b.webp\"]}\r\n"),
            [
                Reply::Select(names(&["a.webp", "b.webp"])),
                Reply::Notice("Made 3 files".into())
            ]
        );
        assert_eq!(
            replies("\u{feff}{\"error\":\"нет\"}".as_bytes()),
            [Reply::Error("нет".into())]
        );
        assert_eq!(
            replies(br#"{"select":"one"}"#),
            [Reply::Select(names(&["one"]))]
        );
        for nothing in ["", "Working...", "[1]", "{}", r#"{"notice":" "}"#, "{\"no"] {
            assert_eq!(replies(nothing.as_bytes()), [], "{nothing}");
        }
        let long = format!(r#"{{"notice":"{}"}}"#, "é".repeat(TEXT_MAX * 2));
        let [Reply::Notice(text)] = &replies(long.as_bytes())[..] else {
            panic!();
        };
        assert_eq!(text.chars().count(), TEXT_MAX + 1);
    }

    #[test]
    fn open_takes_a_folder_or_a_file_that_is_there() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.txt");
        std::fs::write(&file, "").unwrap();
        let folder = dir.path().to_path_buf();
        let shows = |path: &Path| open(path.to_path_buf(), Vec::new());
        assert_eq!(
            shows(&folder),
            Reply::Open {
                folder: folder.clone(),
                select: Vec::new()
            }
        );
        assert_eq!(
            shows(&file),
            Reply::Open {
                folder,
                select: vec!["a.txt".into()]
            }
        );
        assert!(matches!(shows(&dir.path().join("no")), Reply::Error(_)));
        assert!(matches!(shows(Path::new("a")), Reply::Error(_)));
    }

    /// A program that never ends its line isn't kept in memory.
    #[test]
    fn an_endless_line_is_left() {
        let mut lines = Vec::new();
        let output = std::io::Cursor::new(b"one\n".to_vec()).chain(std::io::repeat(b'x'));
        each_line(output, |line| lines.push(line.to_vec()));
        assert_eq!(lines, [b"one\n"]);
        assert_eq!(last_line(&b"first\r\nwhy\r\n\r\n"[..]), "why");
    }

    fn call_of(dir: &Path) -> Call {
        let plugin = read_folder(dir).plugins.remove(0);
        Call {
            command: "go".into(),
            plugin,
        }
    }

    #[test]
    fn the_request_is_ascii_json() {
        let dir = plugins(&[("a", IMAGES)]);
        let call = call_of(dir.path());
        let items = [PathBuf::from("d/я 😀.png")];
        let request = call.request(&items, Path::new("d")).unwrap();
        assert!(request.is_ascii() && request.ends_with("}\n"), "{request}");
        let read: Value = serde_json::from_str(&request).unwrap();
        assert_eq!(
            read,
            json!({"v": 1, "command": "go", "folder": "d", "items": ["d/я 😀.png"]})
        );
    }

    /// A real program: gets the request, in its own folder, and is heard; one that fails says why.
    #[cfg(windows)]
    #[test]
    fn a_program_is_asked_and_heard() {
        let manifest = |run: &str| {
            format!(
                r#"{{"id":"{run}","name":"N","run":"{run}.cmd","commands":[{{"id":"go","name":"G"}}]}}"#
            )
        };
        let dir = plugins(&[("bad", &manifest("bad")), ("good", &manifest("good"))]);
        let script = |name: &str, text: &str| {
            let file = dir.path().join(name).join(format!("{name}.cmd"));
            std::fs::write(file, text.replace('\n', "\r\n")).unwrap();
        };
        script(
            "good",
            "@echo off\nfindstr \"^\" > got.json\necho Working\necho {\"notice\":\"done\"}\n",
        );
        script("bad", "@echo off\necho it broke 1>&2\nexit /b 3\n");
        let run = |ix: usize| {
            let plugin = read_folder(dir.path()).plugins.remove(ix);
            let call = Call {
                command: "go".into(),
                plugin,
            };
            let mut heard = Vec::new();
            let items = [PathBuf::from(r"C:\w\a b.txt")];
            call.run(&items, Path::new(r"C:\w"), |reply| heard.push(reply))
                .unwrap();
            heard
        };
        let bad = run(0);
        let [Reply::Error(why)] = bad.as_slice() else {
            panic!("{bad:?}");
        };
        assert!(why.contains('3') && why.ends_with("it broke"), "{why}");
        assert_eq!(run(1), [Reply::Notice("done".into())]);
        let got = std::fs::read(dir.path().join("good").join("got.json")).unwrap();
        let got: Value = serde_json::from_slice(&got).unwrap();
        assert_eq!(got["items"], json!([r"C:\w\a b.txt"]));
        assert_eq!(got["folder"], r"C:\w");
    }

    #[test]
    fn a_program_that_is_not_there_is_an_error() {
        let dir = plugins(&[("a", IMAGES)]);
        let call = call_of(dir.path());
        assert!(call.run(&[], Path::new("d"), |_| {}).is_err());
    }

    /// The example in `examples/plugins`, which `docs/plugins.md` sends people to.
    fn example() -> Call {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/plugins");
        let mut found = read_folder(Path::new(dir));
        assert_eq!(found.broken, []);
        Call {
            command: "sha256".into(),
            plugin: found.plugins.remove(0),
        }
    }

    #[test]
    fn the_example_is_a_plugin() {
        assert_eq!(example().plugin.id, "checksums");
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "starts PowerShell, which is slow and which some antivirus blocks"]
    fn the_example_writes_checksums() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("я 😀.txt");
        std::fs::write(&file, "abc").unwrap();
        for name in ["SHA256SUMS.txt", "SHA256SUMS (2).txt"] {
            let mut heard = Vec::new();
            let items = [file.clone()];
            let ran = example().run(&items, dir.path(), |reply| heard.push(reply));
            ran.unwrap();
            assert_eq!(heard.len(), 3, "{heard:?}");
            assert_eq!(heard[1], Reply::Select(vec![name.into()]));
            let written = std::fs::read_to_string(dir.path().join(name)).unwrap();
            assert_eq!(
                written,
                "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad  я 😀.txt\r\n"
            );
        }
    }
}
