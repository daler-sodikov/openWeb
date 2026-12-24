# Plugins

Status: **design only** (PLG-1, P4P-T03). Nothing in Ferrule loads plugins
yet. The host comes in PLG-2 (P4P-T18), its host functions in PLG-3
(P4P-T19), and example plugins and the plugin manager in PLG-4 (P4P-T20).
This page is the contract those tasks build to; the reasons behind it are in
[ARCHITECTURE.md, ADR-001](ARCHITECTURE.md#adr-001-plugin-api-plg-1).

A Ferrule plugin is a [WebAssembly component](https://component-model.bytecodealliance.org/)
that targets the world `plugin-world` of the WIT package
`ferrule:plugin@0.1.0` in [`wit/`](../wit), plus a manifest. It runs in the
IDE's process inside a `wasmtime` sandbox and can only do what the
interfaces below offer.

## What a plugin can do (API 0.1)

| Interface       | What it gives                                                                 | Permission                |
| --------------- | ----------------------------------------------------------------------------- | ------------------------- |
| `guest`         | Exported by the plugin: activate, deactivate, run a command, settings changed | none                      |
| `editor`        | Open documents: text, selection, info; edits as one undo step                 | none                      |
| `notifications` | Notices in the status bar and its log                                         | none                      |
| `settings`      | The values of the settings the plugin declares                                | none                      |
| `log`           | The plugin's log, for its author                                              | none                      |
| `permissions`   | Which permissions the user granted                                            | none                      |
| `filesystem`    | Read files and folders, write files, inside the project only                  | `readFiles`, `writeFiles` |
| `network`       | HTTPS requests to the hosts the manifest lists                                | `network`                 |

Contributions that need no code at all, commands with their key bindings and
settings, are declared in the manifest, so Find Action, the keymap and the
settings dialog know them before the plugin is ever loaded.

Not in 0.1 (each needs its own design): tool windows or any other UI,
setting the selection or moving the caret, reading documents that are not
open, running processes, language features (completion, diagnostics; those
come from language servers), calling built-in actions, and writing settings.

## The package on disk

```
example.word-count/
  ferrule-plugin.json     the manifest
  word_count.wasm         the component the manifest names
```

Installed plugins live in `plugins/<id>/<version>/` under the app data
directory. One instance of each enabled plugin runs per IDE window, so a
plugin only sees the documents of its own window and project.

## Manifest (`ferrule-plugin.json`)

JSON, like the settings file. Unknown keys are an error, so a typo does not
silently disable a contribution.

```json
{
  "id": "example.word-count",
  "name": "Word Count",
  "version": "1.2.0",
  "api": "0.1",
  "description": "Counts the words of the selection or the document.",
  "publisher": "Example Publisher",
  "license": "Apache-2.0",
  "component": "word_count.wasm",
  "activation": ["languages:markdown"],
  "commands": [
    {
      "id": "count",
      "title": "Count Words",
      "category": "Word Count",
      "key": "Mod-Alt-w",
      "macKey": "Mod-Ctrl-w"
    }
  ],
  "settings": [
    {
      "key": "includeCodeBlocks",
      "type": "boolean",
      "default": false,
      "description": "Count the words inside fenced code blocks."
    }
  ],
  "permissions": {
    "readFiles": false,
    "writeFiles": false,
    "network": { "hosts": [] }
  }
}
```

| Key           | Meaning                                                                                                                                                                      |
| ------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `id`          | Unique, lowercase, dot-separated segments of `a-z`, `0-9` and `-`, at least two (`publisher.name`). It never changes across versions; settings and grants are kept under it. |
| `name`        | Shown in the plugin manager and as the source of notices.                                                                                                                    |
| `version`     | The plugin's own version, [semver](https://semver.org/).                                                                                                                     |
| `api`         | The plugin API version it was built against, `MAJOR.MINOR` (see [Versioning](#versioning)).                                                                                  |
| `component`   | The `.wasm` file, relative to the manifest.                                                                                                                                  |
| `activation`  | When to activate besides a command call: `"startup"`, or `"languages:<id>"` for the first opened document of that language. Empty or missing: only when a command runs.      |
| `commands`    | See [Commands and keys](#commands-and-keys).                                                                                                                                 |
| `settings`    | See [Notifications, log and settings](#notifications-log-and-settings).                                                                                                      |
| `permissions` | See [Permissions](#permissions). Missing means none.                                                                                                                         |

`description`, `publisher` and `license` are optional and only shown.

## Lifecycle

```
installed ── enable ──▶ loaded ── activation event ──▶ active
    ▲                     │                               │
    └──── disable ────────┴──── deactivate ◀──────────────┘
```

1. **Load.** When a window opens, the host reads the manifest of every
   enabled plugin, checks it and its `api` version, and registers its
   commands, key bindings and settings. The component itself is compiled and
   instantiated only at activation; the compiled code is cached on disk. A
   manifest error or an API version the host does not support leaves the
   plugin disabled, with the reason shown in the plugin manager.
2. **Activate.** On the first activation event (`startup`, a listed language,
   or one of its commands), the host instantiates the component, checks that
   it imports nothing outside the world (see [Sandbox](#sandbox)), and calls
   `guest.activate(reason)`. A command that caused the activation runs right
   after. An `activate` error leaves the plugin inactive.
3. **Run.** The host calls `run-command` and `settings-changed`. Calls into
   one plugin are made one at a time, never on the UI thread.
4. **Deactivate.** On disable, uninstall, update or window close, the host
   calls `guest.deactivate()` with a short time budget and then drops the
   instance. Nothing the plugin keeps in memory survives; a plugin that needs
   to keep data uses settings or, with `writeFiles`, a file in the project.

A trap, or a call that runs out of its time budget, deactivates the plugin at
once, without `deactivate`. The user gets a notice and the plugin manager
shows the error. The next activation event loads it again; after three
failures in one session it stays inactive until the user enables it again.

## Commands and keys

Each command in the manifest becomes an action of the IDE:

- Find Action (and the Actions tab of Search Everywhere) lists it as
  `<category>: <title>`, or `<title>` without a category, with the plugin's
  name as a hint. The full action id is `<plugin id>.<command id>`, such as
  `example.word-count.count`. A command id is one segment of `a-z`, `0-9`
  and `-`.
- `key` is a default key binding in the keymap's notation (`Mod` is Cmd on
  macOS and Ctrl elsewhere, as in the built-in IntelliJ-style keymap).
  `macKey` replaces it on macOS. Both are optional.
- A plugin's default never replaces a binding of the IDE or of another
  plugin: a conflicting default is dropped, and the plugin manager says
  which binding won. The user can bind any plugin command in the keymap
  editor (KEY-1, KEY-2), and user bindings win over every default.
- Invoking the command calls `guest.run-command(id, context)` with the
  manifest's command id (without the plugin id) and the focused document. An
  `Err` is shown as an error notice.

## Editor access and edits

Plugins read open documents and request edits; they never hold the text
themselves.

- `editor.active-document`, `open-documents` and `describe` give the id,
  project-relative path, language id, version, modified and read-only flags
  and length of open documents.
- `get-text` and `get-text-range` return text together with the version it
  belongs to. `get-selection` returns the ranges of the document's most
  recently focused editor (multi-cursor gives several ranges).
- `apply-edits` takes edits computed against a `base-version`. If the
  document changed since, the request is refused with
  `stale-version(current)`, so a plugin never overwrites typing it has not
  seen: read again and recompute. An accepted request is applied as **one
  transaction of the Rust buffer**, the same path typing takes. It is one
  undo step (labelled with `label` or the command title), open editors and
  language servers see it, carets move with the text, and recovery files and
  local history cover it.

Offsets are **UTF-16 code units**, the unit of the buffer and the editor
view; line endings are always `\n`. A plugin that works on UTF-8 strings
converts offsets with the text it received.

## Notifications, log and settings

- `notifications.notify(level, title, message)` shows a notice with the
  plugin's name as its source. Plain text only. The host limits the rate per
  plugin; dropped notices still go to the log.
- `log.write(level, message)` writes to the IDE's log (target `plugin`, with
  the plugin id) and the plugin's page in the plugin manager.
- Each entry of the manifest's `settings` declares `key`, `type` (`boolean`,
  `integer`, `number`, `string` or `stringList`), `default`, `description`,
  and for `string` an optional `enum` of allowed values. The settings dialog
  shows them under the plugin's name; the settings file stores them as
  `plugins.<id>.<key>`. `settings.get(key)` returns the user's value or the
  default; `guest.settings-changed(keys)` tells the plugin which keys
  changed. A value of the wrong type in the settings file is ignored (with a
  warning) and the default applies.

## Permissions

**Deny by default.** Without any permission a plugin can read and edit open
documents, contribute commands, key bindings and settings, log and notify.
Everything that reaches outside the window needs a permission that the
manifest asks for and the user grants:

| Permission   | Manifest                                      | Allows                                                                   |
| ------------ | --------------------------------------------- | ------------------------------------------------------------------------ |
| `readFiles`  | `"readFiles": true`                           | `filesystem.read-file` and `read-directory` inside the project           |
| `writeFiles` | `"writeFiles": true`                          | `filesystem.write-file` inside the project                               |
| `network`    | `"network": { "hosts": ["api.example.com"] }` | `network.fetch` over HTTPS to the listed hosts (`*.example.com` allowed) |

How a grant works:

- **Asked once, before first activation.** The install (or enable) dialog
  lists every permission the manifest asks for, in plain words, with the
  network hosts. The user grants each one or not. Nothing is asked at run
  time, and a plugin cannot ask: `permissions.granted` only reports.
- **Not granted means `denied`.** The interfaces are linked either way, so the
  plugin loads and runs; gated calls return `denied`. A plugin should say
  what does not work without the permission instead of failing.
- **Revocable.** The plugin manager shows and changes the grants at any
  time. A revoke applies to the next call.
- **Kept per plugin id**, in `plugin-grants.json` in the app config
  directory. An update that asks for more (a new permission or a new network
  host) asks the user about the new part before the new version activates;
  until then the old version stays active. An update that asks for less drops
  the rest of the grant.
- **Paths and hosts are checked by the host.** Paths are project-relative with
  `/`; after resolving symbolic links they must stay inside the project root.
  Plain `http://` is refused except to listed loopback names (`localhost`,
  `127.0.0.1`, `[::1]`). Redirects are followed only to listed hosts. The
  host makes the requests, so the IDE's proxy and certificate settings apply.

The project's trust setting (the one runs ask for) does not grant plugin
permissions, and a plugin permission does not trust a project.

## Sandbox

- The component is checked at activation: it may import the interfaces of
  `plugin-world` and WASI 0.2 (`wasi:cli`, `wasi:clocks`, `wasi:random`,
  `wasi:io`), which toolchains add on their own. The WASI parts are linked
  with nothing granted: no preopened directories, no sockets, an empty
  environment and no arguments; standard output and error go to the plugin
  log. Any other import refuses the component.
- Each instance has a memory limit and each call a time budget (wasmtime
  epoch interruption). The values are set and documented by PLG-2.
- Calls never run on the UI thread, and a slow plugin only delays its own
  calls. Large reads and writes are capped per call (`too-large`).
- Plugins are not isolated from each other's effects on shared documents:
  two plugins editing the same document both go through version checks, so
  one sees `stale-version` and retries.

## Versioning

The API version is the version of the WIT package,
`ferrule:plugin@MAJOR.MINOR.PATCH`. A manifest's `api` names the
`MAJOR.MINOR` the plugin was built against.

- **While the major is 0**, every minor may break plugins. The host loads only
  plugins whose `api` equals its own `0.MINOR`, and tells the user which API
  a refused plugin needs. The changelog lists what changed for authors.
- **From 1.0 on**, a minor only adds: new interfaces, or new functions in an
  existing interface. A type in a released version never changes (in the
  component model, adding a field or a case changes the type); a new shape is
  a new type next to the old one. Additions carry `@since(version = 1.N.0)`
  in the WIT. A plugin built for `1.N` loads on every host `1.M` with
  `M >= N` (wasmtime resolves semver-compatible imports).
- **A major bump** is the only place for a breaking change. A host keeps
  loading plugins of the previous major for at least one more release, with
  a notice to update them.
- **Patch** versions change documentation only.
- Permissions follow the same rule: a new permission comes with a minor and
  is never implied by an old one.

## Writing a plugin

Any toolchain that produces a component works, for example Rust with
`cargo component` or `wit-bindgen`, or other languages with their component
toolchains. Generate bindings from `wit/` and implement the `guest` exports.
A full example and a template come with PLG-4 (P4P-T20); until the host
exists (PLG-2), a plugin can be built and checked against the WIT but not run
in Ferrule.
