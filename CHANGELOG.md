# Changelog

All notable changes to this project are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project uses
[Semantic Versioning](https://semver.org/).

## [Unreleased]

### Fixed (B-T44: resizing before the first measurement)

- A resize of a tool window right after the start, before the layout's first
  `ResizeObserver` report, treated the window as empty: the panel dropped to its
  minimum (140 px for the project tree) and that size was saved as the user's
  choice. Until the first report the layout now measures itself.
- Tests: `src/layout/islands.test.ts` and a case in `e2e/ui/layout.spec.ts`.
- Test only: "dragging keeps the editor scroll position" scrolled before the
  editor's first measurement on a macOS runner. It now waits for it.

### Added (B-T13: M5b close-out)

- `e2e/ui/debug.spec.ts`: three `real Node:` tests (run with
  `FERRULE_E2E_REAL_RUNS=1`): a breakpoint on a real script is verified and hit,
  the variables show the program's values, Step Over moves to the next line and
  Stop ends the session; Resume runs the program to its end; `close_project`
  ends a paused session. Each lists the processes whose command line mentions
  the project folder afterwards and expects none. (Not run by the author; Jim
  runs Playwright.)
- `ferrule-perf --only debug`: idle CPU and memory without a session and with
  a paused one (Shift+F9, trust answered by key), the window closed with the
  session paused, and a check that no debuggee is left. Recorded runs in
  `perf/RESULTS.md`: a paused session adds no measurable CPU or memory; the
  budgets are missed with or without it (~730 MiB, ~26 %), more than on
  2026-11-04; the cause is not measured and is an open item.
- Docs: M5b evidence per item, what M5b verified and the decisions to review
  (`docs/ARCHITECTURE.md`), macOS and Windows CI listed as open.

### Added (P3R-T18: TODO tool window and editor highlighting)

- A TODO tool window (stripe button, bottom): the markers of the project grouped by file, virtualized, with a scope filter (project, open files, current file) and a pattern filter. A double click or Enter opens the file at the marker. It reloads on `todo-changed-event`, and for the open-file scopes also while unsaved text is edited.
- Markers in comments are highlighted in the editor (bold, underlined tag; the comment color is unchanged). Rust finds them (`todo_list` for the current file); the editor only draws them and keeps them in place while typing.
- `todo_list` is now a Tauri command and `todo-changed-event` is in the generated bindings (thin wrapper in `src-tauri/src/lib.rs`; `src/ipc/bindings.ts` is generated, not committed).
- Tests written, not run by the author: `src/todo/todo-model.test.ts`, `src/editor/todo-marks.test.ts` (both run with vitest and pass), `e2e/ui/todo.spec.ts`.

### Added (P3R-T19: bookmarks UI)

- A bookmark column in the editor gutter: a flag, or the mnemonic digit; a click toggles. Rust moves the markers when lines are inserted or removed above them and stores them with the project.
- Key actions, IntelliJ-style defaults: toggle F11 (F3 on macOS), toggle with mnemonic Ctrl+F11 (Alt+F3) then press 0 to 9, jump with Ctrl+0 to Ctrl+9, next F2, previous Shift+F2, Bookmarks window Alt+2 (Cmd+2). All are in Find Action / Search Everywhere. A test checks that no two actions share a key.
- A Bookmarks tool window: every bookmark of the project (virtualized), Enter or click to jump, F2 to edit the description, Delete to remove, all by keyboard.
- The `bookmark_*` session methods are now Tauri commands and `bookmarks-changed-event` is exported to the generated bindings.
- Tests written, not run by the author: `src/bookmarks/bookmarks-model.test.ts`, `e2e/ui/bookmarks.spec.ts`, the keymap tests in `crates/settings`.
- Demo: open a file, press F11 (F3 on macOS) on a line, press Alt+2: the flag appears in the gutter and the window lists `file:line`; insert a line above and the flag follows.
- A focused view's own key wins over the global binding: F2 in the Bookmarks list edits the description, and Alt+1/2/3 in the conflict resolver choose a side instead of opening a tool window. Tests in `src/ui/keys.test.ts`, written, not run by the author.

### Added (P3R-T12: HTTP client UI)

- A run icon in the gutter of every request in a `.http` file (a disabled `!` on a block with a syntax error), and Ctrl+Enter (Cmd+Enter on macOS) sends the request at the caret. The list of requests comes from Rust (`http_requests`, the same parser that sends them).
- A Response tool window: status, time and size, Headers and Body tabs, JSON pretty-printed by Rust (`http_body(id, pretty)`; other text is shown as received), a virtualized body, Copy, Save to a file (`http_save_body`, refuses to replace a file), Cancel (or Escape) while a request runs, and the last 10 responses of each file.
- An environment picker in the window (names only, never values); the choice also drives `.http` completion and diagnostics (`set_http_environment`).
- The `http_*` session methods are now Tauri commands, and `http-finished-event` is exported to the generated bindings.
- Tests written, not run by the author: `src/http/http-model.test.ts`, `crates/core/tests/integration/http.rs` (three new tests), `e2e/ui/http-client.spec.ts` (local server started by the test).
- Demo: open `fixtures/http/ui.http` in a project that has an `http-client.env.json` with a `host` and a `name`, click the green triangle next to a request, pick an environment in the Response window, and send again: you should see the status, time, size and the pretty JSON body.
- The chosen environment is forgotten when a project is opened or closed (in Rust and in the picker), so it cannot carry into the next project. Tests in `crates/core/tests/integration/http.rs`, written, not run by the author.

### Added (P3R-T14: Dependencies tool window)

- A Dependencies window (stripe button "N", bottom): the project's packages
  and workspaces, the dependencies of the selected package by section
  (`dependencies`, `devDependencies`, `peerDependencies`,
  `optionalDependencies`) with the declared range and the installed version
  (`not installed` is flagged), and its scripts. Lists are virtualized and
  work with the keyboard (arrows; Delete removes, `U` updates a dependency;
  Enter runs a script; Escape closes).
- Buttons: Install, Check for updates (asks the registry only when pressed,
  asks to trust the project first, can be cancelled, then shows a "latest x"
  badge per outdated package), Update all, add a package to a section, and
  update or remove a single dependency. Install, add, remove and update run as
  runs: the output is in the Run window.
- A script's run button reuses the matching run configuration (the detected one
  for the root package, a stored one for a workspace package) or stores a new one
  for that package. The window follows `package.json` changes on disk.
