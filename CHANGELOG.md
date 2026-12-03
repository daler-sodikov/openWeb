# Changelog

All notable changes to this project are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project uses
[Semantic Versioning](https://semver.org/).

## [Unreleased]

### Added (M6-4b: line separator in the status bar)

Tests written, not run: CI and local runs are frozen until 7 December 2026.

- `OpenedDocument` has a `lineSeparator` (`lf`, `crLf`, `cr`, a new `LineSeparator`
  enum in `ferrule-ipc`; the TypeScript type is generated, not hand-written).
  Rust decides it: `crLf` if the file has strictly more `\r\n` than lone `\n`,
  otherwise `lf` (a tie is `lf`), the same rule a save writes back with. A lone
  `\r` is converted by the buffer, so `cr` is not produced yet.
- The status bar shows it between line:col and the encoding (`LF`, `CRLF`) and
  hides it with no file open.
- Core test: LF, CRLF, two mixed files, a tie, no line break, lone `\r`, and the
  separator after a save with `end_of_line = lf`. Playwright test:
  `e2e/ui/line-separator.spec.ts`.

### Changed (M6-6: popups and theme switch)

- Search, navigation, find and replace, rename, usages, code actions, chooser,
  hover, diagnostics, completion and signature help use the shared theme colors
  and sizing tokens. The reload bar, terminal, Git and run/test panels use the
  same token palette; legacy popup and panel measurements are centralized in
  the UI tokens.
- View > Theme offers System, Dark and Light. The selected preference persists
  in the webview, System follows the operating system, and forced themes update
  the editor and the rest of the workbench together.
- A style check now covers the legacy popup, editor tooltip, and tool panel
  styles alongside the shared primitives, rejecting hardcoded colors and pixel
  measurements.

### Added (M6-5: project tree and editor chrome)

Tests written, not run: CI and local runs are frozen until 7 December 2026.

- Project tree: a root row with the project name and its path (muted), chevron
  icons, file-type and folder icons, indent guides, greyed ignored entries and
  a "library root" label on `node_modules`. Still virtualized (rows are placed
  by index; the root row is part of the same list).
- Tabs (`src/tabs/`): file icon, a close button that shows on hover, a dot for
  a modified document (the X replaces it on hover), a scrolling strip with an
  "all tabs" menu when the tabs do not fit, and a split button with a real
  icon. The test ids the end-to-end tests read (`tab`, `tab-close`,
  `tab-dirty`, `split-right`) are unchanged.
- Editor: fold chevrons in the gutter, a current-line highlight from the
  tokens, indent guides, an inspection widget at the top right with the error
  and warning counts of the language server, and diagnostic markers along the
  scrollbar. Counting and placing only; the diagnostics are Rust's.
- Empty editor: a centered hint list (Search Everywhere, Go to File, Recent
  Files, Find in Files, Find Action) with the real shortcuts from the keymap,
  right-aligned; an action without a binding is not listed.
- Unit tests for the tree model, the tab model, the chrome model and the hint
  list; Playwright tests in `e2e/ui/chrome.spec.ts`.

### Added (M6-4: top bar, main menu and status bar with breadcrumbs)

- The top bar (`src/topbar/`) shows the product name, the main menu, the open
  project (a small badge with its initials in a color taken from its name, and
  its name), the run toolbar and a Search Everywhere icon that names the real
  shortcut. The old "Open Folder…" button is now File > Open Folder…. There is
  no settings icon: no settings action exists yet, and a button that does
  nothing is not shown.
- The main menu (`src/menu/`): File, Edit, View, Navigate, Code, Refactor, Run,
  Tools, Git, Window and Help, with submenus, separators, right-aligned
  shortcuts and mnemonics (Alt+letter opens a menu on Linux and Windows; Left
  and Right move between menus; hovering another title switches while one is
  open). Every item runs a real action, and its shortcut text comes from the
  keymap the backend serves, so a changed binding shows up in the menu. An item
  whose action cannot run now (no folder, no open file, a read-only library
  file) is disabled; actions that are not built yet (the Debug window, Extract
  refactorings) have no item.
- The status bar (`src/statusbar/`) now holds the breadcrumbs on the left
  (project, folders, file, then the scopes around the caret; the scopes move the
  caret, the path is text). They replace the separate bar under each editor,
  which is removed. On the right: line:col, encoding, indentation (from
  EditorConfig or detected) and the TypeScript server state, next to the
  existing language, saved or modified, problem counts and Git branch.
- Keyboard (from review): Alt+letter no longer opens a menu while a popup or a
  dialog is open; Home and End jump to the first and last menu; F10 (Linux and
  Windows) puts the keyboard on the bar and Escape gives it back; Run > Stop is
  disabled while nothing runs. Tests written, not run (CI is frozen until
  7 December 2026).
- The line separator is shown too (LF or CRLF, between line:col and the
  encoding): Rust reports it with the opened document (M6-4b, above), so the
  view guesses nothing.
- Demo: run `bun tauri dev` and open a folder. You see the menu bar at the top;
  press Alt+F (Linux and Windows) or click File and read each shortcut; open a
  `.tsx` file, put the caret inside a component and read the path and scopes at
  the bottom left, the position, UTF-8 and indentation on the right.

### Added (M6-3: islands shell and resizable workspace)

- The window is now a dark frame with rounded panels and 6px gaps (`src/layout/`,
  `src/styles/layout.css`). A stripe at the left edge has one button per tool
  window (Project, Problems, Terminal, Commit, Git Log) and a bottom stripe has
  Run. A button collapses an open window and restores a collapsed one; Alt+1
  (Cmd+1 on macOS) does the same for Project, the other windows keep their
  shortcuts. The stripe buttons show icons (folder tree, alert, terminal,
  check, branch, play) from the icon set of M6-2; their name is the label.
  Alt+1 does nothing while a text field (a popup's search box, the run
  chooser) has the keyboard.
- Every panel is resizable: drag handles (the 6px gaps) between the tree and the
  editor, the editor and the bottom tool window, the editor and a right tool
  window, and between split editor groups. Handles show a hover and drag
  state and the right cursor, have min and max sizes (the editor area keeps at
  least 240 x 120 px), reset on double click and move with the arrow keys
  (Shift for bigger steps, Home and End for the limits). Escape during a drag,
  or a pointer the system cancels, puts the panel back to the size it had when
  the drag began and stores nothing. A handle's reported value (`aria-valuenow`,
  min and max) follows every drag, key press and reset, the editor groups' handle
  included.
