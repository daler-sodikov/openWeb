# Roadmap

Milestones run strictly in order; a milestone starts only after the previous
one is done (see "Definition of done" in `CLAUDE.md`). The summary and the
"done when" criteria for M0 to M5 are in
[ARCHITECTURE.md, section 8](ARCHITECTURE.md#8-milestone-roadmap). This file
holds the task-level backlog.

## M0: Foundation (done)

- [x] `docs/ARCHITECTURE.md`: crate graph, IPC contract, data flows, view-layer decision
- [x] Product name chosen: **Ferrule**
- [x] Cargo workspace with all crates, `rust-toolchain.toml`, `rustfmt.toml`, `clippy.toml`, `deny.toml`
- [x] Tauri v2 shell, Vite + TypeScript frontend, Bun scripts
- [x] Typed IPC with generated bindings and contract test
- [x] Licenses, NOTICE, third-party record, community docs
- [x] CI on Linux/macOS/Windows
- [x] Playwright end-to-end smoke test that launches the app

Follow-ups carried forward from M0:

- [x] Set the maintainer contact in `CODE_OF_CONDUCT.md` before the first public release.
- [ ] Generate a full transitive third-party license list for release bundles (e.g. `cargo-about` + a JS equivalent).
- [x] Choose the interactive UI test strategy (see ARCHITECTURE.md, section 7) at the start of M1.
- [ ] Re-check `tauri-specta`/`specta` once they leave release candidate status; they are pinned with `=`.

## M1: Editor core (done)

Plan (decided before implementation; details in ARCHITECTURE.md 3.4, 4.2, 6, 7):

- [x] `buffer`: rope (`ropey` 1.x), transactions of UTF-16 edits, versions
      (one per transaction), line-ending normalization, UTF-16 ↔ char ↔ byte
      conversions, tree-sitter `InputEdit` data per edit
- [x] `buffer`: undo/redo with typing groups (same kind, < 500 ms apart),
      selections restored on undo/redo
- [x] `buffer`: multi-cursor commands: add caret above/below, select next
      occurrence, select all occurrences
- [x] `vfs`: UTF-8 (with/without BOM) reading, CRLF/LF detection, atomic
      save, recovery store (one JSON file per document)
- [x] `project`: open folder, lazy sorted listing (directories first), hide
      `.git`, reject paths escaping the root
- [x] `syntax`: incremental tree-sitter parsing from the rope, highlight
      query → flat token spans for a range
- [x] `lang-js` (TS, TSX, JS/JSX, JSON), `lang-css`, `lang-html`: grammars,
      queries, extension mapping; golden highlight tests
- [x] `settings`: IntelliJ-style key bindings for M1 actions
- [x] `core`: `Session` with project, documents, recovery autosave
- [x] `ferrule-app`: commands; Open Folder dialog; `ferrule <path>`;
      `ferrule-headless` (feature `headless`) for UI tests
- [x] Frontend: layout (toolbar, project tree, tabs, editor, status bar),
      virtualized tree, CodeMirror 6 replica with serialized sync queue,
      highlight decorations, original token theme
- [x] `fixtures/react-ts`; Playwright `ui` tests; smoke test kept
- [x] CI: Chromium for Playwright, clippy for the `headless` feature

**Done when:**

1. `bun tauri dev`, **Open Folder…** on `fixtures/react-ts` (or
   `ferrule fixtures/react-ts`) shows the tree; folders expand lazily; the
   tree only renders visible rows.
2. Clicking files opens them in tabs; switching tabs keeps each file's text,
   cursor and highlighting; closing a tab works.
3. `.ts`, `.tsx`, `.js`, `.jsx`, `.json`, `.css`, `.html` files are
   highlighted by tree-sitter in Rust, and highlighting follows edits.
4. Typing shows a modified marker; Ctrl/Cmd+S saves atomically and keeps the
   file's line endings; the marker clears.
5. Ctrl/Cmd+Z / Ctrl/Cmd+Shift+Z undo and redo through Rust, grouping typed
   words and restoring the selection.
6. Multi-cursor: Alt+Shift+Click adds a caret; double-tap-and-hold Ctrl
   (macOS: Option) + Up/Down clones the caret (IntelliJ's gesture; Alt+Shift+Up
   is "move line" there, so it is not used); Alt+J
   selects the next occurrence; Ctrl+Alt+Shift+J (macOS: Cmd+Ctrl+G) selects
   all occurrences; typing edits at every caret.
7. Unsaved text survives a crash: a Rust integration test drops the session
   without saving and a new session restores the text from the recovery
   file; in the UI, closing and reopening a modified tab restores its text.
8. Tests: buffer (edits, conversions, undo/redo, multi-cursor), vfs, project,
   golden highlight tests per language, core session tests, IPC contract,
   Vitest for view helpers, Playwright `ui` tests for each of 1–7 on
   `fixtures/react-ts`, and the smoke test.
9. All checks pass with zero warnings.

Status: all nine points verified on 2026-11-04 (Linux). Points 1–6 were
also checked by hand in the real app (WebKitGTK, driven under Xvfb); this
found a CSP bug the Chromium tests missed, now covered by a test.

Moved out of M1 (each tracked under M2 below):

- split editors; bracket matching; language-aware auto-indent (M1 keeps
  CodeMirror's "copy previous line's indentation" on Enter, see decisions
  in CHANGELOG); EditorConfig; file watching (external changes are not
  picked up in M1); `.gitignore` greying in the tree; typing-latency
  benchmark in `perf/`; non-UTF-8 files and files over 20 MB (refused with
  an error in M1).

## M2: Search and navigation (done)

Plan (details in ARCHITECTURE.md 3.4, 4.4, 4.5):

- [x] `indexer`: project walk honouring `.gitignore` (plus `node_modules`
      always excluded), file list, TS/JS symbols from the grammars' tags
      queries, on-disk cache keyed by mtime + size, incremental updates
- [x] `search`: IntelliJ-style fuzzy matcher (camel humps, path segments),
      Search Everywhere providers (files, symbols, actions), text search
      (plain/regex, case, whole word) over files and unsaved buffers,
      replace with preview
- [x] `vfs`: file watcher (`notify`), debounced, ignoring excluded folders
- [x] Typed backend → frontend events (tauri-specta) and an event stream in
      the headless test backend
- [x] `buffer`: language-aware Enter indentation in Rust, indent-unit
      detection; Enter grouped with typing in undo; "modified" compares
      text with the saved text
- [x] Frontend: Search Everywhere (double Shift), Go to File / Symbol /
      Line, Recent Files, Find/Replace in Files popups (virtualized lists),
      reload/keep bar for files changed on disk
- [x] Windows: confirm the M1 CI fix (Common Controls manifest) on GitHub
      Actions

**Done when:**

1. Double Shift opens Search Everywhere. Typing `cnt` lists
   `src/components/Counter.tsx` and the symbol `Counter`; Enter opens the
   file at the symbol. Tabs All / Files / Symbols / Actions; actions run.
2. Go to File (Ctrl+Shift+N, macOS Cmd+Shift+O), Go to Symbol
   (Ctrl+Alt+Shift+N, macOS Cmd+Alt+O), Go to Line (Ctrl+G, macOS Cmd+L)
   and Recent Files (Ctrl+E, macOS Cmd+E) open their popups and navigate.
3. The index skips `.gitignore`d paths and `node_modules`, is reused from
   the on-disk cache on reopen (unchanged files are not re-parsed, asserted
   by a Rust test), and follows files changed on disk.
4. Find in Files (Ctrl+Shift+F, macOS Cmd+Shift+F): plain or regex, case
   sensitive, whole word; results show the line with the match; Enter or
   click opens the file at the match; unsaved buffer text is searched, not
   the file on disk.
5. Replace in Files (Ctrl+Shift+R, macOS Cmd+Shift+R): preview shows old →
   new per match; Replace All edits open documents through the buffer
   (undoable) and other files with atomic saves; an invalid regex shows an
   error instead of results.
6. Files changed outside the editor: the tree shows created/deleted files;
   an open file without unsaved changes reloads; an open file with unsaved
   changes shows a bar with **Reload** and **Keep my changes**.
7. Enter is computed in Rust: keeps the line's indentation, indents after
   `{ ( [` and opening markup tags, splits `{|}` onto three lines; Tab
   inserts the file's detected indent unit.
8. Enter and the surrounding typing undo as one step.
9. Undoing back to the saved text clears the modified marker (and redoing
   sets it again).
10. Tests: Rust unit/integration tests for the matcher, indexer and cache,
    text search/replace, watcher-driven updates, indentation, undo grouping
    and the modified state; Playwright `ui` tests for 1, 2, 4, 5, 6, 7, 8
    and 9 on `fixtures/react-ts`; all checks pass with zero warnings.

Status: points 1–10 verified on 2026-11-04 (Linux; Playwright `ui` in
Chromium plus a manual check in the real app). The Windows CI fix from M1
was confirmed on GitHub Actions (test binaries now start); the next Windows
failure (CRLF checkouts breaking golden tests) is fixed by `.gitattributes`
and is confirmed only once pushed.

Follow-ups found in M2:

- [ ] Search Everywhere: stream results per provider over a channel once the
      test bridge supports channels (now request/response).
- [ ] Files changed while the index is being built are only picked up on
      the next change or reopen.
- [ ] Select Next Occurrence is case-sensitive plain matching (no whole-word
      mode yet).

## M2b: Editor polish (done)

Plan:

- [x] `syntax`: language injections (HTML `<script>`/`<style>`, Vue and
      Svelte blocks, Markdown inline text and fenced code), folding ranges,
      bracket pairs and breadcrumbs from the syntax tree
- [x] New languages: SCSS, LESS (`lang-css`), Vue, Svelte (`lang-html`),
      YAML (`lang-yaml`), Markdown (`lang-markdown`); golden tests
- [x] Highlighting fixes: capitalized function names use the function
      color; CSS custom properties (`--gap`) get a variable color
- [x] `settings`: EditorConfig (`indent_style`, `indent_size`, `tab_width`,
      `end_of_line`, `trim_trailing_whitespace`, `insert_final_newline`,
      `charset`), nearest file wins, `root = true` stops the search
- [x] `project`: listings mark `.gitignore`d entries (and `node_modules`)
- [x] Frontend: split editors (two groups, the same file in both), code
      folding, bracket matching, auto-closing brackets and quotes,
      breadcrumbs, greyed ignored entries
- [x] `perf/`: external benchmark harness on a generated ~1000-file project
      (Linux/X11 first)

**Done when:**

1. **Split editors.** "Split Right" (tab button, Search Everywhere action)
   opens the current file in a second group; both groups have their own
   tabs; the same file can be open in both and edits in one appear in the
   other immediately; closing a group's last tab removes the group.
2. **Breadcrumbs.** A bar under the editor shows the structural path at the
   caret (e.g. `App › main › Counter` in a TSX file, `.card › h1`
   in CSS, `scripts › build` in JSON/YAML); clicking a crumb moves the caret
   there.
3. **Folding.** Gutter markers on multi-line blocks (braces, brackets,
   multi-line comments, markup elements, YAML/Markdown sections); click or
   Ctrl+Minus / Ctrl+Plus (macOS Cmd) folds/unfolds; Ctrl+Shift+Minus /
   Ctrl+Shift+Plus folds/unfolds all. Ranges come from Rust.
4. **Brackets.** The bracket pair at the caret is highlighted (from the
   syntax tree, so brackets in strings and comments are ignored);
   Ctrl+Shift+M (macOS Cmd+Ctrl+M) jumps to the matching bracket. Typing
   `(`, `[`, `{`, quotes (and backticks in JS/TS) inserts the closing
   character; typing it again steps over; Backspace in an empty pair
   deletes both.
5. **EditorConfig.** With a `.editorconfig`, Tab and Enter use its
   indentation, tab width follows `tab_width`, and saving applies
   `trim_trailing_whitespace`, `insert_final_newline` and `end_of_line`
   (as one undoable step, visible in the editor).
6. **Ignored files.** `.gitignore`d entries and `node_modules` are shown
   greyed in the tree (still openable).
7. **Highlighting.** `.scss`, `.less`, `.yaml`/`.yml`, `.md`, `.vue` and
   `.svelte` are highlighted, including `<script>`/`<style>` blocks in Vue,
   Svelte and HTML and fenced code in Markdown; the two quirks are fixed;
   golden tests cover every language.
8. **Benchmarks.** `cargo run -p ferrule-perf --release -- …` generates a
   ~1000-file project, launches the release app as a separate process, and
   measures from the outside: time to a window showing the project (screen
   pixels), ready time (process-tree CPU settled), memory (PSS of the whole
   process tree), idle CPU, typing latency (key injected with XTest until
   the glyph appears on screen) and quit time. Results with machine
   details are recorded in `perf/RESULTS.md`; only measured numbers.
9. **Tests.** Rust tests for injections, folding, brackets, breadcrumbs,
   EditorConfig, ignored entries and the new languages (golden); Playwright
   `ui` tests for 1–7; all checks pass with zero warnings.

Status: points 1–9 verified on 2026-11-04 (Linux; Playwright `ui` in
Chromium). The benchmark harness works; its first measurements miss four
budgets (see `perf/RESULTS.md` and the backlog).

Not in M2b (moved to the backlog below): non-UTF-8 encodings and
read-only paging for files over 20 MB.

## Backlog (unscheduled)

- [ ] Non-UTF-8 encodings; read-only paging for files over 20 MB (from M1)
- [ ] `perf/` on macOS and Windows; comparison runs against other IDEs with
      the same method
- [ ] Search-latency benchmark
- [ ] Performance (from `perf/RESULTS.md`, M2b run on Xvfb): idle CPU with an
      open editor (21 % of a core; ~0 % without one), typing latency
      (53 ms median), memory (308 MiB PSS) and "ready" miss the budget.
      Measure on a GPU desktop, then reduce the editor's idle repaint cost
      (caret blink), typing-path work and memory.
- [ ] Thin view (CLAUDE.md, architecture rule 1; from the project review):
      view-model logic still lives in the frontend and should move to Rust
      behind typed IPC: problem sorting and counts (`src/app/problems.ts`),
      tree flattening and visible ranges (`src/tree/tree-model.ts`), the
      newest-Git-status check and branch labels (`src/git/status.ts`), and on the
      unmerged `m5a` branch test rows and summaries (`src/run/format.ts`:
      `visibleRows`, `summaryText`)
- [ ] Typed IPC (CLAUDE.md, architecture rule 2; from the project review):
      `src/ipc/result.ts` hand-writes `IpcResult`; generate it from Rust

## M3: TypeScript intelligence

M3 runs in two parts: M3a (client, diagnostics, hover, navigation) and M3b
(completion, signature help, usages, rename, code actions, formatting, oxc
fast path). Design: [ARCHITECTURE.md, 4.7](ARCHITECTURE.md#47-language-servers-m3).

Before M3a: the M2b Windows CI job failed (`tree-sitter-scss` passes a GCC
flag to MSVC); fixed by vendoring the crate with the upstream build-script
fix (`third_party/tree-sitter-scss`).

### M3a: LSP client, diagnostics, hover, definition (done)

Plan:

- [x] `lsp-client`: Content-Length framing over any async stream, JSON-RPC
      requests with ids, `$/cancelRequest` driven by a `CancellationToken`,
      server→client requests answered, initialize/initialized/shutdown/exit,
      capability negotiation (UTF-16 positions), stderr to `tracing`,
      supervisor that restarts a crashed server with backoff, debounced
      incremental `didChange`, executable discovery
- [x] `fake-lsp-server` (test-only binary in `lsp-client`): scripted server
      that rebuilds the text from incremental changes, honours cancellation,
      publishes diagnostics and can crash on request
- [x] `buffer`: every applied edit also yields an LSP-shaped change (line +
      UTF-16 column, in application order)
- [x] `project`: tsconfig/jsconfig files and npm/pnpm/yarn workspace packages
- [x] `lang-js`: the TypeScript server definition (program, args, language
      ids per file type)
- [x] `settings`: user settings file with `typescript.serverPath`
- [x] `core`: one TypeScript server per project, started on the first JS/TS
      document, document sync from the Rust buffer, diagnostics store, hover
      (Markdown rendered and sanitized in Rust, code highlighted by
      tree-sitter), definition/type definition/implementation, status events
- [x] Frontend: squiggles with hover messages, Problems tool window, Quick
      Documentation popup and mouse hover, Go to Definition (Ctrl+B,
      Ctrl+Click), Type Definition, Implementation, chooser popup, status
      bar server state and problem counts
- [x] CI installs Node, `typescript-language-server` and `typescript` so the
      real-server tests run on all three OSes

**Done when:**

1. **Discovery.** The server is found in this order: the project's
   `node_modules/.bin/typescript-language-server`, the user setting
   `typescript.serverPath` in `settings.json` (app config directory), then
   `PATH`. A server that is a Node script additionally needs `node` on
   `PATH`. If the server or Node is missing, the status bar says so and how
   to fix it, and the editor stays fully usable: nothing blocks or crashes.
2. **Lifecycle.** Opening the first `.ts/.tsx/.js/.jsx/.mts/.cts/.mjs/.cjs`
   file starts one server for the project; the status bar shows
   _starting → indexing (while the server reports progress) → ready_. If the
   server process dies, it is restarted with backoff (0.5 s, 1 s, 2 s, …,
   at most 5 attempts in a row) and every open document is sent again;
   after that the state is _error_ and the action "Restart TypeScript
   Server" starts it again. Opening another project or quitting shuts the
   server down.
3. **Sync.** The server sees exactly the Rust buffer: `didOpen` on open,
   debounced incremental `didChange` (also for undo/redo, Enter, reload,
   save edits and Replace in Files), `didSave`, `didClose`. Requests flush
   pending changes first. A test proves that the text a server rebuilds from
   our changes equals the buffer after edits with emoji and CJK text.
4. **Diagnostics.** Errors, warnings, info and hints from the server show as
   squiggles (four styles); hovering a squiggle shows the message. The
   Problems tool window (Alt+6, macOS Cmd+6, or a click on the status bar
   counts) lists problems grouped by file with counts; clicking one opens
   the file at the location. The status bar shows error and warning counts.
5. **Quick Documentation.** Ctrl+Q (macOS F1) at the caret, or resting the
   mouse on a symbol, shows the hover as rendered Markdown with highlighted
   code; raw HTML and non-http(s) links in the server's Markdown are not
   rendered. A newer hover cancels the older one in the server.
6. **Navigation.** Go to Definition (Ctrl+B / Cmd+B and Ctrl/Cmd+Click), Go
   to Type Definition (Ctrl+Shift+B / Cmd+Shift+B) and Go to Implementation
   (Ctrl+Alt+B / Cmd+Alt+B) open the target file at the target position;
   several targets show a chooser popup; none shows a message.
7. **Workspace.** The project's `tsconfig.json`/`jsconfig.json` files and
   npm/yarn (`package.json` `workspaces`) or pnpm (`pnpm-workspace.yaml`)
   packages are detected and shown in the server status tooltip; the
   server's workspace folders are the project root plus the workspace
   packages.
8. **Tests.** `lsp-client` unit tests (framing, ids, cancellation, server
   requests, debounce) and tests with `fake-lsp-server` (incremental sync
   with emoji/CJK, crash and restart, shutdown); position conversion tests;
   core integration tests against the real `typescript-language-server`
   (diagnostics, hover, cross-file definition, edits with emoji/CJK) that
   print a reason and skip when it is not installed; Playwright `ui` tests
   on `fixtures/react-ts` for 4, 5 and 6 with the real server and for 1
   (server missing); all checks pass with zero warnings.

Status: points 1–8 verified on 2026-11-05 on Linux, with
typescript-language-server 6.0.3 and TypeScript 6.0.3 (Bun global install),
Node 24. The real-server Rust and Playwright tests ran against that server;
CI installs the same versions. Not yet confirmed on macOS/Windows CI (needs a
push).

Known gaps found in M3a (tracked here):

- [ ] Opening navigation targets outside the project (e.g. `lib.dom.d.ts`)
      (M3b, point 8)
- [ ] Links in hover documentation are shown but do not open the browser
- [ ] `fixtures/react-ts` has no `node_modules`, so React imports show
      "Cannot find module" errors until `bun install` is run in it (M3b,
      point 10)
- [ ] Diagnostics of files that are not open are not requested
      (pull diagnostics / project-wide check)

### M3b: completion, refactoring, code actions (done)

**Done when:**

1. **Completion.** Typing a trigger character (`.`, `"`, `'`, `/`, `@`, `<`)
   or Ctrl+Space opens a virtualized popup; items are fuzzy-filtered and
   ranked in Rust while typing; details and docs load lazily
   (`completionItem/resolve`) for the selected item; accepting inserts
   snippets with tab stops and applies `additionalTextEdits` (auto-import)
   as one undoable step; a newer completion request cancels the older one.
2. **Parameter hints.** Ctrl+P (macOS Cmd+P) and typing `(` or `,` show the
   signature with the active parameter highlighted.
3. **Find Usages.** Alt+F7 (macOS Option+F7) lists references grouped by
   file in a results panel; clicking one opens the location.
4. **Rename.** Shift+F6 renames project-wide after a preview (files and
   occurrence counts); each open document changes as one undo step; closed
   files are rewritten atomically; a file that changed on disk meanwhile is
   not overwritten.
5. **Code actions.** Alt+Enter shows quick fixes and refactorings at the
   caret; Organize Imports (Ctrl+Alt+O, macOS Ctrl+Option+O) and "Add
   missing import" work.
6. **Formatting.** Reformat Code (Ctrl+Alt+L, macOS Cmd+Option+L) uses the
   server's document formatting as one undo step (Prettier is a follow-up).
7. **oxc fast path.** Unused imports are greyed out, and imports can be
   sorted instantly in-process with `oxc`, without waiting for the server.
8. **Read-only library files.** Definitions and usages in files outside
   the project (`lib.dom.d.ts`) or inside `node_modules` open in a read-only
   editor (lock marker in the tab; typing does nothing; hover and navigation
   work there too).
9. **Typing latency.** Timing spans on the typing path (key → local echo
   frame → Rust buffer → highlights → frame) in the view and in Rust,
   collected by `ferrule-perf`. A baseline before M3b and a run with
   completion, signature help and diagnostics active are recorded in
   `perf/RESULTS.md`; M3b must not make the median worse.
10. **Fixture.** `fixtures/react-ts` has `@types/react` and
    `@types/react-dom` as devDependencies with a committed `bun.lock`;
    JSX type-checks without errors; CI installs them.
11. **Tests.** Mock-server tests for completion, cancellation, rename and
    workspace edits; golden tests for refactor edits (snippet expansion,
    workspace edits, import sorting); real-server integration tests;
    Playwright `ui` tests for 1–8; all checks pass with zero warnings.

Status (2026-11-05, Linux, typescript-language-server 6.0.3): **done**,
except the open items below. "Real server" means
`crates/core/tests/lsp_real_m3b.rs`, "mock" means `fake-lsp-server` tests in
`crates/core/tests/integration/lsp_fake.rs`, "UI" means `e2e/ui/lsp.spec.ts`.

- Point 1, completion: trigger characters (`.` real server, mock, UI),
  Ctrl+Space and word prefixes (UI), ranking and filtering in Rust (real
  server, unit), lazy details (real server), auto-import on accept (real
  server, UI: the import is merged into the existing one), a newer request
  cancels the older one (mock). Snippets: parsing and tab-stop positions
  are unit-tested only.
- Point 2, parameter hints: `(` and `,` open them (real server, UI); Ctrl+P,
  macOS Cmd+P.
- Points 3 and 4, Find Usages and Rename: real server, mock (emoji/CJK
  positions across two documents) and UI; closed file changed after the
  preview is skipped and one undo step per open document (real server).
- Point 5, code actions: Alt+Enter adds a missing import (real server and
  UI, through a server command and `workspace/applyEdit`); Organize Imports
  (real server).
- Point 6, formatting: real server and UI (one undo step).
- Point 7, oxc: unused imports shown faded without any server (UI, core
  test) and Sort Imports (golden tests, real session).
- Point 8, read-only library files: `lib.dom.d.ts` (real server) and
  `@types/react` (UI: RO tab, typing ignored).
- Point 9, typing latency: before and after recorded, no measurable
  regression (`perf/RESULTS.md`); the 8 ms budget is still missed on Xvfb.
- Point 10, fixture types: done.
- Point 11, tests: as listed above; all checks pass with zero warnings.

Open M3b items:

- [ ] Snippet tab-stop navigation in the editor verified end to end (the
      TypeScript server rarely returns snippets with the current settings)
- [ ] macOS/Windows CI confirmation (needs a push)

### Later in the TypeScript track

- [ ] Extract variable/function/component
- [ ] ESLint and Prettier integration; Emmet

## M4: Terminal and Git

Design: [ARCHITECTURE.md, 4.9](ARCHITECTURE.md#49-terminal-and-git-m4).
Functional UI only (visual polish is M6). In two parts, written back to
back without a stop (change of plan with the M4 build workflow below).

Before M4: Windows CI had failed since M3a (EPERM deleting the UI tests'
temp projects that the backend still held open); fixed in the test harness,
confirmed only after a push.

**M4 build workflow (2026-11-05).** The maintainer's connection is slow, so
nothing is downloaded during M4. M4a and M4b are written back to back
without fetching; code that needs crates not yet in the local cache
(`portable-pty`, `alacritty_terminal` and their dependencies) is written
against their locally saved sources, kept in small adapters behind traits,
and is not compiled until the maintainer runs `cargo fetch` once at the end.
Everything else (pure logic, other crates, the frontend) is checked and
tested offline. CI on GitHub compiles and tests everything after the
maintainer pushes; compile errors are fixed from its logs. What is verified
offline is listed in ARCHITECTURE.md, 4.9.

### M4a: Terminal

**Done when:**

1. **Shell.** Alt+F12 (macOS Option+F12) opens the Terminal tool window
   with a shell in the project root: `terminal.shellPath` (and
   `terminal.shellArgs`) from `settings.json`,
   else `$SHELL` (Unix, login shell on macOS) or `pwsh`, `powershell`,
   `%ComSpec%` (Windows). If the shell cannot start, the tab says why.
2. **Tabs.** New (+, Ctrl+Shift+T while the terminal has focus), close,
   rename (double-click the tab); the tab title follows the shell's title
   unless renamed; an exited shell shows its exit code.
3. **Terminal behavior.** Colors (16, 256, truecolor), bold/underline/
   inverse, cursor, wide characters, alternate screen (e.g. `less`, `vim`),
   resize to the window (the program sees the new size), scrollback (mouse
   wheel, 10 000 lines), mouse selection, copy (Ctrl+Shift+C, macOS Cmd+C)
   and paste (Ctrl+Shift+V, macOS Cmd+V, bracketed when the program asks).
4. **Keys.** While the terminal has focus every key goes to the shell
   (Ctrl+C, Ctrl+D, Ctrl+R, arrows, Tab, Escape, F-keys), except Alt+F12 and
   the terminal's own copy/paste/new-tab keys.
5. **Links.** `src/a.ts:12:5`, `src/a.ts:12`, `src/a.ts(12,5)`, absolute
   paths and `file://` URLs in the output are underlined on Ctrl/Cmd hover
   and Ctrl/Cmd+click opens the file at that line and column (only if the
   file exists).
6. **Cleanup.** Closing a tab, opening another project or quitting ends the
   shell and everything it started (process group on Unix, Job Object on
   Windows); a test proves no process survives on each OS.
7. **Never blocks.** Output is batched per frame with one frame in flight;
   `yes` running for 10 s keeps the editor typing responsive and Ferrule's
   memory flat; Ctrl+C stops it at once.
8. **Tests.** PTY spawn/echo/resize/exit and cleanup tests on Linux, macOS
   and Windows in CI; a flood test; link-parser and key-encoding unit tests;
   Playwright `ui` tests for 1, 2, 3 (subset), 4, 5 and 6 (close a tab);
   all checks pass with zero warnings.

**Status (2026-11-06):** compiled and tested on Linux after the fetch (see
ARCHITECTURE.md 4.9, "What M4 verified"); macOS and Windows on CI after the
push.

- [x] 1 Shell: `terminal.shellPath`/`shellArgs`, else `$SHELL` (login shell
      on macOS), `pwsh`/`powershell`/`ComSpec`; starts in the project root
      (real shell); the tool window says why a shell cannot start.
- [x] 2 Tabs: new (+, Ctrl+Shift+T / Cmd+T), close, rename, title from the
      program unless renamed, exit code shown.
- [ ] 3 Terminal behavior: colors, attributes, cursor, wide characters,
      resize (the program sees the new size, tested), wheel scrollback,
      mouse and word selection, copy/paste (tested with a real shell).
      Tested on Linux with a real PTY (`crates/terminal/tests/native.rs`):
      the alternate screen (`ESC[?1049h`/`l` sent by `printf`, not `less` or
      `vim`: the normal screen and its scrollback come back unchanged) and
      the 10 000-line scrollback limit (30 000 lines leave exactly 10 000,
      the oldest dropped). Not tested: memory use under the limit (not
      measured), macOS/Windows (the tests are Unix only), a Playwright test
      of either.
- [x] 4 Keys: everything goes to the shell except Alt+F12 and the
      terminal's copy/paste/new-tab keys (history with the arrow keys
      tested in a real shell).
- [x] 5 Links: underlined on Ctrl/Cmd hover, Ctrl/Cmd+click opens the file
      at line and column, only existing files.
- [ ] 6 Cleanup: closing ends the running program (tested on Linux);
      Windows Job Object and macOS not run yet (CI).
- [ ] 7 Never blocks: a 200 000-line flood is batched (frames bounded by
      the 16 ms interval) and the terminal stays responsive; a `node` flood
      in the UI too. Not measured: memory during 10 s of `yes`.
- [ ] 8 Tests: all pass on Linux (unit, in-memory, native PTY, real-shell
      Playwright); macOS and Windows CI pending.

### M4b: Git basics (after M4a)

**Done when:**

1. **Status.** The repository containing the project is discovered; files
   are modified, added, deleted, untracked, ignored, renamed or conflicted,
   refreshed after file changes, Ferrule's own writes and on window focus,
   without blocking typing.
2. **Tree.** Files and folders show status colors and markers.
3. **Gutter.** Added/modified/deleted line markers against the index (and
   HEAD for staged changes); clicking a marker shows the old text and
   "Rollback" restores the hunk as one undo step.
4. **Diff.** A file against HEAD, side-by-side and unified, with word-level
   highlights.
5. **Commit.** A commit tool window lists changed files with checkboxes
   (stage/unstage), a message, Amend and Commit; clear errors for missing
   `user.name`/`user.email`, failing hooks and empty commits.
6. **Branches.** A popup lists local and remote branches; checkout, create
   and delete; checkout is refused when local changes would be overwritten.
7. **Blame.** Toggleable blame in the gutter with author, date and message
   on hover.
8. **History.** A list of commits for the repository and for a file
   (graph, stash and the merge-conflict resolver are follow-ups).
9. **Safety.** No network or credential-using command runs without an
   explicit user action; no credentials are stored.
10. **Tests.** Integration tests on real repositories created in temp
    directories (status, commit, branch, blame, diff, gutter hunks);
    Playwright `ui` tests for 2-8; all checks pass with zero warnings.

**Status (2026-11-06):** built and tested on Linux with git 2.56
(the `git` executable, see ARCHITECTURE.md 4.9); CI on macOS/Windows not
run yet.

- [x] 1 Status, refreshed after file changes, saves, Git writes and window
      focus (debounced, off the async workers).
- [x] 2 Tree colors for files and folders containing changes.
- [ ] 3 Gutter: markers against the index with old text, Rollback (one undo
      step) and Ctrl+Alt+Z / Cmd+Alt+Z. Not done: separate markers for
      staged changes (against HEAD).
- [x] 4 Diff against HEAD, side by side and unified, word highlights.
- [x] 5 Commit window (Alt+0 / Cmd+0): checkboxes stage, message, Amend,
      errors for identity, hooks, empty commits; saves first.
- [x] 6 Branches popup (status bar branch, or Find Action "Branches…"):
      local and remote, checkout (refused with unsaved documents; git's
      refusal shown), create, delete with a second confirmation when
      unmerged.
- [x] 7 Blame (Find Action "Annotate with Git Blame"; no default key, as in
      IntelliJ) with author, date and message on hover.
- [x] 8 History (Alt+9 / Cmd+9): branch or current file.
- [x] 9 Safety: only local subcommands, prompts off, no credentials.
- [x] 10 Tests: real-repository integration tests (crate and core) and
      Playwright tests for 2-8, plus WCAG checks of the Git surfaces.

## M5: Run, debug, tests

Design: [ARCHITECTURE.md, 4.10](ARCHITECTURE.md#410-run-configurations-tests-and-debugging-m5).
Functional UI only (M6 does the visuals); new panels go into the bottom
tool window. In two parts; M5b starts after the maintainer says "continue
with M5b". Work happens on the `m5a` branch until CI on `main` is green.

### M5a: Run configurations and test runner

**Done when:**

1. **Configurations.** Node file, npm script, Vitest, Jest and Playwright
   configurations are stored in `.ferrule/run.json` (versioned, sorted) and
   edited in the UI: name, kind, file/script/scope, working directory,
   arguments, environment variables, package manager.
2. **Detection.** One configuration per `package.json` script and per test
   framework found in the dependencies is offered; the package manager
   comes from `packageManager`, else the lockfile, and the npm-script
   command uses it (`bun run`, `pnpm run`, `yarn run`, `npm run`).
3. **Run popup and keys.** A popup lists stored and detected
   configurations; Run (Shift+F10, macOS Ctrl+R), Run Current File
   (Ctrl+Shift+F10, macOS Ctrl+Shift+R), Stop (Ctrl+F2, macOS Cmd+F2),
   Rerun (Ctrl+F5, macOS Cmd+R), the popup (Alt+Shift+F10, macOS Ctrl+Alt+R).
4. **Run tool window.** One tab per run; output with ANSI colors, scrollback,
   selection and clickable `file:line:col` links (the M4 terminal emulator);
   running / exit code and duration; Stop and Rerun buttons.
5. **Trust.** Nothing runs on open. The first run in a project shows the
   exact command line and asks "Trust this project"; the answer is stored
   per project in Ferrule's data folder; configurations are re-read before
   every run.
6. **Cleanup.** Stop, closing a tab, closing or replacing the project and
   quitting end the whole process tree (process group / Job Object);
   `close_project` waits for run processes; a test proves no process
   survives, on every OS in CI, with programs started directly (no shell).
7. **Test runner.** Vitest, Jest and Playwright run with their JSON
   reporter; the results become a tree (file > suites > tests) with status,
   duration, failure messages and stack frames with clickable locations;
   re-run failed, run one test or one file, filter by status, a summary bar.
8. **Gutter.** Run icons next to `describe`/`it`/`test` blocks (tree-sitter,
   in Rust); clicking runs that test; the icon shows its last status.
9. **Tests.** Parsers tested offline with reporter JSON for each framework
   (recorded from the real tool: Vitest, Playwright and Jest; the older
   handwritten Jest report stays as a second, labeled fixture);
   command building and detection unit-tested; cleanup tests on every OS;
   UI tests against a fixture project with an in-memory runner (test-only);
   real runs against the fixture where the tools can be found, else skipped
   with a message; all checks pass with zero warnings.

**Status (2026-11-15):** built and tested on Linux (Node 24.19, Vitest
5.1.0, Playwright 1.64.1); macOS and Windows on CI after the push. "Core
fake" means `crates/core/tests/integration/runs.rs` with the in-memory run
backend, "core real" the same file starting real programs, "UI" means
`e2e/ui/run.spec.ts` (fake run backend by default; "UI real" with
`FERRULE_E2E_REAL_RUNS=1`).

- [x] 1 Configurations: stored in `.ferrule/run.json`, created, edited,
      deleted and run from the editor (core fake, UI, UI real).
- [x] 2 Detection: scripts and test frameworks from `package.json`;
      package manager from `packageManager`, then the lockfile (unit tests).
- [x] 3 Popup and keys: Alt+Shift+F10 popup, Shift+F10, Ctrl+Shift+F10,
      Ctrl+F2, Ctrl+F5, Alt+4 (UI; Alt+4 shows the window, hides it while it
      has the focus, and brings it to the front when it does not).
      macOS bindings (including Cmd+4) are defined but not run.
- [x] 4 Run window: a tab per run, exit code and duration, Stop and Rerun,
      Ctrl/Cmd+click on `file:line:col` in the output (UI, UI real). Colors
      and selection come from the M4 terminal view; not asserted for runs.
- [x] 5 Trust: the exact command and folder are shown, Cancel runs nothing,
      the answer is stored outside the project and remembered; "Revoke
      Project Trust" makes the next run ask again (core fake, UI, UI real).
- [ ] 6 Cleanup: Stop, closing the project and quitting end the process
      tree (core fake; core real on Linux: a Node run with its own child,
      the folder is deleted after `close_project`; UI real: Stop of
      `npm run dev`). Closing a running tab uses the M4 terminal close,
      not separately tested. macOS and Windows: CI pending.
- [x] 7 Test runner: Vitest and Playwright reports from the real tools
      (core real) and recorded (core fake, UI); tree, durations, failures
      with clickable stack frames, Rerun Failed, one test or one file again,
      status filters, summary (UI). Jest 30.5.2 (a devDependency of
      `fixtures/test-runners`, own `bun.lock`): a real run through the JSON
      reporter is parsed into the tree (core real, `real_jest_run`; skipped
      with a message when `bun install --cwd fixtures/test-runners` has not
      run) and its report is recorded as `jest.json` (parser unit test). The
      real report parsed with no parser change. The UI tests (fake backend)
      still replay the handwritten Jest report; Jest is not run in the UI.
- [x] 8 Gutter: markers from tree-sitter blocks, click runs the block, the
      caret anywhere in a test body runs it, last status shown (core fake,
      UI, UI real).
- [ ] 9 Tests: as listed; all checks pass on Linux. CI on macOS and Windows
      has not run M5a yet.

Open M5a items: CI on macOS and Windows (Windows `.cmd` shims and Job
Objects for runs); typing latency with gutter markers not measured; the CI
step that installs the fixture's Jest (`bun install --frozen-lockfile --cwd
fixtures/test-runners`) has not run on GitHub yet, so `real_jest_run` is
unconfirmed there. Closed: Jest against the real tool (Linux), a UI test for
Alt+4, and (B-T22) running one test or rerunning failed tests on Vitest 3 and
4: the name separator of `-t` is now chosen by the installed Vitest major
(a space for 3 and 4, `" > "` for 5; an unreadable version keeps `" > "` and
is logged). The comment that called `" > "` "verified" had only been checked
on Vitest 5; the real-tool tests (`crates/run-debug/tests/vitest_versions.rs`)
now cover 3.2.7, 4.1.12 and 5.1.1. Open: CI does not install the variants
(`bun install --cwd fixtures/test-runners/variants/vitest-<3|4|5>`), so those
tests skip there; and the debug gate for Vitest < 5 (B-T12) is unchanged.

### M5b: Node debugger (after M5a)

**Done when:**

1. **Protocol.** A Chrome DevTools Protocol client (new crate `cdp-client`)
   over a WebSocket to `node --inspect-brk=127.0.0.1:<random port>`; no
   external debug adapter; a protocol-neutral session model leaves room
   for DAP.
2. **Breakpoints.** Toggle in the gutter (click, Ctrl+F8), conditional and
   log-point breakpoints, persisted per project, verified/unverified state;
   TypeScript source maps resolved so breakpoints in `.ts` files hit.
3. **Stepping.** Debug (Shift+F9), Resume (F9), Step Over (F8), Step Into
   (F7), Step Out (Shift+F8), Pause, Stop.
4. **Debug tool window.** Call stack (click to select a frame and jump),
   variables with lazy expansion, watches, a console with evaluate; the
   execution line highlighted in the editor; inline values if cheap.
5. **Tests from the gutter.** Debug a single test.
6. **Safety and cleanup.** Inspector on 127.0.0.1 only, random port; no
   debuggee left running; `close_project` ends debug sessions.
7. **Tests.** Client against a scripted fake CDP server (offline); real
   Node tests when available (breakpoint hit, step, variables, stop); UI
   tests with a fake backend.

Follow-ups, not M5: browser (Chrome) debugging, DAP for other languages.

**Open item (found in B-T17): recovery restore and breakpoints are untested.**
When a document opens and a recovery file's text replaces the saved text
(`open_document`), the stored breakpoints are left where they are, on the
assumption that they were stored for the edited text. That is plausible and not
tested; if a recovery file differs in line count from the file on disk the
breakpoints may sit on the wrong lines. Needs an integration test that opens a
recovery file with breakpoints stored, and a decision on which text the stored
lines belong to.

**Open item (found in M5b-10): Playwright tests cannot be debugged.**
Playwright runs every test in a worker process. Started under Node's
`--inspect-brk`, the worker inherits the flag and fails with "address already
in use", and a breakpoint in the test body never hits (Playwright 1.65.1, with
and without `--workers=1`). Ferrule says so when the debug icon of a
Playwright test is clicked and starts nothing. Supporting it needs
auto-attach to child processes (`NodeWorker` / `Target.setAutoAttach`).
Evidence: ARCHITECTURE.md, 4.10.7.

**Closed (B-T24): stops are mapped back through source maps.** The execution
line and every frame of the call stack show the original file and line (the
generated position stays in `DebugLocation.generated`). Core keeps each
script's `sourceMapURL` from `Debugger.scriptParsed` (bounded: 20,000 scripts,
no `data:` URL over 4 MB), reads the map when a stop first needs it (5 s budget
per stop, ends with the session, never over the network) and keeps at most 32
decoded maps. A map that is missing, too large or broken is logged and its
frames keep the generated position; library frames are never mapped. The
mapped file goes through the same project-relative path rules as any other
frame. Checked with real Node on the TypeScript fixture (`debug-app`) and with
the real Vitest 5.1.1 e2e (`src/math.ts`, line index 1). Known limit: the
call stack has no UI yet, so its original lines are checked in the core test
only. A frame on the first line of a wrapped module reports a negative column,
which is clamped to 0; a stop there maps only if the map has a segment at or
before column 0 of that line.
Other known limits of the mapping: a source such as `webpack://...` has no
file and is dropped, so its frames keep the generated position; the 20,000-URL
cap is first come, first kept (scripts parsed later are not mapped); a slow
map can delay a stop by up to 5 s (the budget of one stop); a stop with more
than 32 user scripts maps the 32 innermost.

**Open items from the review of B-T12 (small, none blocks it).**

- Re-check Vitest 3 and 4 for the debug flags now that B-T22 fixed `-t`;
  until then they are refused (ARCHITECTURE.md, 4.10.7).
- `project_relative` clones each `Paused` event and canonicalizes every frame
  on every stop; a per-session cache of `absolute path -> relative` would make
  stepping cheaper.
- The debug icon is the emoji 🐞: replace it with the Lucide `bug` icon when
  the icon system (M6-2) is merged; the button now has an aria-label.
- What a second click on the debug icon does while a start is still in flight
  was not checked; it needs a test and a clear error, not a second inspector.
- The port is picked, released and bound later by the tool; for Vitest the
  window is wider than for Node. A retry or a log line when the attach fails
  would make it diagnosable.
- One command test asserts `args[1] == "run"`; prefer a `contains` check.
- Jest is covered at command level only; a gated real-Jest test would close it.

**Design:** [ARCHITECTURE.md, 4.10.1 to 4.10.8](ARCHITECTURE.md#410-run-configurations-tests-and-debugging-m5)
(written for M5b on 2026-11-20, from the m5a code; the maintainer said
"Start M5b"). Work continues on the `m5a` branch until CI on `main` is
green; slice PRs target `m5a`. Each slice is one task, one branch, one PR,
and passes every check in `CLAUDE.md` with zero warnings before it is
merged. A slice does not start before the ones it needs are merged.

**Decisions taken in the plan** (review them before M5b-1 starts):

- CDP over `tokio-tungstenite` (MIT, no TLS), picked over a hand-written
  WebSocket; a minimal HTTP request for `/json/list` instead of an HTTP
  client.
- Source maps decoded in `run-debug` with no dependency; fallback is
  `oxc_sourcemap` if the decoder is not small.
- Breakpoints and watches live in Ferrule's data folder
  (`projects/<hash>.json`), not in the project, so they are not committed.
- Log points print through the debuggee's `console.log` (so they appear in
  the Run tab); the Debug console shows evaluate results and
  `console.*` from the inspector.
- Only the process Ferrule starts is attached; child-process and worker
  auto-attach is a follow-up.
- `dap-client` stays the empty M0 placeholder.

**Open questions, answered inside the slice that needs them** (not guessed
here): which Vitest/Jest/Playwright options keep a test in the debugged
process for the installed versions (answered in M5b-10, with the evidence
in ARCHITECTURE.md, 4.10.7: Vitest 5 `--inspectBrk` with
`--no-file-parallelism`, Jest `--runInBand`, Playwright not supported);
where a log point's
output shows (M5b-6); whether `setBlackboxPatterns` for `^node:` keeps
stepping out of Node's modules (M5b-2); whether the pick-then-release
port race shows in practice (M5b-1); the Windows path-case rules of
`file://` URLs against real Node on a Windows runner (M5b-4, M5b-11).

### M5b slices, in order

Dependencies are written as "needs". Slices 1 to 4 are independent of the UI
and of each other except where stated, so they can run in parallel; the UI
slices 8 and 9 only need the fake backend from slice 5.

1. **M5b-1 `cdp-client` transport.** _Needs:_ nothing.
   _Files:_ `crates/cdp-client/` (new: `Cargo.toml`, `src/lib.rs`,
   `src/transport.rs`, `src/discover.rs`, `src/testing.rs` fake server),
   `Cargo.toml` and `Cargo.lock` (workspace member and the dependency),
   `deny.toml` only if `cargo deny` needs it (stop and report instead),
   `THIRD_PARTY_LICENSES.md`, `docs/ARCHITECTURE.md` (the crate list),
   `CHANGELOG.md`.
   _Done when:_ `discover`, `connect`, `call`, `CdpEvents`, `close` work
   against the fake server; tests cover id correlation, protocol errors,
   timeout, cancellation (connecting and pending), peer close, event
   flood, non-loopback URL refused; `cargo deny check` passes on all four
   targets and the new crates are listed; no `unwrap` outside tests.
2. **M5b-2 CDP protocol subset and real Node smoke test.** _Needs:_ 1.
   _Files:_ `crates/cdp-client/src/protocol/` (typed subset), tests under
   `crates/cdp-client/tests/`, `CHANGELOG.md`.
   _Done when:_ typed calls and events for the subset in 4.10.1 round-trip
   against recorded JSON (taken from real Node 20+ output and saved as test
   data); a real-Node test (skipped without `node`) starts
   `node --inspect-brk=127.0.0.1:<port>` on a two-line script, discovers,
   connects, `Debugger.enable`, `Runtime.runIfWaitingForDebugger`, receives
   `Debugger.paused`, resumes and sees the connection close; the process
   is gone afterwards.
3. **M5b-3 Session model, breakpoint store, log points, fake backend.**
   _Needs:_ nothing.
   _Files:_ `crates/run-debug/src/debug.rs` (model), `breakpoints.rs`
   (store, `shift_for_edit`, file format), `logpoint.rs`, `fake_debug.rs`
   (behind `testing`), `src/lib.rs`, `CHANGELOG.md`.
   _Done when:_ the model in 4.10.2 exists with unit tests for toggling,
   sorting, round trip of the stored form, every `shift_for_edit` case
   (insert above, delete above, delete the line, multi-line edit across
   it), `logpoint_condition` with hostile input; the fake backend plays a
   scripted session (start, pause with frames, step, end); `run-debug`
   still has no process or tokio dependency.
4. **M5b-4 Source maps.** _Needs:_ nothing.
   _Files:_ `crates/run-debug/src/sourcemap.rs`, `urls.rs` (`file://` ↔
   path, per-OS case rules), `fixtures/debug-app/` (a small TypeScript
   file with the `tsc`-made `.js`, `.js.map` and a README saying how),
   `CHANGELOG.md`.
   _Done when:_ the decoder maps both directions on the fixture and on the
   specification's examples (blank line moves to the next mapped line,
   `sourceRoot`, inline data URL), malformed maps return an error and
   never panic (a short fuzz-style test), URL conversion is tested for
   POSIX and Windows paths on every OS, and the decoder is under about 250
   lines or the slice stops and proposes `oxc_sourcemap`.
5. **M5b-5 Debug session lifecycle in core, IPC and keymap actions.**
   _Needs:_ 1, 2, 3.
   _Files:_ `crates/core/src/debug.rs` (driver, `DebugBackend` trait, CDP
   backend without breakpoints yet), `crates/core/src/runs.rs` (a debug
   run starts through the M5a path), `crates/core/src/session.rs`
   (`close_project` ends sessions), `crates/ipc/src/lib.rs` (types,
   events), `src-tauri/src/` (commands), `src-tauri/src/bin/headless.rs`
   (`--fake-debug`), `crates/settings/src/lib.rs` (actions
   `Debug`, `Resume`, `StepOver`, `StepInto`, `StepOut`, `Pause`,
   `ToggleBreakpoint`, `ToggleDebugWindow` and their keys),
   `src/ipc/bindings.ts` (generated), `CHANGELOG.md`.
   _Done when:_ `start_debug` (trust included), `debug_resume`,
   `debug_step_*`, `debug_pause`, `stop_debug` work against the fake
   backend and, in a core test, against real Node (a script paused at the
   first line, stepped, resumed, stopped); `debug-event` carries `Started`,
   `Paused`, `Resumed`, `Ended` with `seq`; inspector flags in a
   configuration are refused; Stop and `close_project` leave no process
   and no task, also while paused; the keymap test (one binding per
   action) passes.
6. **M5b-6 Breakpoints in core: set, verify, persist, source maps.**
   _Needs:_ 3, 4, 5.
   _Files:_ `crates/core/src/debug.rs` and a new `crates/core/src/breakpoints.rs`
   (store IO in the data folder, edit shifting hook, resolution via source
   maps, late `scriptParsed`), `crates/core/src/edits.rs` (the hook),
   `crates/ipc/src/lib.rs`, `src-tauri/src/`, `src/ipc/bindings.ts`
   (generated), `CHANGELOG.md`.
   _Done when:_ `toggle_breakpoint`, `update_breakpoint`,
   `remove_breakpoint`, `breakpoints` and `BreakpointsChanged` work with
   and without a session; breakpoints persist across a project reopen and
   shift with edits; conditions and log points reach the debugger; a
   `.ts` breakpoint hits through the fixture's source map and is
   `Unverified` until its script loads; real-Node core test: a breakpoint
   hit with a condition and a log point printing into the run output.
7. **M5b-7 Frames, variables, evaluate, watches in core.**
   _Needs:_ 5.
   _Files:_ `crates/core/src/debug.rs` (scopes, lazy `variables`,
   `evaluate`, watches, frame mapping through source maps when 6 has
   landed, else generated positions), `crates/ipc/src/lib.rs`,
   `src-tauri/src/`, `src/ipc/bindings.ts` (generated), `CHANGELOG.md`.
   _Done when:_ `debug_select_frame`, `debug_variables` (100 at a time,
   cycles safe), `debug_evaluate` (errors from the debuggee come back as
   text, not as IPC errors), `watches` commands work; real-Node core
   test: variables of objects, arrays and closures expand lazily,
   evaluate in a chosen frame, a throwing watch shows its error.
8. **M5b-8 UI: breakpoint gutter, execution line, debug keys.**
   _Needs:_ 5 (fake backend); works fully with 6.
   _Files:_ `src/editor/` (breakpoint gutter, execution-line
   decoration), `src/run/` or a new `src/debug/` (debug actions in
   `RUN_ACTIONS`-style `DEBUG_ACTIONS`), `src/app/workbench.ts`,
   `src/styles/` (CSS variables only), `e2e/ui/debug.spec.ts` (new),
   `fixtures/` only if a fixture is missing, `CHANGELOG.md`.
   _Done when:_ with `--fake-debug`, a gutter click and Ctrl+F8 toggle a
   breakpoint (verified, unverified, disabled, conditional, log point
   shown), the popup edits condition and log message, Debug (Shift+F9)
   starts the session, a pause opens the file and shows the execution
   line, F8/F7/Shift+F8/F9 and Stop work, also while the Run tab has the
   focus; the gutter never holds line numbers of its own (verified by
   an edit test); the Playwright spec passes on Linux.
9. **M5b-9 UI: Debug tool window.** _Needs:_ 7, 8.
   _Files:_ `src/debug/` (window, call stack, variables tree, watches,
   console), `src/app/workbench.ts`, `src/styles/`, `e2e/ui/debug.spec.ts`,
   `CHANGELOG.md`.
   _Done when:_ with `--fake-debug`, Alt+5 (Cmd+5) toggles the window;
   the call stack is virtualized and a click selects a frame and jumps;
   variables expand lazily; a watch can be added and updates on the next
   stop; the console evaluates and shows results; library frames are
   dimmed; inline values are either done or listed here as not done.
   _Status (M5b-9):_ call stack, variables (lazy, 100 at a time), watches,
   console and the toolbar are done. **Not done: inline values** (the value
   of a variable shown after its line in the editor while paused). They need
   the variable names of a line from Rust and a decoration in the editor;
   until then values are read in the Variables pane, in watches or by
   evaluating in the console. Also not done: console output of the program
   (`console.*` through the inspector, the `Console` event of the design) and
   "add to watches" from a variable row.
10. **M5b-10 Debug a single test from the gutter.** _Needs:_ 5, 8.
    _Files:_ `crates/run-debug/src/command.rs` (debug flags per framework),
    `crates/core/src/runs.rs`, `crates/core/src/debug.rs`, `src/` (a debug
    icon on a test block), `e2e/ui/debug.spec.ts`, `CHANGELOG.md`.
    _Done when:_ for Vitest and Jest the options that keep the test in
    the debugged process are verified against the installed tool and the
    evidence (command and result) is written into 4.10.7 (Jest: from its
    docs where it is not installed, said so); Playwright is checked the
    same way afterwards and is either supported or listed as not
    supported; a test block can be debugged from the gutter and a
    breakpoint in the test file and in the code under test hits (real
    Vitest where available); unsupported frameworks or
    versions give a clear message and no half-started session.
11. **M5b-11 Close-out.** _Needs:_ 1 to 10.
    _Files:_ `e2e/ui/debug.spec.ts` (real-Node spec under
    `FERRULE_E2E_REAL_RUNS=1`), `perf/` (idle CPU and memory with a paused
    session, measured), `docs/ROADMAP.md`, `docs/ARCHITECTURE.md` (what
    M5b verified and decisions to review, like M5a's), `CHANGELOG.md`,
    `CLAUDE.md` (status line), `README.md` if the feature list changes.
    _Done when:_ all seven M5b items above are checked with evidence;
    nothing is left running after Stop, window close and `close_project`
    (checked by listing processes); CI results on macOS and Windows are
    recorded (or listed as open, never claimed); `du -sh target` is
    reported.

**M5b close-out (M5b-11, 2026-12-03).** Evidence for each item of "Done when"
above. "Test" means a test in the repository; whether it passes is Jim's run
(`cargo test`, Playwright with `FERRULE_E2E_REAL_RUNS=1`), which the author of
this slice does not run. What the author ran: the `ferrule-perf` build and
clippy, the release build, and the perf runs below.

| #   | Item              | Evidence (tests by name)                                                                                                                                                                                                                                                                                                                 |
| --- | ----------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 1   | Protocol          | `crates/cdp-client`: unit tests on the scripted fake server (`testing` feature), `recorded.rs` (a recorded Node session), `discover_open_socket.rs`, `real_node.rs` `debug_a_two_line_script_on_real_node`.                                                                                                                              |
| 2   | Breakpoints       | core `integration/debug.rs`: `real_node_a_ts_breakpoint_hits_with_a_condition_and_a_log_point_prints`, `real_node_a_js_breakpoint_by_url_is_verified_when_its_script_loads`, `breakpoints_work_without_a_session_and_survive_a_reopen`; `e2e/ui/debug.spec.ts` gutter tests (fake backend).                                              |
| 3   | Stepping          | `real_node_steps_resumes_pauses_and_stop_kills_the_whole_tree`; `debug.spec.ts` "Shift+F9 debugs…", "Resume ends…", "Stop ends…" (fake) and `real Node: a breakpoint hits, variables show values, Stop leaves no process` (real Node: breakpoint, Step Over, Stop).                                                                      |
| 4   | Debug window      | `real_node_variables_expand_lazily_and_evaluate_uses_the_chosen_frame`, `frames_have_scopes_and_variables_come_in_pages_of_100`, `evaluate_and_watches_report_errors_as_text`; `debug.spec.ts` Debug tool window tests (fake) and the real-Node spec above (variables read from the real program).                                       |
| 5   | Tests from gutter | `debug.spec.ts` "debugging a test from the gutter" (fake), `real Vitest: breakpoints in the test and in the code under test hit` (real Vitest, source-mapped stop in `src/math.ts`).                                                                                                                                                     |
| 6   | Safety, cleanup   | `closing_the_project_ends_a_paused_session_first`, `stop_while_paused_ends_the_session_and_leaves_nothing`, `real_node_close_project_while_paused_leaves_no_process`, `real_node_a_program_that_ends_by_itself_ends_the_session`; the `real Node:` UI tests list processes after Stop, after the program ends and after `close_project`. |
| 7   | Tests             | The above: client against a fake CDP server, real Node tests (core and `cdp-client`), UI tests with `--fake-debug`, and the real-Node UI spec (`FERRULE_E2E_REAL_RUNS=1`).                                                                                                                                                               |

- **Nothing left running** (listed, not assumed): `ferrule-perf --only debug`
  on the release app, window closed with a session paused: no `--inspect-brk`
  process 2 s later in three of three runs (`perf/RESULTS.md`, 2026-12-03).
  After Stop, after the program ends and after `close_project` the real-Node UI
  spec lists the processes whose command line mentions the project folder and
  expects none (to be run by Jim; PowerShell listing on Windows never run).
  **Not covered by any Playwright test:** closing the window while a session
  runs (the harness drives the headless server, which has no window); the perf
  run above is the only check of that path, and it is Linux/X11 only.
- **Unverified: the line check after Step Over in the real-Node UI spec**
  (commit `3a13a89`, 2026-12-07). The test
  `real Node: a breakpoint hits, variables show values, Stop leaves no process`
  expected `return doubled;` while the line it read kept its indentation, so it
  could not match; the helper `stoppedOn` now trims. The fix has not been run
  and is not counted as passing. CI does not run the real-Node UI spec yet;
  PR #83 adds that.
- **Idle CPU and memory with a paused session** (measured, `perf/RESULTS.md`,
  2026-12-03, Xvfb): ~730 MiB and ~26 % with no session, ~710 to 756 MiB and
  ~25 to 27 % paused. The paused session adds no measurable cost; the budgets
  (250 MB, 5 %) are **missed, not met**, with or without a session. These
  numbers are by John, one machine, not yet re-measured by Jim (who replaces
  them). They count the whole process tree: the Ferrule process, WebKit's
  processes, the language server and, when paused, the Node debuggee.
- **CI on macOS and Windows: open.** No run of the M5b code exists on either
  platform; nothing is claimed. Open there: the Windows path-case rules of
  `file://` URLs against real Node (M5b-4), the process listing in the
  real-Node spec on Windows, and the macOS debug keys.
- `du -sh target` after the release build: 20 GB (18 GB before it).

**Open item (found in M5b-11): idle CPU and memory grew since M2b.** The same
tool measured 308 MiB and 21.3 % on 2026-11-04 and ~730 MiB and ~26 % on
2026-12-03 with no debug session. The likeliest cause is the language server
now running on the 1000-file project; not measured (no run without the server,
no per-process breakdown). Needs `ferrule-perf` runs with the server off and a
per-process PSS list before anything is optimized.

## M6: UI design (Part 1 in progress; Part 2 not approved)

Spec: [M6-DESIGN.md](M6-DESIGN.md). The maintainer said M6 may start in
parallel with M5b; Part 2 only after "continue with M6 part 2". Features
still in flight (M5b) are built functionally and migrated later.

**Done when** (from the spec):

1. **Tokens.** All colors and sizes are CSS custom properties in
   `src/styles/tokens.css` (dark values from the spec, a light theme with the
   same structure and WCAG AA contrast); a 4px spacing scale, radii, shadows;
   Inter and a permissive monospace bundled locally with their licenses. No
   hardcoded colors or sizes in components.
2. **Primitives.** Shared button, icon button, tab, tree row, list row,
   popup/menu, tooltip, panel header, status bar item, input and dialog
   (title, content, OK/Cancel/Apply, focus trap, Esc/Enter).
3. **Layout.** Dark frame with rounded panels and gaps; left and bottom tool
   window stripes; minimum window size enforced; no clipped text at the left
   window edge.
4. **Resizable workspace** (every panel, nothing fixed-size):
   - Drag handles with a hit area of at least 6 px, a visible hover/active
     state, and the right cursor, between: the project tree and the editor;
     the editor area and the bottom tool window (Terminal, Problems, Git log,
     Find results, and later Run/Debug/Tests); the editor area and any right
     tool window; and between split editor groups.
   - Every panel has sensible min and max sizes, and the editor area always
     keeps a minimum width/height. Double-clicking a handle resets that panel to
     its default size.
   - A tool window can be collapsed and restored from its stripe icon or
     shortcut (Alt+1, Alt+F12, Alt+6, Alt+9...) and remembers its last size.
   - Sizes and collapsed state are persisted (per window, and per project where
     it makes sense) and restored on start.
   - Keyboard resizing for accessibility.
   - Everything inside re-fits while dragging: the terminal re-measures its
     columns and rows and resizes the PTY (throttled), the editor and
     CodeMirror re-measure, popups and dialogs are clamped to the window.
   - Dragging must stay smooth (no layout thrash; use CSS grid/flex and
     pointer capture) and must never lose terminal output or editor scroll
     position.
   - Playwright tests: drag each handle, min/max limits, double-click reset,
     collapse/restore, persistence after reload, terminal columns change after
     a drag, narrow and very wide windows.
5. **Top bar.** Main menu, project name with an initials badge, search and
   settings icons; nothing for features that do not exist.
6. **Project tree.** Root row with muted path, chevrons, folder and
   file-type icons (Lucide, ISC, inline SVG, 16px; our own file-type
   badges), indent guides, selected/hover states, greyed ignored entries,
   "library root" next to `node_modules`.
7. **Editor chrome.** Tabs with file icon, close on hover, modified dot,
   overflow handling, a real split icon; gutter with fold chevrons,
   current-line highlight, indent guides; inspection widget with LSP error and
   warning counts; scrollbar diagnostic markers.
8. **Status bar.** Breadcrumbs on the left (replacing the breadcrumb bar);
   line:col, line separator, encoding, indent and TypeScript server state on
   the right.
9. **Empty editor.** Centered hint list with the real shortcuts.
10. **Menus.** File, Edit, View, Navigate, Code, Refactor, Run, Tools, Git,
    Window, Help with submenus, separators, shortcuts and mnemonics; only real
    actions enabled, others hidden or disabled with a clear label.
11. **Popups.** All popups and panels (Search Everywhere, Go to,
    Find/Replace, hover and diagnostics, completion, signature help, rename,
    usages, Alt+Enter, chooser, reload bar, M4 terminal and Git panels) use
    the shared style.
12. **Theme switch.** System / dark / light.
13. **Performance (Part 3).** Typing latency re-measured after the redesign
    (on a real display if possible), profiled, the biggest costs fixed, and
    `perf/RESULTS.md` updated with before/after.
14. **Verification.** Playwright screenshots of every key screen in dark and
    light (Chromium against the headless backend), compared against the
    references outside the repo (`~/Desktop/design-refs/`, never copied in),
    differences listed and fixed; a Playwright check that fails on clipped or
    overflowing text; Ferrule's own screenshots in `docs/media/`.
15. **Legal.** No JetBrains/WebStorm/IntelliJ/"Islands" names, logos, icons,
    assets or reference color values; every new license recorded in
    `THIRD_PARTY_LICENSES.md`. All checks pass with zero warnings.

Part 2 (settings dialog, notification toasts, welcome screen) is planned in
the spec and gets its own done-when when it starts.

### M6 plan (Part 1)

**Branching.** M6 work lives on the long-lived branch `m6` (from `m5a`).
Every M6 PR targets `m6`, not `m5a`; `m6` is merged as one piece when the
maintainer approves the result. M5b PRs keep targeting `m5a`; `m6` takes
`m5a` in with merges, never rebases, so the M6 history stays stable.

**Slices, in order** (each is one task and one PR; "needs" are hard
dependencies):

| Slice | Task    | Content                                                                                                                                          | Needs      |
| ----- | ------- | ------------------------------------------------------------------------------------------------------------------------------------------------ | ---------- |
| M6-1  | MUD-T01 | This plan, `tokens.css` (dark and light), bundled fonts, shared primitives with unit tests, a primitives gallery (`?primitives`) to look at them | nothing    |
| M6-2  | MUD-T02 | Icon system: Lucide UI icons, file-type icons with the license procedure and an allowlist test, our own icons in `src/ui/ferrule/`               | M6-1       |
| M6-3  | MUD-T03 | Islands shell: frame, rounded panels, tool window stripes, resizable and persisted workspace, minimum window size                                | M6-1       |
| M6-4  | MUD-T04 | Top bar, main menu (real actions only), status bar with breadcrumbs                                                                              | M6-2, M6-3 |
| M6-5  | MUD-T05 | Project tree and editor chrome (tabs, gutter, inspection widget, empty state)                                                                    | M6-2, M6-3 |
| M6-6  | MUD-T06 | Migrate all popups and panels to the shared style, theme switch (system / dark / light)                                                          | M6-4, M6-5 |
| M6-7  | MUD-T07 | Visual verification in dark and light, clipped-text check, typing latency re-measure (Part 3)                                                    | M6-6       |

**What is verified, and how.**

| What                            | How                                                                                                                            |
| ------------------------------- | ------------------------------------------------------------------------------------------------------------------------------ |
| Token values and theme parity   | Unit test parses `tokens.css`: dark values equal the spec, both light blocks equal each other, same variable set               |
| Contrast (WCAG AA)              | Unit test: text and muted text on panel, editor, line, popup and frame backgrounds, links and states, in dark and light        |
| No hardcoded colors or sizes    | Unit test scans the primitives' CSS and TypeScript for hex and `rgb()` colors, `px` sizes and inline styles                    |
| Primitive behavior and keyboard | One unit test file per primitive group (happy-dom): roles, aria state, click, Enter, Space, Esc, arrows, focus trap, mnemonics |
| Fonts load offline              | Files are bundled under `src/assets/fonts/`; CSP stays `default-src 'self'`; the gallery run in Chromium reports them loaded   |
| Looks right in both themes      | Screenshots of the gallery (M6-1) and of every key screen (M6-7) in dark and light, opened and compared with the written spec  |
| Resizing, persistence           | Playwright drag, limits, reset, collapse, reload (M6-3)                                                                        |
| Icon licenses                   | A test fails on an icon file that is not allowlisted, lacks its header, or has no `THIRD_PARTY_LICENSES.md` entry (M6-2)       |
| Typing latency                  | `perf/` harness before and after, on a real display if available (M6-7)                                                        |

**Risks.**

- **Reference screenshots are not in the repo or visible to the agents.** The
  written spec and the token values are the source of truth; any detail
  that only a screenshot answers is asked of the maintainer (through the
  lead) and recorded in the spec once answered.
- **Migrating while M5b still changes screens** (Run window, gutter, Debug
  window). Primitives use their own `ui-*` class names and `--ui-*`
  variables, so they coexist with `--fr-*` until M6-6; M5b UI work keeps
  using `--fr-*` and is migrated in M6-6.
- **Paint cost.** Typing latency was 37 to 53 ms on Xvfb before M6. Shadows
  and translucent layers over the editor are kept off the editor's own
  surface; M6-7 profiles before and after.
- **Fonts.** Latin subsets only (smaller files); Inter 400/500/600/700 and
  JetBrains Mono 400/700. A file that needs other scripts falls back to the
  system font. JetBrains Mono's ligatures are on by default; M6-5 decides
  whether the editor turns them off.
- **Icon licenses** (M6-2): the procedure in the spec is mandatory; where a
  path's license is unclear we draw our own.
- **Theme switch** (M6-6): `data-theme` on `<html>` is already honored by
  `tokens.css`; the old `--fr-*` light theme follows only the OS until
  migrated, so a forced theme is checked screen by screen in M6-6.

### M6-3 follow-ups (open, found in the review of #31)

- **Layout state is in `localStorage`, on purpose.** Sizes, collapsed windows
  and the split ratio are view state, so the webview keeps them (key
  `ferrule.layout.v1.<window>`). They are not per project, and the dev server
  (`localhost`) and the Tauri origin have separate stores. Settings move to
  Rust in P4P-T04 (SET-1); the layout state moves with them then.
- **No teardown.** `IslandsLayout` never removes its capture `keydown`
  listener, `ResizeObserver` or the `MutationObserver` it makes per tool
  window, and `current` (`currentLayout()`) is a module global. Fine for one
  window; a second `Workbench` (tests, a second window) needs a `destroy()`.
- **`:has()` carries the show/hide logic** of regions and handles. It works on
  current WebView2 and WKWebView; the oldest webkit2gtk we support on Linux
  has not been checked, and there is no fallback.
- **`currentLayout()` exists for the tests.** The right-dock e2e imports
  `/src/layout/index.ts` through the Vite dev server, so it runs against
  `bun tauri dev`/the dev server only, not a built bundle. A real second tool
  window (the Debug window) replaces it when it lands.
- **A cancelled drag writes the start size back as an explicit size** (not
  in storage; in memory until the next save), so a panel that was at its
  default no longer follows a changed default. Harmless today.
- **Test gaps:** `browserStorage()` when storage throws; the layout is not
  exercised with two `Workbench` instances.
- **The editor minimum ignores a split editor (open).** `EDITOR_MIN.width` is
  240 (`src/layout/model.ts`), and the right panel's maximum is "available
  minus the left panel minus `EDITOR_MIN`". With the editor split into two
  groups (minimum 160 each, `--isl-group-min`) the right panel can be dragged,
  or sent to its maximum with End, until the editor is 240 wide: narrower than
  the two groups, which then overflow and the first one cannot grow. The
  minimum should be two group minimums plus the handle while the editor is
  split. `e2e/ui/layout.spec.ts` ("the right and the group handles resize...")
  avoids the state by restoring the right panel before it splits; it does not
  cover this case.

### M6-5 follow-ups (from the review of MUD-T05)

Small, none blocks M6. The welcome hint wording is Jim's (after #42 and #43 land).

- **`isLibraryRoot` is a rule in TypeScript.** Which folder is a library root
  (`node_modules` at the top) belongs in Rust (CLAUDE.md: no logic in the
  frontend); `DirEntry` should carry it, as it carries `ignored`.
- **SVG icons are parsed for every row and tab.** `fileIcon` and `uiIcon`
  parse their markup each time; a cache of templates cloned with `cloneNode`
  would cut the work while scrolling a long tree.
- **No `aria-setsize` / `aria-posinset` on tree rows**, so a screen reader
  cannot say "3 of 40" for a virtualized list. Needs the sibling counts from
  the flat rows.
- **Test gaps:** there are no unit tests for the DOM of `renderTabBar` or
  `TreeView` (only the models and the e2e); the inspection widget's
  "redraw only when something changed" is not asserted; the light theme and
  the AA contrast of the greyed rows are not measured by a test.
- The tree and the tab strip are keyboard-complete for the arrows, Home, End,
  Enter and Space; type-ahead (typing a name to jump to it) is not done.

### M6-4 follow-ups (from the review of MUD-T04)

Small, none blocks M6. The dead legacy CSS is MUD-T06.

- Derive the menu's enablement (`NEEDS_EDITOR`, `CHANGES_TEXT` in
  `src/menu/model.ts`) and the guards of `Workbench.runAction` from one table,
  so adding an action cannot make them disagree. Today a comment points at it.
- `renderLabel` in `menu-bar.ts` is a copy of the private one in the menu
  primitive; export that one.
- The file name in the breadcrumbs should shrink last (it shrinks like the
  other segments now), and a cut segment should have a `title` with its full
  text.
- The Edit menu has no Cut, Copy, Paste or Select All: CodeMirror handles the
  keys, and menu entries need clipboard actions in the keymap first.
- `updateBreadcrumbs()` rebuilds the breadcrumbs and the file facts on every
  chrome update; skip it when nothing changed.
- `TopBar.dispose()` and `MenuBar.dispose()` are never called: the workbench
  has no teardown (it lives as long as the window). Call them when it gets one.
- Alt alone (press and release) does not focus the menu bar; F10 does.

### M6-4b: line separator in the status bar (MUD-T08)

Done: `OpenedDocument.lineSeparator` (`lf`, `crLf`, `cr`) comes from the
buffer's line ending, and the status bar shows it between line:col and the
encoding. Tests written, not run (CI frozen until 2026-12-07).

Open, small:

- **`cr` is never produced.** The buffer converts a lone `\r` and writes the
  detected `\n` or `\r\n` back, so a file of lone `\r` shows `LF`, which is what
  a save writes. Showing `CR` needs the buffer (`crates/buffer`) to keep it.
- **The item shows the separator as it was when the document opened.** An
  EditorConfig `end_of_line` takes effect on save and an external reload can
  change the file's style; neither refreshes the item until the file is
  opened again. The fix is to return the separator with the save result and
  the reload update.
- A click on the item (to change the separator) is not offered: nothing in
  Rust converts a document's separator yet.

## After M5 (feature scope phases 3 and 4)

- Commit graph: lanes, labels, branch and author filters and paging are done (P3R-T06). Open: the perf run and all new tests have not been run; date order can show a lane left open when commit dates run backwards; deep pages without a commit-graph file cost about 300 ms at 100 000 commits.
- Git stash: push (message, untracked), list, files, diff, apply, pop and drop
  are done in `crates/git`, `core` and the Commit window (P3R-T05). Known gaps:
  no partial stash (selected files), `--keep-index` or branch-from-stash; the
  stash list is read whole (not paged); the section's list has a fixed height of
  150 px (set in the view, since styles belong to M6); after apply or pop open
  editors reload through the usual file watcher path. Open: macOS and Windows
  runs, conflicts shown inline after a pop (the Commit window lists them).
- Bookmarks: model, storage, following every edit path, re-anchoring after
  external changes, mnemonics and next/previous are done (`crates/project`,
  `core`, P3R-T09). The UI is done (P3R-T19): gutter column, F11 (F3 on Mac),
  Ctrl+F11 with a digit, Ctrl+digit to jump, F2 / Shift+F2 for next and
  previous, the Bookmarks window (Alt+2, Cmd+2 on Mac) with description editing
  and delete, and Find Action entries. Open from T19: the tests are written, not
  run; a bookmark list popup (Shift+F11 in IntelliJ) is not done; the window has
  no stripe icon (none of the allowed icons fits); `F2` and `Shift+F2` are taken
  for next/previous bookmark, so nothing else can use them. Known gaps: re-anchoring needs the line's text to be
  distinctive (a blank line, or text repeated nearby, can be matched to the
  wrong line, and a blank line is never marked stale); a closed file rewritten by
  Replace in Files keeps the old remembered text until it is opened; two Ferrule
  windows on one project would overwrite each other's file. Open: macOS and
  Windows runs.
- Git fetch, pull and push: done in `crates/git` and `core` (P3R-T04), on an
  explicit command only, with typed events and cancel. The status bar UI
  (Fetch, Pull, Push, counts, progress, Cancel, errors, push dialog with the
  commits to be pushed) is done (P3R-T16). Open from T16: Git menu entries and
  keymap actions (the action list is in `ferrule-settings`), a choice of pull
  mode (it merges), choosing the remote for a first push (it is `origin`, else
  the only one), no styling beyond the status-bar look (M6), the Playwright test
  `e2e/ui/remote.spec.ts` was written but not run by the author. Known gaps: no timeout (the user cancels), a pull cancelled
  half-way leaves the repository as git does, credentials only through the
  user's helper or ssh agent (no password dialog by design), a user-set
  `GIT_SSH_COMMAND` is respected as is (it may then prompt). Open: macOS/Windows
  runs (the cancel test uses a `sh` hook), a real-network check, force with
  lease, autostash, tags.
- TODO/FIXME: index, settings, paged `todo_list` and `todo-changed-event` are
  done (`crates/indexer`, `core`, P3R-T08). The TODO tool window (`src/todo/`),
  the `todo_list` Tauri command and the editor highlight are done (P3R-T18):
  grouped by file, virtualized, scope (project, open files, current file) and
  pattern filters, double click or Enter opens the line, the list reloads on
  `todo-changed-event` (saved edits) and, for the two open-file scopes, on
  edits of unsaved text. Known gaps of the window: no keyboard shortcut or
  menu entry yet (a `toggleTodo` key action is generated from Rust, so it
  needs `crates/ipc` and the menu model; the stripe button opens it), the
  scope and pattern choices are not remembered across starts, the pattern
  filter lists only patterns that have a marker, and the highlight marks the
  tag only, not the rest of the comment. Tests written, not run by the author:
  `e2e/ui/todo.spec.ts`. Known gaps of the index: markers come from highlight spans of class
  Comment, so a comment the highlighter splits around an inner token is merged
  only when the spans touch, and a language whose highlight query lacks a
  comment capture finds nothing; Markdown files (code fences included) are
  skipped on purpose; changing the patterns recomputes every file while holding
  the index write lock, so searches wait for it; settings are read on each
  `todo_list` call, not watched. Open: macOS/Windows runs.
- HTTP client (`.http` files: parser done in `crates/http-client`, P3R-T01; highlighting, variable
  completion, go to definition and diagnostics done, P3R-T11;
  sending requests in core, P3R-T10; the client UI, P3R-T12: run icons, Ctrl+Enter, Response
  window, environment picker, history of the last 10 responses per file, copy and save).
  Open from T12: the tests are written, not run (Jim runs them); the Response window has no
  stripe icon (no allowed icon fits), no request timeout or redirect setting in the UI, a
  response body that went to a file shows only its first 4 MiB, history is kept in memory
  only, and the `.rest` extension is untested in the UI. Not started: npm dependency panel.
- Local history: store, snapshots on save/reload/refactor/rollback/manual,
  retention and restore as one undo step are done (`crates/local-history`,
  `core`, P3R-T07). The session methods `local_history_*` are not registered
  as Tauri commands yet and there is no UI; both belong to the UI task. Open:
  a diff between revisions, deleting single revisions, a retention setting
  UI, macOS/Windows runs. To look at later (no change now): a snapshot takes
  about 31 ms on the Windows CI runner (1,600 snapshots in 50 s; file write,
  flush and rename), which is slow; measure where the time goes before
  changing the store.
- npm dependency model: package manager detection, workspaces, per-package
  scripts and dependencies with installed versions, refresh and
  `packages-changed-event` are done (`crates/project`, `core`, P3R-T02).
  `package_model` is not a Tauri command yet and there is no panel, so the
  types are not in the generated bindings; both belong to the UI task. Known
  gaps: lock files are not parsed (the installed version comes from
  `node_modules`, so a project that is not installed shows none); the model is
  rebuilt only from watcher batches, which skip git-ignored files; `catalog:`
  and `overrides` are not resolved; nothing is ever installed or updated.
- HTTP client (`.http` files: parser done in `crates/http-client`, P3R-T01; highlighting, variable
  completion, go to definition and diagnostics done, P3R-T11;
  sending requests and the request UI are not started), npm dependency panel, TODO,
  and `overrides` are not resolved.
- npm commands: install, add, remove, update and outdated through the detected
  manager are done in `core` (`Session::package_command`, `package_outdated`,
  `cancel_package_outdated`; `crates/project` plans the arguments and parses
  `outdated`; P3R-T13). They are not Tauri commands yet and there is no UI, so
  `PackageOperation` and `OutdatedReport` are not in the generated bindings
  (`RunFinished.failure` is). Known gaps: the `outdated` table of Bun is
  parsed from the format of its documentation and tests, not checked against a
  real registry (the sandbox is offline; only the "nothing to look up" and
  "no lock file" answers of Bun 1.4 were run); Yarn 2+ has no `outdated`
  (reported as unsupported); a failure's reason (`failure`) is read from the
  last screen of the run, so a message that scrolled away is not seen and the
  reason is then just the exit code; a package command is not re-runnable from
  its tab (start it again from the dependencies); the frontend must call
  `disk_changed`/`reload_document` for an open `package.json` as it does for
  any watcher change (tested in core); `catalog:` and `overrides` still are
  not resolved; Windows has run none of this yet (npm and Yarn shims go
  through `cmd.exe`, which refuses scoped names with `^`, `%`, `&` and the
  like).
- Dependencies tool window (P3R-T14): packages and workspaces, dependencies by
  section with declared and installed versions, outdated badges after an
  explicit check (with the trust question), install, add, remove and update
  as runs (output in the Run window), scripts with run buttons that reuse or
  create run configurations, all lists virtualized and keyboard operable
  (`src/npm`, `e2e/ui/npm.spec.ts`). The package commands and
  `PackagesChangedEvent` are registered in `src-tauri` (own block). The
  Playwright backend runs with fake runs, which only print a command, so the
  spec checks the command a button started and lets `e2e/fake-bin` (a fake
  `bun` for Linux, macOS and Windows) change `package.json` as the manager
  would; only the outdated check really starts it (`bun` found on the
  backend's `PATH`). The gutter run icons on the scripts of an open
  `package.json` come from `package_script_marks` (core, reads the buffer with
  the JSON grammar; the finder is in `ferrule-lang-js`). Not done: no shortcut and no
  Search Everywhere entry for the window (that needs `KeyAction` variants in
  settings); the window hides when a command starts, because the Run window
  takes the bottom space; macOS and Windows runs.
- HTTP client (`.http` files), local history, TODO,
  sending requests done in the same crate and in `core`, P3R-T10. The executor
  has no IPC commands yet: `http_run`, `http_cancel`, `http_environments` and
  `http_discard` exist on `Session` but are not registered in `src-tauri`, and
  `HttpFinishedEvent` is not in `collect_events!`; both belong to P3R-T12, which
  owns the IPC surface. Open: the editor UI and response panel, dynamic variables beyond
  `$timestamp`, cookies, proxy settings, saving a binary body, macOS/Windows
  runs of the TLS tests), npm dependency panel, local history, TODO,
  bookmarks, problems view
- Git merge conflicts: model and resolution in `crates/git` plus core and IPC
  types done (P3R-T03); Tauri commands and the three-pane resolver done
  (P3R-T15: Commit window and tree markers, per-conflict accept ours/theirs/
  both, editable result, Alt+Up/Down navigation, explicit "Mark resolved and stage",
  open buffers reloaded through the existing Rust reload). Open: the T03 tests
  and the T15 Playwright spec (`e2e/ui/conflict.spec.ts`) were only compiled
  and linted by their author and are run by the tester (CI is paused until
  2026-12-07); the resolver is a modal dialog and does not show the base text
  of diff3 conflicts; a plain context of three lines is shown between
  conflicts, not the whole file; a file that still has conflicts after
  Resolve (another process changed it) is read again only by reopening the
  resolver; `conflict-marker-size` other than 7 is treated as malformed.
- React/Next/Vue/Angular/Svelte/Tailwind support
- Settings UI, keymap editor, themes
- WASM plugin API (`wit/`, `plugin-host`)
- Auto-update, i18n, accessibility review

- Local history UI (P3R-T17): Show History for the active file or the project,
  diff with current/previous, Revert as one undo step, Put Label. Open: entry
  from the tree for a folder (M6 tree chrome), labelling an existing revision
  (a label is a new manual snapshot), the Playwright test
  `e2e/ui/history.spec.ts` was written but not run by the author. The History
  window lists once when it opens, so opening it within milliseconds of a save
  (the snapshot is queued for the history worker) can show one revision fewer;
  the spec waits for the stored revisions instead.