- Run icons in the gutter of an open `package.json`, one per script. Rust finds
  them in the open buffer (`Session::package_script_marks`: line, name with JSON
  escapes resolved, package folder; unsaved edits count; any other document gets
  none), the editor only draws them and keeps them on their line while typing.
  A click runs the script like the window's run button.
- Tauri commands `package_model`, `package_command`, `package_outdated`,
  `cancel_package_outdated` and `package_script_marks`, and
  `packages-changed-event`, are registered (logic-free wrappers over the core API
  of P3R-T02 and P3R-T13); the TypeScript types are generated.
- Tests: `src/npm/npm-model.test.ts`; unit tests of the finder in
  `crates/lang-js` and core tests in `crates/core/tests/integration/packages.rs`
  (escaped quotes in a name, no scripts, unsaved buffer, other documents);
  `e2e/ui/npm.spec.ts` on
  `fixtures/monorepo` (listing, script runs and configurations, outdated check
  with trust, add/update/remove commands and the list following the file,
  keyboard). `e2e/fake-bin` is a fake `bun` (`bun`, `bun.cmd`, `fake-bun.ts`) that
  `playwright.config.ts` puts first on the backend's `PATH`, except with real
  runs.
- Demo: `bun tauri dev`, open `fixtures/monorepo`, click the "N" button in the
  bottom stripe: you see the root and two workspace packages; select
  `@mono/app` to see its dependency sections, and press Run next to a script.
  Open `packages/core/package.json`: a green ▶ is in the gutter of each script;
  click one to run it.

### Added (P3R-T06: commit graph in the History window)

- `ferrule_git::assign_lanes` computes the lanes of each commit (dot column, lines passing through, lines ending at the commit, lines to its parents) from commits in git's order and a small state, one id per lane, so a page continues from the previous one. Golden tests cover linear, branching, merge, octopus and multi-root histories, and paging.
- Session API `git_graph_page` (typed IPC): pages of commits with branch, tag and HEAD labels, a branch filter (current, all, one branch) and an author filter (plain text, no graph lines). The cursor carries the lanes, so the server keeps nothing; one overlapping commit detects a changed history (`stale`). Date order is used unless a commit-graph file exists, because `--topo-order` walks the whole history first (about 520 ms before the first page at 100 000 commits, measured with plain git).
- The Git Log window draws the lanes as SVG, loads pages while scrolling, and has branch and author filters. The per-file history is unchanged.
- Tests written, not run by the author: `crates/git/tests/graph.rs`, `crates/core/tests/integration/git_graph.rs`, `src/git/graph.test.ts`, `e2e/ui/graph.spec.ts`. Perf check: `cargo run -p ferrule-perf --release --bin git_graph`.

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

### Fixed (B-T36: local history never drops a snapshot)

- The history worker's queue used `try_send` and dropped a snapshot (with a
  warning) when 256 jobs were waiting. A caller now waits for room for as long
  as the worker is alive (a wait over 10 s is logged once as a warning), and
  only a stopped worker refuses a snapshot, with an error in the log (`record`
  logs it too). Changed in B-T42: the first version gave up after 10 s, which
  a slow Windows runner exceeded. Callers block, and all of them run inside
  `spawn_blocking`. A test stops the worker while a producer waits: it gets
  `false` and nothing hangs.
  A test submits 1,600 snapshots from four threads and checks every one is
  stored, in order.
- `e2e/ui/history.spec.ts` waits for each save to be stored before typing the
  next edit; a save still waiting in Rust took the next typing with it and two
  saves stored one text.

### Added (P3R-T17: local history UI)

- Show History (action `showHistory`, no default key; find it in Search
  Everywhere): the local history of the active file, or of the whole project
  when no file is open. A virtualized list of revisions with time, label (or
  why it was taken) and size. Up/Down and Enter (diff with the current text);
  every button is reachable by Tab.
- Diff with Current and Diff with Previous reuse the existing diff view. The
  rows come from Rust (`local_history_diff`, with `HistoryDiffAgainst`); a
  file's first revision has no previous one and is shown as all added (the
  window says so instead of opening an empty diff).
- Revert puts the revision into the buffer as one undo step
  (`local_history_restore`; the replaced text is snapshotted first). Put Label
  takes a labelled snapshot of the current text.
- Tauri commands `local_history_list`, `local_history_read`,
  `local_history_snapshot`, `local_history_restore` and `local_history_diff`.