- Sizes are remembered per tool window and per window, and the collapsed state
  of Project is restored on start (browser `localStorage` key
  `ferrule.layout.v1.<window>`). Bottom windows are not reopened on start: a
  terminal or run would have to start a process.
- A generic registry (`IslandsLayout.register`) places any tool window on the
  left, right or bottom and gives it a stripe button, so the Debug window plugs
  in without layout changes.
- Fixed: the first letters of the toolbar and panel titles were cut off at the
  left window edge. The page scrolled sideways (`overflow: hidden` still allows
  programmatic scrolling); it now uses `overflow: clip`.
- Removed the fixed sizes: the 260px sidebar and the 220px/260px tool window
  heights. The smallest window (640 x 400) and the narrowest editor group (160)
  are written once in `layout.css`; a test compares the window minimum with
  `src-tauri/tauri.conf.json`.
- Demo: run `bun tauri dev`, open a folder, press Alt+6, then drag the gap above
  the Problems window up and down and the gap right of the tree left and right;
  double-click a gap to reset it, and reopen the app to see the sizes kept.

### Added (M6-2: icon system and license allowlist)

- UI icons from Lucide (`lucide-static` 1.77.0, ISC), inline SVG, 16px,
  `currentColor`: `uiIcon(name)` in `src/ui/icons/`. Only the icons that the
  code imports reach the bundle.
- File-type icons we drew ourselves (`src/ui/ferrule/`): JS, TS, JSX, TSX,
  JSON, Markdown, CSS, SCSS, LESS, HTML, Vue, Svelte, YAML, config, lock, env,
  folder (closed and open) and a default: `fileIcon(name, isDirectory)`. Their
  colors have a palette per theme and are tested at 3:1 against every panel,
  editor, popup, hover and selection color in dark and light, letters at 4.5:1.
