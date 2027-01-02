# Plugins (this fork)

A plugin adds commands to Arke: to the context menus, the command palette and the keyboard
shortcuts. It is a program or script of its own. Arke starts it when one of its commands is used,
tells it what is selected, and shows what it answers. No code of a plugin is loaded into Arke, so one
that crashes or hangs doesn't take Arke with it.

Upstream's Arke has no plugins ([what it won't do](what-arke-wont-do.md)); this is the fork's own.

**A plugin is not sandboxed.** It can do everything you can, with your files and on the network. Turn
on only plugins you wrote or trust.

## Installing one

1. Settings › Integration › Plugins › **Open folder**. In a portable copy it is `data\plugins` next to
   `arke.exe`, otherwise `%APPDATA%\Arke\plugins`.
2. Copy the plugin's folder into it.
3. Press **Refresh** and turn the plugin on.

To remove one, turn it off and delete its folder. Arke reads the folder when it starts and on
Refresh. It never downloads, installs or updates a plugin, and settings imported from a file don't
turn one on. A plugin is known by its `id`: a changed one under the same `id` stays on.

[`examples/plugins/checksums`](../examples/plugins/checksums) is a whole plugin to copy and start from.

## `plugin.json`

```json
{
  "id": "image-tools",
  "name": "Image tools",
  "description": "Converts pictures",
  "run": "image-tools.exe",
  "commands": [
    { "id": "to-webp", "name": "Convert to WebP", "types": ["png", "jpg"] },
    { "id": "gallery", "name": "Make a gallery", "on": ["folders", "background"], "multiple": false }
  ]
}
```

| Field | Meaning |
| --- | --- |
| `id` | Required. Letters, digits, `-`, `_` and `.`, at most 64. Settings keep it: don't change it later |
| `name` | Required. Shown in Settings |
| `description` | Shown in Settings under the name; without it the commands are listed there |
| `run` | Required. The program, or a list of the program and its arguments |
| `commands` | Required, at least one |

`run` names a file in the plugin's folder, or else a program Windows finds by its name. A script needs
its interpreter: `["powershell.exe", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File", "tool.ps1"]`.

| Field of a command | Meaning |
| --- | --- |
| `id`, `name` | Required. The name is what the menus show |
| `types` | File types it is for. Every file when left out |
| `on` | What it is offered on: `"files"`, `"folders"`, `"background"` (the empty space of a folder). `["files"]` when left out |
| `multiple` | `false`: only offered on a single item. `true` when left out |

Fields Arke doesn't know are ignored. What is wrong with a `plugin.json` is said in Settings.

## The request

The program runs in the plugin's folder, without a console window. It gets one line of JSON on
standard input, which then ends:

```json
{"v":1,"command":"to-webp","folder":"D:\\Photos","items":["D:\\Photos\\a.png","D:\\Photos\\b.png"]}
```

- `items` are full paths. For a command run on the empty space of a folder they are that folder.
- Every character outside ASCII is written as `\uXXXX`, so the console's encoding doesn't matter.
- The environment variable `ARKE_EXE` is the path of the running Arke, for the
  [integration API](integration.md): `& $env:ARKE_EXE --api '{"v":1,"cmd":"state"}'`.
- On servers, on phones and in archives the commands aren't offered: a program can't open paths there.

## The answers

The program may print any number of JSON objects to standard output, one per line, in UTF-8, while it
works. Lines that aren't a JSON object are ignored. One object may have several of these:

| Field | What Arke does |
| --- | --- |
| `notice` | Shows the text. A later one takes its place, so it also serves to report progress |
| `error` | Shows the text as an error, with the command's name |
| `select` | Names of items to select in the folder the command was run in, if the pane still shows it. The folder is read again first, so they may be new |
| `open` | A full path: shows that folder, or the folder of that file with the file selected. With `select`, those items are selected instead. If the user went to another folder meanwhile, it opens in a new tab |

```json
{"notice":"Converted 2 files","select":["a.webp","b.webp"]}
```

A program that ends with an exit code other than 0 and gave no `error` is reported with the last line
of its standard error. It may run as long as it needs, and keeps running when Arke quits. It may also
open windows of its own.

What a plugin changes on the disk isn't in Arke's history: Ctrl+Z doesn't undo it.