- Not done: a folder's history from the tree (the tree chrome is in the M6
  work), a Revert/Diff for a revision of a file that is not open opens the
  file first.

### Added (P3R-T16: fetch, pull and push UI)

- `git_outgoing` (own commit): the commits a push would send, `@{upstream}..HEAD`,
  newest first, at most 200, from local data only. A branch without upstream (or
  whose remote-tracking branch was never fetched) reports `hasUpstream: false`.
- Tauri commands `git_fetch`, `git_pull`, `git_push`, `git_remote_cancel` and
  `git_outgoing` (thin wrappers) and the `git-remote-progress-event` and
  `git-remote-finished-event` events.
- Status bar: Fetch, Pull and Push buttons, `↑ahead ↓behind` counts taken from
  the status Rust already has (they change only after an explicit fetch, a pull
  or a push; no automatic fetch), a progress line with Cancel while one runs
  (one at a time, the buttons are disabled), and an error line with git's own
  message that stays until clicked. Pull merges.
- Push opens a dialog with the commits to be pushed; a branch without upstream
  says so and Push then creates and tracks the remote branch after that
  confirmation. Nothing ever starts on its own.
- Not done: Git menu entries and keymap actions for the three operations. The
  action list lives in `ferrule-settings`, outside this task; see the ROADMAP.

### Fixed (B-T30: a language server could start after the project was closed)

- Opening a TypeScript file starts its language server on a background task.
  If the project was closed before that task reached the server,
  `close_project` found nothing to stop, reported nothing running, and the
  server was then started in the closed project's folder (an untracked
  process that keeps the folder in use, which Windows refuses to delete).
  Closing now marks the language server service closed first, so a start
  that comes later does nothing.

### Added (P3R-T15: merge conflict resolver)

- Tauri commands `git_conflicts`, `git_conflict` and `git_resolve_conflict`
  (thin wrappers over the P3R-T03 core), so the generated bindings now carry
  the conflict types.
- A three-pane resolver (ours, an editable result, theirs) for a conflicted
  file: every conflict has Accept ours, Accept theirs and Accept both; typing in
  the result settles it with that text. Alt+Down and Alt+Up move between conflicts (not F7, which is Step Into),
  Alt+1/2/3 accept ours/theirs/both for the current one, and Ctrl+Enter (Cmd on
  macOS) marks resolved. Everything is reachable with the keyboard.
- "Mark resolved and stage" is the one explicit step: it stays off until every
  conflict is settled, then Rust writes the file and stages it. Nothing is
  written before that. An open editor buffer reloads from disk through the
  existing Rust reload; the UI keeps no copy of the file text.
- Files the core says to resolve by hand (add/add, delete/modify, both
  deleted, binary, malformed markers) show the reason and an Open file button
  instead of the panes.
- Conflicted files are marked in the project tree with a `!` badge (not only
  the red color) and listed first in the Commit window under "Merge
  Conflicts", with a Resolve button (also double-click and Enter on the row).
- The resolver's styles are in `src/git/conflict-resolver.css`, on CSS
  variables only.

### Added (P3R-T05: stash)

- Stash in `ferrule-git` and core: `git_stash_push` (with a message; untracked
  files when asked; unsaved documents are saved first so the stash has them),
  `git_stash_list`, `git_stash_files`, `git_stash_diff` (a file against the
  commit the stash was made on, with the same typed rows as the HEAD diff),
  `git_stash_apply`, `git_stash_pop` and `git_stash_drop`.
- A stash is named by its commit id, never by `stash@{n}`: positions shift when
  another stash is made or dropped, so the position the user saw can mean
  another stash later. The id is looked up again at call time; a stash that is
  gone is `notFound`, and anything that is not a full object id is refused
  before it reaches git.
- Applying or popping is refused while a document the stash would change has
  unsaved edits (nothing runs). Git itself refuses over saved local changes
  (`The stash would overwrite local changes ...`). A conflict is left in the
  files, listed by `git_conflicts`, and the stash is kept (also on pop).
  Nothing to stash is an error, not an empty stash.
- The Commit window has a Stashes section: a message field, an Untracked
  checkbox and Stash; the list (each stash expands to its files, double-click a
  file for its diff in the existing diff view) with Apply, Pop and Drop. Drop
  asks "Drop this stash?" first.
- New failure kinds in `ferrule-git`: `Conflicts`, `NothingToStash`,
  `StashNotFound`.
- Tests: `crates/git/tests/stash.rs`, `crates/core/tests/integration/git_stash.rs`,
  `src/git/stash-section.test.ts` and the Playwright test `e2e/ui/stash.spec.ts`.
- Not done: stashing selected files only, `--keep-index`, branch from a stash,
  and showing a stash's conflicts inline; the list is not paged (a project
  rarely has more than a few dozen stashes).

### Changed (B-T19: faster CI)

- One full run per change: `push` only runs for `main`, `m5a`, `m6` and `v*`
  tags, pull requests are covered by `pull_request`, and the concurrency group
  is the branch name, so a newer push cancels the older run.
- Each OS runs three parallel jobs (`Rust`, `JS`, `E2E`) instead of one long
  job, the cheap checks first. Playwright runs in two shards per OS. Chromium
  is installed with `--with-deps` on Linux only (Windows' Chromium step: 196 s
  to about 12 s).
- The Rust cache is saved only by pushes to `main`, `m5a` and `m6`; pull
  requests restore it. Caching the Linux `.deb` files and Chromium was
  measured and left out (no faster than the plain steps).