- `src/ui/icons.allowlist.json` lists every icon; a test fails on an icon that
  is not listed, on a listed file without its license header, and on a
  missing `THIRD_PARTY_LICENSES.md` entry (and the check itself is tested
  against broken inputs).
- No icon from JetBrains' repositories is copied: the repository's license
  terms changed and are not an icon license (reasons and the pinned commit in
  `THIRD_PARTY_LICENSES.md`), so those paths are not clear enough.

### Security

- `url` 2.5.8 to 2.5.9 (and its dependency `form_urlencoded` 1.2.2 to 1.2.3),
  for RUSTSEC-2026-0592: stack overflow in `Url::origin()` on deeply nested
  `blob:` URLs. The advisory came out after our last green run and made
  `cargo deny` fail on every branch; this is the same change as on `m5a`
  (B-T20), applied to `m6`. Only `Cargo.lock` changes.

### Added (M6-1: design tokens, fonts and shared primitives)

- `src/styles/tokens.css`: the Ferrule design tokens as `--ui-*` custom
  properties: dark colors from the design spec, an equally complete light
  theme (WCAG AA text contrast, unit-tested for both), a 4px spacing scale,
  radii, shadows, control sizes and layers. The theme follows the OS;
  `data-theme="dark"` or `"light"` on `<html>` forces one.
- Bundled fonts (Latin subset, SIL OFL 1.1, licenses recorded): Inter for the
  UI and JetBrains Mono for code, loaded from our own origin.
- Shared UI primitives in `src/ui/primitives/`: button, icon button, input,
  tab, tree row, list row, menu (separators, shortcuts, mnemonics,
  submenus), tooltip, panel header, status bar item and dialog (focus trap,
  Esc, Enter), with keyboard behavior and unit tests. A test rejects
  hardcoded colors and pixel sizes in them.
- Demo: run `bun run dev`, open `http://localhost:1420/?primitives` (add
  `&theme=light` for the light theme) and you see every primitive in its
  states; Tab through the dialog to check the focus trap.
- The M6 plan (slices, branching, verification, risks) is in
  `docs/ROADMAP.md`. Existing screens are unchanged.

### Added (M5b-7: frames, variables, evaluate and watches)

