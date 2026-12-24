# Language configuration

Per-language configuration: tree-sitter grammar references and
highlight/fold/indent queries, language server definitions, and run
configuration templates. See `docs/ARCHITECTURE.md`, section 2.

## Language servers (`servers/*.json`)

One file per language server. The core embeds every file listed in
`crates/core/src/server_defs.rs` and runs, for each document, every server
whose `languages` include the document's extension and whose `startWhen`
condition holds for the project. Servers are external processes, started
the first time a document they serve opens, and restarted with back-off when
they crash.

| Field                   | Meaning                                                                                                                                                                    |
| ----------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `id`                    | Stable identifier (`typescript`).                                                                                                                                          |
| `name`                  | Display name in the status bar, problems and source labels.                                                                                                                |
| `priority`              | Lower runs first. The first server of a document answers single-answer requests (navigation, rename, formatting) when it offers them.                                      |
| `program`, `args`       | Executable looked up in the project's `node_modules/.bin`, then the `setting`, then `PATH`.                                                                                |
| `setting`               | Dotted key in `settings.json` naming an explicit executable (`typescript.serverPath` is `{"typescript": {"serverPath": "..."}}`).                                          |
| `installHint`           | What the status shows when the server is needed but not installed.                                                                                                         |
| `languages`             | File extension (lowercase) to LSP language id. The first server (by priority) that lists an extension decides its id.                                                      |
| `watch`                 | More extensions whose changes on disk are forwarded (`workspace/didChangeWatchedFiles`).                                                                                   |
| `startWhen`             | `null`: always. Otherwise the server starts only if one of `files` exists, or one of `dependencies` is in a `package.json`, at the project root or in a workspace package. |
| `initializationOptions` | Sent with `initialize`.                                                                                                                                                    |
| `settings`              | Answers to `workspace/configuration`, by section (`tailwindCSS`); `null` answers every section with `null`.                                                                |