- Jobs are named `Rust (<os>)`, `JS (<os>)`, `E2E (<os>, shard i/2)` and
  `cargo-deny`; the former `Check (<os>)` jobs are gone (no branch requires
  status checks).
- New scripts `lint:run`, `typecheck:run` and `test:run` (the same tools
  without regenerating the IPC types); `lint`, `typecheck` and `test` are
  unchanged. No check was dropped on any OS.

### Added (P3R-T09: bookmarks in core)

- Persistent per-project bookmarks: a file and a line, an optional mnemonic
  `0` to `9` (unique in the project: giving one that is taken moves it) and a
  description (trimmed, at most 500 characters). Stored in Ferrule's data folder
  next to the project's other per-project state (`projects/<hash>.bookmarks.json`),
  never in the project; a damaged file is ignored and replaced by the next change.
- The model is `ferrule_project::BookmarkStore` (pure, with the stored form);
  `ferrule-core` keeps the file and sends `bookmarks-changed-event` with the
  whole list after every change.
- Session API: `bookmarks`, `bookmark_toggle` (adds, or removes the bookmark that
  is on the line), `bookmark_set_mnemonic`, `bookmark_set_description`,
  `bookmark_remove`, `bookmark_next` and `bookmark_previous` (by path and line,
  wrapping around) and `bookmark_by_mnemonic`. Typed IPC (`BookmarkInfo`,
  `BookmarkToggled`, `BookmarksChanged`).
- Bookmarks follow edits made in the editor through the one hook every edit
  path already goes through (the one breakpoints use): typing keeps the
  bookmark, Enter keeps it on the first of the two lines, a paste or a deleted
  line above moves it, deleting its line or joining it to the one above removes
  it, several carets, undo and redo, formatting, and Replace in Files on open
  and closed files.
- A bookmark remembers the text of its line. A change made outside Ferrule (a
  reload from disk, or a file that changed while it was closed and is opened)
  looks for that text again: where it was, else the nearest line with the same
  text; if it is gone the bookmark is marked `stale` and kept on the nearest line
  that exists. A deleted file marks its bookmarks stale. Nothing is deleted behind
  the user's back.
- Not done: Tauri command registration and any UI (BM-2, P3R-T19), so the types
  are not in the generated bindings yet; mnemonics are not tied to keyboard
  shortcuts yet.

### Added (P3R-T03: merge conflict model and resolution in core)

- `ferrule-git`: `Repo::conflicted_paths`, `Repo::conflict` (the three index
  stages plus the working file split at its conflict markers, plain or diff3)
  and `Repo::write_resolution` (one resolution per hunk: ours, theirs, both in
  either order, or edited text). Writing never stages; the user stages the
  file with `git_stage`, which is the only thing that marks it resolved.
- Add/add, delete/modify, both-deleted, binary or non-UTF-8 files and files
  with missing or broken markers are reported as resolve manually
  (`manual` on the file) and are never rewritten by `write_resolution`.
- Core and typed IPC: `git_conflicts`, `git_conflict`, `git_resolve_conflict`
  with `GitConflict*` types. Only local git subcommands. The Tauri command
  wiring and the resolver UI are P3R-T15.

### Added (P3R-T04: fetch, pull and push in core)

- `ferrule_git::Repo::run_remote` runs `git fetch`, `git pull` (merge, rebase or
  fast-forward only) and `git push` through the `git` executable, in its own
  process group (`ferrule-process`), so cancelling ends git and the hooks, `ssh`
  and transport helpers it started. Git's progress lines are parsed (phase,
  percent) and passed on as they arrive.
- Only on an explicit command. Session API `git_fetch`, `git_pull`, `git_push`
  (return at once with an id) and `git_remote_cancel`; results arrive as
  `git-remote-progress-event` and `git-remote-finished-event`. There is no
  timer, no fetch at start-up and none after a save, a checkout or a commit.
  One operation runs at a time; closing the project cancels it.
- Credentials are the user's: prompts are off (`GIT_TERMINAL_PROMPT=0`, no
  askpass program, `ssh -o BatchMode=yes` unless the user set `GIT_SSH_COMMAND`
  or `GIT_SSH`, no Git Credential Manager window), so the credential helper or
  ssh agent answers or the operation fails with `authFailed`. Nothing is
  stored, and the user and password of any URL are removed from every message
  and progress line.
- Typed failures: `cancelled`, `authFailed`, `network`, `nonFastForward`,
  `noUpstream`, `noRemote`, `detachedHead`, `conflicts`, `localChanges`,
  `notFastForward`, `gitMissing`, `other`. A push is never forced. A branch
  without upstream is refused before anything is sent, with the remote and
  branch to confirm; the caller pushes again with `setUpstream` after the user
  confirmed. A named remote is checked against the repository's remotes, so a
  name can never be taken for an option.
- Tests against a local bare repository (`crates/git/tests/remote.rs`,
  `crates/core/tests/integration/git_remote.rs`): fetch, fast-forward pull,
  rebase pull, merge pull, conflicts, a pull over local changes, push, a
  rejected non-fast-forward push, the no-upstream cases, cancel mid-run (a slow
  `pre-push` hook must die with git), closing the project, and a test that opens
  a project with a remote ahead and a clone ahead and shows nothing moves until
  a command is called.
- Not done: Tauri command registration and any UI (P3R-T16), the events are not
  in the generated bindings yet, a force push (`--force-with-lease`), stash on
  pull (`--autostash`) and tags.