- Commands `debug_select_frame` (returns the frame's scopes), `debug_variables`
  (children of a scope or variable, 100 at a time with the total, read lazily
  so a cyclic object is only as deep as it is expanded), `debug_evaluate`,
  `watches`, `add_watch` and `remove_watch`. The `Paused` event now carries
  the watch values, evaluated in the innermost frame at every stop.
- An error thrown by an evaluated expression or a watch comes back as text
  in the result, not as an IPC error; evaluations stop after 5 seconds.
- Values of a stop are released when the program runs again.
- Frames still show generated positions; mapping them through source maps
  comes with the breakpoint slice (M5b-6).

### Added (M5b-5: debug session lifecycle, groundwork for the debugger)

- Commands `start_debug`, `debug_resume`, `debug_step_over`,
  `debug_step_into`, `debug_step_out`, `debug_pause` and `stop_debug`, and a
  `debug-event` stream (`Started`, `Paused`, `Resumed`, `Ended`, each with a
  `seq` per session). `start_debug` follows the Run path: it asks for trust
  (showing `--inspect-brk=127.0.0.1:<port>`), then starts the run. A
  configuration that already has an inspector flag (`--inspect*` argument or
  `NODE_OPTIONS`) is refused, and only Node files can be debugged for now.
- Stop and closing the project end debug sessions first, also while the
  program is paused (a paused program is stopped, never resumed).
- Keymap actions Debug (Shift+F9), Resume (F9), Step Over (F8), Step Into
  (F7), Step Out (Shift+F8), Pause, Toggle Breakpoint (Ctrl+F8) and the
  Debug window (Alt+5); macOS variants in the IntelliJ-style macOS keymap.
- The debugger attaches to Node's inspector over the Chrome DevTools
  Protocol (the `ferrule-cdp-client` crate, now a dependency of
  `ferrule-core`): the program stops on its first line, Resume, the steps
  and Pause work, and stopping kills the program and the processes it
  started, also while it is paused. When the program ends by itself the
  session ends (its exit code is in the run tab, not yet in the event). If
  the debugger cannot attach, the session ends with the reason in the
  `Ended` event instead of waiting for a debugger forever.
- The headless test backend has `--fake-debug`.

### Added (M5b-2: CDP protocol subset)

- `ferrule-cdp-client` gains the typed subset of the Chrome DevTools
  Protocol the debugger needs: the `Debugger` and `Runtime` requests and
  the `paused`, `resumed`, `scriptParsed`, `breakpointResolved`,
  `consoleAPICalled` and `exceptionThrown` events (`protocol` module,
  `CdpClient::send`, `CdpEvent::typed`). Unknown fields and events are
  ignored. Tested against JSON recorded from real Node 24 and a real
  `node --inspect-brk` session (skipped when `node` is not installed). No
  debugger feature is visible yet.

### Fixed (M5b-2)

- `discover` no longer hangs against real Node: Node answers `/json/list`
  and keeps the socket open, so the reply is complete at its
  `Content-Length`, not at EOF.

### Added (M5b-3: debug session model, in `ferrule-run-debug`)

- The protocol-neutral debug session model: states and the commands each
  allows, stops with their call stack, scopes and variables (with cut
  previews and pages of 100), and the events a session sends.
- The breakpoint store: toggle, sorted by file and line, condition, log
  message and enabled flag, following edits to a document (insert or delete
  above, delete the line, multi-line edits), and a versioned stored form.
- Log points: `text {expr} text` becomes a condition that prints and never
  pauses; the text is escaped and unsafe expressions are printed as text.
- A scripted debug backend for tests without Node (feature `testing`).
  Nothing in the app uses these yet.

### Added (M5b-4: source maps and file URLs, groundwork for the debugger)

- `run-debug` decodes Source Map v3 files (including `sourceRoot` and inline
  `data:` URLs) in both directions: original position to generated for
  breakpoints, generated to original for frames; a blank line moves to the
  next mapped line. Malformed maps return an error and never panic.
- `file://` URL to path conversion for POSIX and Windows paths, with the
  per-OS case rules, tested on every OS.
- `fixtures/debug-app/`: a small TypeScript program with real `tsc` output
  and source map for the debugger tests. No user-visible change yet.

### Added (M5b-1: CDP client transport)

- New crate `ferrule-cdp-client`: finds Node's inspector (`/json/list` on
  127.0.0.1), connects over a WebSocket, correlates calls with answers,
  and delivers events and the end of the connection in order. Calls time
  out, everything is cancellable, a flooding debuggee is throttled, and any
  URL other than `ws://127.0.0.1:<port>` is refused. Tested against a
  scripted fake server; no debugger feature is visible yet.
- New dependency `tokio-tungstenite` (MIT, no TLS) for the WebSocket.

### Added (M5a: run configurations and test runner)

- Run configurations for Node files, npm scripts, Vitest, Jest and
  Playwright, stored in `.ferrule/run.json` and edited in the app; scripts
  and test frameworks in `package.json` are offered automatically, and npm
  scripts use the project's package manager (`packageManager` field, else
  the lockfile).
- Run (Shift+F10), Run Context (Ctrl+Shift+F10), Stop (Ctrl+F2), Rerun
  (Ctrl+F5), the configuration popup (Alt+Shift+F10) and the Run window
  (Alt+4); macOS bindings in the IntelliJ-style macOS keymap.
- Run window: a tab per run with its output in the terminal view
  (clickable `file:line:col`), exit code, duration, Stop and Rerun.
- Test runner: Vitest, Jest and Playwright results as a tree with status,
  durations, failure messages and clickable stack locations; Rerun Failed,
  run one test or file again, status filters, a summary.
- Gutter markers on `describe`/`it`/`test` blocks: click to run, last
  status shown.
- Nothing runs before the project is trusted: the first run shows the exact
  command and asks; the answer is kept in Ferrule's data folder, not in the
  project, and "Revoke Project Trust" (Go to Action) takes it back. Stopping, closing the project and quitting end the whole process
  tree.

### Fixed

- Terminal: a double click could leave nothing selected and copy could
  read the selection before it was made (selection calls overtook each
  other); copy now writes to the clipboard during the key press, which
  WebKit (the Linux and macOS app) requires.

### Added (M4a: terminal)

- Terminal tool window (Alt+F12, macOS Option+F12): shells in the project
  root (`terminal.shellPath` / `terminal.shellArgs` in `settings.json`,
  else `$SHELL`, `pwsh`, `powershell` or `%ComSpec%`); tabs (+ or
  Ctrl+Shift+T / Cmd+T, rename by double click, close); exit codes shown;
  colors, bold/italic/underline/inverse, cursor and wide characters drawn
  from Rust frames; resize, wheel scrollback, mouse selection, copy
  (Ctrl+Shift+C / Cmd+C) and paste (Ctrl+Shift+V / Cmd+V, bracketed when
  asked); every other key goes to the shell.
- `file:line:col`, `file(line,col)` and `file://` links: underlined on
  Ctrl/Cmd hover, Ctrl/Cmd+click opens the file at that position.
- Output batched into at most one frame per 16 ms with one frame in
  flight; closing a tab, switching projects or quitting ends the shell's
  process group (Unix) or Job Object (Windows).
- The PTY and VT emulator (portable-pty, alacritty_terminal) are behind the
  `native` feature (on by default); tools that do not need them build
  without it.

### Added (M4b: Git)

- Git through the user's `git`: status colors in the project tree, gutter
  markers against the index with Rollback (Ctrl+Alt+Z / Cmd+Alt+Z, one undo
  step), diff against HEAD side by side or unified with word highlights,
  commit window (Alt+0 / Cmd+0) with stage checkboxes, Amend and clear
  errors, Git log (Alt+9 / Cmd+9) for the branch or the current file,
  branches popup from the status bar (checkout, create, delete), blame in
  the gutter ("Annotate with Git Blame"). Status refreshes after file
  changes, saves, Git writes and window focus. No network or credentials.

### Fixed (M4)

- A popup opened while an Enter was being applied lost its focus to the
  editor.

### Fixed (readability, before M4)

- Dark theme: the completion list and its documentation panel used
  CodeMirror's light styles (light text on near-white), and the selection
  was pale lavender under light text. The editor now uses dark styles
  from CSS variables; completion rows are whole rows and stay inside the
  window.
- A selection on the caret's line was invisible (opaque active-line
  highlight).
- Text below WCAG AA (4.5:1) on selected list rows, greyed tree entries,
  breadcrumb separators, error icons on hovered rows and some light-theme
  syntax colors. A Playwright check now enforces 4.5:1 in both themes.

### Added (M3b: completion, refactoring, code actions)

- Completion popup: opened by typing a word, a trigger character the
  server lists (`.`, quotes, `/`, `@`, `<`) or Ctrl+Space; fuzzy-filtered
  and ranked in Rust; lazy detail
  loading (`completionItem/resolve`); snippet expansion with tab stops and
  `additionalTextEdits` (auto-import) as one undoable step.
- Parameter hints (Ctrl+P, macOS Cmd+P, and on typing `(` or `,`):
  signature popup with the active parameter highlighted.
- Find Usages (Alt+F7): references panel grouped by file; click to navigate.
- Rename (Shift+F6): preview dialog showing affected files and occurrence
  counts; open documents edited as one undo step, closed files rewritten
  atomically; files changed on disk since the preview are skipped.
- Code Actions (Alt+Enter): quick fixes and refactorings at the caret,
  including "Add missing import" and "Organize Imports".