### Fixed (B-T17: breakpoints follow every edit)

- Pressing Enter above a breakpoint moved the text but not the breakpoint. All
  edits that change a document's lines now go through one hook
  (`text_changed` in `ferrule-core`): typing and every view edit (multi-line
  paste, delete, move and duplicate line, several carets, replace all in the
  editor, formatting), Enter, undo and redo, and the edits a save makes
  (EditorConfig). Replace in Files on a file that is not open moves its stored
  breakpoints too. Reloading a file that changed on disk keeps them where they
  are, as designed.
- The debugger is given the moved breakpoints even when the save or the
  replacement fails afterwards (the stored lines have moved either way), the
  "session has ended" case of a save is logged instead of dropped, and the
  edit paths are listed in ARCHITECTURE.md 4.10.5. Tests written, not run (CI is
  frozen until 7 December 2026): offset edits with an astral character, at the
  end of the text and across lines, a closed CRLF file, and the push to a
  running session after Replace in Files.

### Added (M5b-9: the Debug tool window)

- Alt+5 (Cmd+5 on macOS) shows, focuses and hides the Debug window; it also
  opens at the first stop of a session. Toolbar: Resume, Step Over, Step
  Into, Step Out, Pause and Stop with the session state.
- Call Stack (virtualized): frames with file and line, frames in
  `node_modules` or `node:` dimmed; a click selects the frame, opens its
  file at that line, moves the execution line and shows its scopes.
- Variables: the innermost scope opens at once, objects and arrays expand
  when clicked and are read from Rust one level at a time, 100 children per
  page with a "Show more (N)" row.
- Watches: add with Enter, values and errors as text, evaluated by Rust at
  every stop, remove with the x. Console: evaluate an expression in the
  selected frame; results and errors as lines.
- Not done: inline values in the editor, the program's `console.*` output in
  the console, and "add to watches" from a variable (listed in
  `docs/ROADMAP.md`).

### Added (P3R-T11: `.http` language support)

- Highlighting for `.http`/`.rest` files (methods, URLs, header names,
  `{{variables}}`, `@name = value`, `###` titles, bodies, comments), covered by
  golden tests in `fixtures/http/`. A line scanner in `ferrule-http-client`
  follows the parser's rules; the syntax crate gets a grammar-free "lexed" kind.
- Completion in Rust: file and environment variables after `{{`, dynamic
  variables (`$timestamp`, ...), methods and common header names.
- Go to definition from `{{var}}` to its `@var` line or its entry in
  `http-client.env.json`. Values from the private environment file are never
  read into the analysis, only names and positions.
- Diagnostics: undefined and unsupported dynamic variables, plus the parser's
  own errors and warnings.
- Playwright test `e2e/ui/http.spec.ts` on `fixtures/http`.

### Fixed (B-T24: stops are mapped back through source maps)

- The execution line and the call stack of a paused debug session showed the
  generated position: in Vitest's `src/math.ts` the editor marked line 4
  instead of line 2 (`return a + b;`), and the same for a `.js` file compiled
  from TypeScript. Each stop is now mapped through the script's source map
  (inline `data:` URL or a `.map` file next to the script or in the project),
  for the top frame and every frame of the stack. Frames with no map, a map
  that is missing or broken, and library frames keep Node's position; a failing
  map is logged and never ends the session.

### Added (P3R-T08: TODO/FIXME index)

- `ferrule-indexer` finds TODO-like markers in comments only: a file is parsed
  with its language (embedded languages too: `<script>` and `<style>` in HTML,
  Vue and Svelte) and only the parts the highlighter classes as comments are
  searched, so the same words in a string, a template, a regex, an identifier or
  Markdown text are not found. Files without a marker are not even parsed.
  Markdown files are skipped, code fences included.
- Patterns are regular expressions (default `\bTODO\b` and `\bFIXME\b`) with a
  case setting; a pattern that is not valid is reported and skipped. Results are
  stored in the index cache (format 2, so an old cache is rebuilt once) and
  recomputed for every file when the patterns change. File changes update
  them incrementally and `Index::update_files` says which files' markers
  changed. The walk keeps its rules: `.gitignore`/`.ignore`, `.git` and
  `node_modules` are skipped.
- Settings (`todo` in the user settings file): `patterns`, `caseSensitive`,
  `scope` (`project`, `openFiles` or `currentFile`).
- Session API `todo_list`: a page of whole files with their markers, in path
  order, with totals and `nextOffset`. The project scope reads the index; the
  open-files and current-file scopes read the documents' unsaved text.
  `SessionEvent::TodoChanged` (`todo-changed-event`) names the files whose
  markers changed, or has no paths when everything may have changed (the index
  became ready, the patterns changed).
- `Index::build` and `Index::update` now take `&Arc<LanguageRegistry>` (embedded
  languages need it).
- Not done: Tauri command registration and the UI (a later task), per-pattern
  colours, and a marker's author or date.

### Added (P3R-T07: local history)

- New crate `ferrule-local-history`: snapshots of project files that do not
  depend on Git. Contents are stored once by SHA-256 under
  `<data dir>/history/<project hash>/objects`; an append-only `index.jsonl`
  lists the revisions. Blobs are written to a temporary file and renamed, the
  index line comes after, a half-written last line is dropped when the store
  opens, and leftovers of a crash are removed; a `kill -9` test checks that the
  store stays readable.