- Reformat Code (Ctrl+Alt+L, macOS Cmd+Option+L) via the language server.
- Optimize Imports (Ctrl+Alt+O, the server's organize imports) and Sort
  Imports (Ctrl+Alt+Shift+O, in-process with `oxc`).
- Unused imports found in-process with `oxc` are shown faded right after
  an edit, without waiting for the language server.
- Typing-path timing spans (`FERRULE_TYPING_TRACE`) and a before/after
  measurement in `perf/RESULTS.md`.
- Read-only tabs for files outside the project (`lib.dom.d.ts`,
  `node_modules`): lock marker in the tab, typing disabled, hover and
  navigation still work.
- LSP infrastructure: token cancellation per feature, completion/refactoring
  and code action stores, `workspace/applyEdit` capture mode for server
  edits during commands, `FileEdits` with snapshot/preview/apply and skipped
  file tracking.

### Fixed (M3b)

- Completion ranking prefers exact label matches over fuzzy matches.
- A completion item whose resolve failed or was answered while the server
  was loading was cached unresolved, so accepting it lost its auto-import.

### Added (M3a: language server, diagnostics, hover, navigation)

- TypeScript/JavaScript intelligence through `typescript-language-server`,
  one per project, started when the first JS/TS file opens. Found in the
  project's `node_modules/.bin`, the user setting `typescript.serverPath`
  (`settings.json` in the app config directory), or `PATH`; a missing server
  or Node.js is shown in the status bar and the editor keeps working.
- `lsp-client`: JSON-RPC over stdio with request ids and cancellation
  (`$/cancelRequest`), initialize/shutdown, UTF-16 positions, restart with
  backoff after a crash, stderr to the log, debounced incremental
  `didChange` driven by the Rust buffer.
- Diagnostics as squiggles (error, warning, info, hint) with the message on
  hover; Problems tool window (Alt+6, macOS Cmd+6) grouped by file; error
  and warning counts in the status bar.
- Quick Documentation (Ctrl+Q, macOS F1) and documentation on mouse hover,
  rendered from Markdown and sanitized in Rust, with highlighted code.
- Go to Declaration (Ctrl/Cmd+B, Ctrl/Cmd+Click), Go to Type Declaration
  (Ctrl/Cmd+Shift+B) and Go to Implementation (Ctrl/Cmd+Alt+B), with a
  chooser for several targets.
- Server status in the status bar (starting, indexing, ready, restarting,
  error, not found) with details in the tooltip (server, TypeScript
  version, tsconfig files, workspace packages); "Restart TypeScript
  Server" action.
- Detection of `tsconfig`/`jsconfig` files and npm, Yarn, pnpm and Bun
  workspace packages.

### Fixed (M3a)

- Windows build: `tree-sitter-scss` passed a GCC-only flag to MSVC; the
  crate is vendored with the upstream fix (`third_party/tree-sitter-scss`).

### Added (M2b: editor polish)

- Split editors: "Split Right" opens the current file in a second group;
  the same file can be edited in both, kept in sync through one replica.
- Breadcrumbs under the editor (named scopes at the caret; click to jump).
- Code folding with gutter markers and Ctrl/Cmd+Minus/Plus (Shift for all);
  ranges come from tree-sitter in Rust.
- Bracket matching from the syntax tree, Move Caret to Matching Brace
  (Ctrl+Shift+M, macOS Cmd+Ctrl+M), auto-closing brackets and quotes.
- EditorConfig: indentation, tab width, trailing whitespace, final newline,
  line endings and UTF-8 BOM.
- `.gitignore`d entries and `node_modules` shown greyed in the tree.
- Highlighting for SCSS, LESS, YAML, Markdown, Vue and Svelte, and for
  embedded `<script>`/`<style>` blocks (HTML, Vue, Svelte) and fenced code
  in Markdown, via injections; golden tests per language.
- `ferrule <folder> [file]` opens a file at startup.
- `ferrule-perf`: external benchmark harness (Linux/X11) for startup, ready
  time, memory, idle CPU, typing latency and quit time; results in
  `perf/RESULTS.md`.

### Fixed (M2b)

- Capitalized function names (React components) were colored as types.
- CSS custom properties (`--gap`) were plain text; SCSS/LESS variables are
  colored too.

### Added (M2: search and navigation)

- Search Everywhere (double Shift) with All / Files / Symbols / Actions tabs;
  Go to File, Go to Symbol and Find Action open it on their tab.
- Go to Line, Recent Files (persisted per project).
- Find in Files and Replace in Files: plain or regex, match case, whole
  word, replacement preview with `$1` expansion; unsaved buffers are
  searched; Replace All edits open documents through the normal (undoable)
  edit path and rewrites other files atomically, keeping line endings.
- `ferrule-indexer`: `.gitignore`-aware project index (always skipping
  `.git` and `node_modules`), TS/JS symbols from the grammars' tags
  queries, on-disk cache keyed by mtime and size, incremental updates.
- `ferrule-search`: IntelliJ-style fuzzy matcher and text search/replace.
- File watching (`notify`): the tree follows created/deleted files,
  unmodified tabs reload, modified tabs offer Reload / Keep my changes.
- Typed backend events (`fs-changed`, `index-status`); the headless test
  backend serves them through a long-poll endpoint.
- Enter is computed in Rust with language-aware indentation (brackets,
  markup tags, `{|}` splitting); Tab inserts the file's detected indent unit.

### Changed (M2)

- Enter and the surrounding typing undo as one step.
- The modified marker compares the text with the last saved text, so
  undoing back to it clears the marker.
- IPC protocol version 3. `deny.toml` allows ISC (for `inotify`).
- Breadcrumbs, folding, split editors and other editor polish moved to the
  new M2b milestone (see `docs/ROADMAP.md`).

### Fixed (M2)

- Windows CI: golden tests failed because Git checked files out with CRLF;
  `.gitattributes` now enforces LF for text files on every OS.

### Added (M1: editor core)

- Project view: Open Folder (native dialog) or `ferrule <folder>`; lazy,
  virtualized project tree (directories first, `.git` hidden) with keyboard
  navigation.
- Editor tabs with one CodeMirror 6 view each, used as a view-only replica of
  the Rust buffer through a collab-style versioned protocol.
- `ferrule-buffer`: rope buffer with UTF-16 transactions, versions, undo/redo
  with typing groups, selection restore and multi-cursor commands (clone
  caret, select next/all occurrences).
- `ferrule-vfs`: UTF-8/BOM/CRLF-aware loading, atomic saves that keep line
  endings and permissions, crash-recovery files (written 1 s after the last
  edit, restored on reopen or after a crash).
- `ferrule-syntax` + `lang-js`/`lang-css`/`lang-html`: incremental
  tree-sitter highlighting for TS, TSX, JS/JSX, JSON, CSS and HTML, with
  golden tests; original token color theme (dark and light).
- `ferrule-settings`: IntelliJ-style key bindings (save, undo/redo, clone
  caret via double-tap Ctrl/Option, Alt+J, Ctrl+Alt+Shift+J, close tab).
- `ferrule-core` `Session` and 14 typed IPC commands.
- Tests: Rust unit/integration tests for every crate above, Vitest for view
  helpers, and Playwright `ui` tests (Chromium + Vite + `ferrule-headless`,
  a mock-runtime build of the real command handler) on `fixtures/react-ts`.

### Fixed

- Windows CI: test binaries linking Tauri failed to start
  (`STATUS_ENTRYPOINT_NOT_FOUND`); the Common Controls manifest is now
  embedded into every binary of `ferrule-app`.
- Production CSP blocked CodeMirror's injected styles (broken editor layout
  in the real app); `style-src` now allows inline styles.

### Changed

- IPC protocol version 2. Repository URL and code-of-conduct contact set.
- CI actions moved off the deprecated Node 20 versions; CI installs
  Chromium for the `ui` tests and lints the `headless` feature.

### Added (M0: foundation)

- M0 foundation: architecture document (`docs/ARCHITECTURE.md`) and roadmap.
- Cargo workspace with all domain crates (empty), `ferrule-ipc` DTOs and
  `ferrule-core` app metadata.
- Tauri v2 shell (`src-tauri/`) with typed IPC via tauri-specta: commands
  `app_info` and `report_frontend_ready`; TypeScript bindings generated by
  `bun run gen:ipc`.
- Vite + TypeScript frontend that renders the product name and version from
  the backend, with an original dark/light theme and app icon.
- Checks: rustfmt, clippy (`-D warnings`), cargo test (including the IPC
  contract test), cargo-deny, ESLint, Prettier, `tsc`, Vitest, and a
  Playwright end-to-end smoke test that launches the real app.
- GitHub Actions CI for Linux, macOS and Windows.
- Apache-2.0 license, NOTICE, third-party license record and community docs.