- Snapshots are taken on save (the bytes as written, with their line endings),
  before an external-change reload replaces the buffer, before a refactoring
  or code action rewrites a file (open or closed), before a Git hunk rollback,
  before restoring a revision, and on request with a label. A snapshot never
  waits for the disk: a worker thread writes them in order. Saving a file whose
  content equals its latest revision adds nothing.
- Retention (`localHistory` in the user settings, defaults: on, 30 days,
  256 MiB in total, files over 8 MiB skipped; `0` means no limit): a pass runs
  when the project opens and every 200 snapshots, on the worker thread, and can
  be cancelled. Closing the project writes what is queued first.
- Session API and IPC types: `local_history_list` (file or folder, newest
  first), `local_history_read`, `local_history_snapshot`, and
  `local_history_restore`, which puts a revision into the buffer as one undo
  step (only the differing middle part is replaced) and does not touch the
  file until it is saved.
- Not done: Tauri command registration and any UI (a later task), a
  revision-to-revision diff, deleting single revisions, and use by two Ferrule
  windows on one project at the same time.
- New dependency: `sha2` 0.10 (MIT OR Apache-2.0), already in the tree.

### Added (P3R-T13: install, add, remove, update and outdated in core)

- `Session::package_command` runs `install`, `add` (to `dependencies`,
  `devDependencies`, `optionalDependencies` or `peerDependencies`), `remove`
  and `update` with the project's package manager, as a run: the output goes
  to the Run window, `stop_run` ends it with its whole process tree, and the
  project must be trusted first (install scripts run code). The package is
  chosen the way each manager does it: npm `--workspace`, pnpm `--filter`,
  Yarn `workspace`, Bun by running in the package's folder; the root of a pnpm
  workspace gets `--workspace-root`.
- `Session::package_outdated` asks the manager which packages are outdated
  (`outdated --json` for npm, `--format json` for pnpm, `--json` for Yarn 1,
  the table of Bun) and returns typed `OutdatedPackage` values. It reads the
  registry, so it runs only when called, never in the background; the project
  must be trusted; `cancel_package_outdated` ends it, and it gives up after
  two minutes. The managers' exit code 1 with a list is not a failure; an
  error with no list is one, whatever the exit code.
- Errors: a missing manager says which program and where it looked, an
  unreachable registry says so (`outdated` error and `RunFinished.failure`),
  and a failed install reports its exit code in `RunFinished.failure`.
- Package names that start with `-` or contain a space are refused, so a name
  cannot become an option.
- `SessionConfig.tool_path` sets where managers are looked for (default: the
  process's `PATH`).
- `ferrule_project::{plan, parse_outdated}` (pure planning and parsing) with
  unit tests; core integration tests with a fake manager script for each
  operation, cancel and failure, and one test with the real Bun against a
  local package (offline).
- A package run cannot be run again from its tab (`rerun` says so).
- Not done: Tauri commands and UI (the new types are not in the generated
  bindings yet), Yarn 2+ `outdated`, installs from a lock file only
  (`--frozen-lockfile`/`ci`).

### Added (P3R-T02: package manager and dependency model)

- `ferrule_project::PackageModel`: the package manager, the workspace packages
  and, for each package, its name, version, scripts and dependencies
  (`dependencies`, `devDependencies`, `peerDependencies`,
  `optionalDependencies`) with the declared range and the installed version.
  Everything is read from files; nothing is installed and nothing uses the
  network.
- Detection: the `packageManager` field of the root `package.json` first
  (`pnpm@9.1.0`, a manager Ferrule does not know falls through), then the
  lock file: `bun.lock`/`bun.lockb`, `pnpm-lock.yaml`, `yarn.lock`,
  `package-lock.json`/`npm-shrinkwrap.json`, in that order when several exist.
  This changes the order of the older workspace detection (lock file first),
  which now agrees with Corepack.
- Workspaces: `workspaces` in `package.json` (array or Yarn's `packages`
  form), `pnpm-workspace.yaml`, or both, with `!` exclusions.
- Installed versions are read from `node_modules/<name>/package.json`, nearest
  folder first up to the project root, like Node resolves them; a workspace
  package that is not linked there shows its own version.
- `PackageModel::refresh` takes the changed paths: a `package.json` of a known
  package re-reads only that package; a new or removed one, the root
  `package.json` or `pnpm-workspace.yaml` re-discovers the packages; a lock file
  re-reads the manager and the installed versions. It reports which folders
  changed.
- Session API `package_model` (typed IPC types) and
  `SessionEvent::PackagesChanged` (`packages-changed-event`). The model is built
  on the first call and refreshed from the file watcher afterwards.
- `fixtures/monorepo`: a root and two packages (`@mono/core`, `@mono/app` with
  a `workspace:*` dependency), a stray `package.json` outside the workspaces
  and a minimal `bun.lock`. The tests add the other lock files, a
  `pnpm-workspace.yaml` and `node_modules` in a temporary copy.
- Not done: Tauri command registration and any UI (so the types do not appear
  in the generated TypeScript bindings yet), running installs, and
  `catalog:`/`overrides` resolution.

### Added (P3R-T10: sending `.http` requests)

- `ferrule_http_client::execute` sends one resolved request: redirects are
  followed by us (limit configurable, `0` follows none; the chain is recorded;
  `Authorization`, `Cookie` and `Proxy-Authorization` are dropped when a
  redirect leaves the server; 301/302 of a POST and 303 become a GET), one
  deadline covers connect, headers and body, and a `CancellationToken` stops it
  at once, also in the middle of the body. TLS is rustls with the operating
  system's trusted roots.
- Responses: status, headers, size, timings (headers, body, total), the
  redirect chain, and the body detected as JSON, text or binary. A body over
  1 MiB streams to a file in the project's data folder (hard limit 1 GiB);
  a transfer that fails or is cancelled leaves no file.
- Session API and typed events: `http_environments`, `http_run` (explicit
  only; refuses unknown environments, undefined variables and syntax errors
  before anything is sent), `http_cancel`, `http_discard`, and
  `SessionEvent::HttpFinished` (`http-finished-event`). Environment values
  never reach the frontend (names only). Closing the project cancels requests
  and deletes the body files.
- Secrets: values of the private environment file are not logged and appear in
  no error or `Debug` output (query strings are dropped from logs, errors and
  redirect chains); tests capture all log levels to check it.
- Dependencies: `reqwest` 0.13 (already present for Tauri, now with rustls),
  `rustls` with the `ring` provider (not `aws-lc-rs`: its OpenSSL license is not
  allowed), `rcgen` and `tokio-rustls` for tests only. See
  `THIRD_PARTY_LICENSES.md`.
- Not done: Tauri command registration and the UI (`src-tauri`), `{{$uuid}}`
  and other dynamic variables (only `{{$timestamp}}`), proxies configured in
  settings, cookies.

### Added (P3R-T01: `.http` file parser)

- New crate `ferrule-http-client`: a pure parser for `.http`/`.rest` files.
  Requests split on `###` (the rest of the line is the title), request line
  with optional `HTTP/x`, headers, inline and `< file` / `<@ file` bodies,
  `#` and `//` comments, `# @name x` request names, other `# @flag` directives,
  `@name = value` file variables and `{{var}}` substitution (file variables override
  the environment; dynamic variables come from the caller). Response
  handlers are skipped with a warning.
- Environment files: `http-client.env.json` plus `http-client.private.env.json`
  (the private one wins and is never printed in `Debug` output).
- Malformed input never panics; every problem is a diagnostic with a line
  number, and the following requests still parse.
- Golden fixtures in `fixtures/http/` and an example binary:
  `cargo run -p ferrule-http-client --example parse -- fixtures/http/basic.http`.
- Nothing sends requests yet; that is a later task.

### Fixed (B-T16: a debug session no longer hangs on an unreadable stop)

- When `Debugger.paused` cannot be decoded (as happened with Vitest's negative
  columns), the core used to log a warning and drop the event, leaving the
  program paused and the session open with no sign for the user. The session
  now ends with an `Ended` event whose `message` says which event could not be
  read (shown in the Run output), the program is stopped, and the error is
  still logged with `tracing`. Other undecodable events stay warnings.

### Fixed (B-T22: single-test run and rerun-failed on Vitest 3 and 4)

- Running one test (gutter, test tree) or rerunning failed tests skipped every
  test on Vitest 3 and 4: the `-t` pattern joined the titles with `" > "`, which
  only Vitest 5 matches. The separator is now chosen by the installed Vitest
  major, read from the nearest `node_modules/vitest/package.json` (a space for
  3 and 4, `" > "` for 5); a version that cannot be read keeps `" > "` and is
  logged. Checked against the real Vitest 3.2.7, 4.1.12 and 5.1.1.
- New fixture variants `fixtures/test-runners/variants/vitest-3|4|5` (a
  `package.json` and a `bun.lock` each, no `node_modules`) for those tests.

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

  `cargo deny` fail on every branch. Only `Cargo.lock` changes. Ferrule's own
  code (`crates/lsp-client/src/uri.rs`) only converts `file:` URIs to paths and
  back and never calls `origin()` or handles `blob:` URLs; whether Tauri's own
  use of `url` reaches `origin()` was not checked.

- `deny.toml` is unchanged: the ignores for RUSTSEC-2024-0370
  (`proc-macro-error`) and RUSTSEC-2024-0436 (`paste`) are still needed, since
  both crates are in the lockfile and `cargo deny` fails without them.

### Fixed (cdp-client: negative columns from Vitest)

- Real Vitest reports negative columns, because vite-node runs modules inside
  a wrapper with a column offset: `Debugger.scriptParsed` `startColumn` -209,
  and `Debugger.paused` `functionLocation.columnNumber` -196 and scope
  `startLocation.columnNumber` -1 and -196 (recorded from the real worker,
  `crates/cdp-client/tests/data/vitest-session.json`). The protocol types
  declared them as `u32`, so the event was dropped ("invalid value: integer
  -209, expected u32") and a stop in a Vitest test file or in the code it
  imports was never shown. `Location.column_number` is now `Option<i32>` and
  `ScriptParsed.start_column` / `end_column` are `i32`. Lines stay `u32`.
- In core, the one place that reads a paused frame's column clamps negatives
  to 0 (the column is only displayed). Lines are exact; no source-map lookup
  uses a paused column.

### Fixed (B-T10: stops under the project root are project-relative)

This is a fix for B-T10 (M5b-8), found while testing B-T12 with real Vitest; it
is not part of the single-test feature below.

- A stop named its file by the absolute path Node reports, while open
  documents, breakpoints and the frontend's match use project-relative paths.
  On every real session (a plain Node script as well) the execution line was
  never marked, and a second document was opened for the absolute path. Stops
  in files under the project root are now shown project-relative. Library
  files (`node_modules`, Node's own) and files outside the root keep their
  absolute path and open read-only.
- The root and each frame's file are compared as canonical paths, component by
  component (`std::fs::canonicalize` and `Path::strip_prefix`), never as
  string prefixes: a symlinked root (macOS `/var` is `/private/var`), the
  drive letter's case, `/` against `\` and the `\\?\` prefix on Windows all
  name the same folder, and `app-extra` is not inside `app`.
- B-T10's e2e tests did not see it: they use the scripted debugger, which
  reports relative paths itself. A core test now starts a real Node and checks
  the paths of four real stops.

### Added (M5b-10: debug a single test from the gutter)

- A debug icon (a second gutter column, next to the run marker) on every
  describe/it/test block starts a debug session for that block. The new
  command `debug_at(docId, line, size)` is the debug twin of `run_at` and
  shares its block lookup (`config_at` in core).
- The options that keep the tests in the debugged process were checked
  against the real tools (evidence in ARCHITECTURE.md, 4.10.7): Vitest 5 runs
  with its own `--inspectBrk=127.0.0.1:<port> --no-file-parallelism` (Node's
  `--inspect-brk` would debug the runner, not the worker with the tests), Jest
  29 and 30 with Node's `--inspect-brk` and `--runInBand`.
- Refused with a message, before any run or session exists: Playwright
  (its workers inherit `--inspect-brk` and fail with "address already in use";
  open item in ROADMAP.md), npm scripts, anything but exactly one test file,
  Vitest older than 5 and Jest older than 29.
- A real-Vitest e2e test (`FERRULE_E2E_REAL_RUNS=1`) debugs one test from the
  gutter: a breakpoint in the test file stops on the right line, a breakpoint
  in the code under test stops in `src/math.ts`, and the test passes.
- Known gap (M5b-7, still open): stops are not mapped back through source
  maps. For a file that a transformer rewrites (Vitest's `src/math.ts`: the
  stop on `return a + b;`, line index 1, is reported at line index 3) the
  marked line is the generated one. The breakpoint itself is set on the right
  statement. Listed in ROADMAP.md.
- Found while checking: for Vitest older than 5 the `-t` pattern joined names
  with `" > "`, which matched nothing, so running a single test from the gutter
  skipped every test. Fixed separately in B-T22 (see above). Debugging a test
  still needs Vitest 5 or newer, the only version its flags were checked on.

### Added (M5b-8: breakpoint gutter, execution line and debug keys)

- Shift+F9 (Ctrl+D on macOS) debugs the selected run configuration, or the
  open Node file when none is selected; F9 resumes, F8, F7 and Shift+F8 step,
  Pause has Mod+Alt+P. The keys also work with the Run tab focused. Stop
  (Ctrl+F2) ends a live debug session, also when its process has already
  exited. A toolbar button starts a session too.
- A paused program opens its file and marks the line it stopped on; the mark
  is cleared when the program runs again or the session ends.
- A breakpoint column left of the line numbers: a click or Ctrl+F8 (Cmd+F8 on
  macOS) toggles a breakpoint, a right click opens a popup for its condition,
  log message and enabled state (or removes it). Markers show verified,
  unverified (with the reason as a tooltip), disabled, conditional and log
  point. Rust owns the breakpoints; the column draws what `breakpoints()` and
  the `breakpointsChanged` event say, keeps no line numbers of its own, and a
  test inserts lines above a breakpoint to check the marker follows Rust.

### Fixed (B-T18: the e2e index wait says what it waits for)

- `waitForIndex` in `e2e/ui/harness.ts` (called by `openApp`) timed out at 20 s
  on Windows CI in three run.spec tests while the fixture indexes in
  milliseconds. It now samples `search_everywhere` itself, so a timeout says
  whether the backend kept answering `indexing: true` or a call never
  returned, how many calls were made, and whether `/health` still answers.
  The timeout is unchanged.

### Changed (CI)

- The `Bundle (<os>)` jobs are removed from the GitHub Actions workflow
  (`.github/workflows/ci.yml`). They ran `bun tauri build` on Linux, macOS and
  Windows for pushes to `main` and release tags and added little: when the
  tests pass, bundling almost always does too. `Check` (build, tests, clippy,
  rustfmt, ESLint, Prettier, TypeScript, Vitest, Playwright) and `cargo-deny`
  are unchanged. Release bundles are built by hand with `bun tauri build`
  until there is a release workflow.

### Added (M5b-6: breakpoints in the core)

- Commands `breakpoints`, `toggle_breakpoint`, `update_breakpoint` (condition,
  log message, enabled), `remove_breakpoint` and `remove_all_breakpoints`, and
  a `BreakpointsChanged` debug event (project-wide, `session` 0 with its own
  `seq`). They work without a session; each breakpoint says whether it is
  verified and why not.
- Breakpoints are stored per project in Ferrule's data folder
  (`projects/<hash>.breakpoints.json`), survive closing and reopening the
  project, and follow edits (typing, Enter, deleting lines, undo and redo, and
  refactorings of files that are not open).
- A running session gets the breakpoints when it attaches and whenever they
  change. Conditions reach the debugger; a log point prints into the run
  output without stopping the program. A breakpoint in a TypeScript file is
  set through the source map (`.js.map` next to the compiled file or an
  inline map), also for a script that loads later: it stays unverified until
  the script loads, and stops the first time its code runs.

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
