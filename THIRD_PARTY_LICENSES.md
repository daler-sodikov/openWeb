# Third-party licenses

Ferrule is Apache-2.0 licensed. This file records the licenses of the
third-party components it depends on, and every license exception we accept.

The Rust license policy is enforced by `cargo deny check` (see `deny.toml`):
only permissive licenses are allowed, and any exception must be listed here
with a reason. A complete, generated list of all transitive dependencies will
be produced for release bundles (tracked in `docs/ROADMAP.md`).

## Copied code

None. No third-party source code is copied into this repository.

## Rust: direct dependencies

| Crate                                                                                                         | License                           | Used for                                                                                                                                                                                                                                                                                                                          |
| ------------------------------------------------------------------------------------------------------------- | --------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `tauri`, `tauri-build`                                                                                        | Apache-2.0 OR MIT                 | Desktop shell, webview, IPC                                                                                                                                                                                                                                                                                                       |
| `tauri-specta`, `specta`, `specta-typescript`                                                                 | MIT                               | Generating TypeScript IPC bindings                                                                                                                                                                                                                                                                                                |
| `serde`, `serde_json`                                                                                         | MIT OR Apache-2.0                 | Serialization                                                                                                                                                                                                                                                                                                                     |
| `thiserror`, `anyhow`                                                                                         | MIT OR Apache-2.0                 | Error handling                                                                                                                                                                                                                                                                                                                    |
| `tracing`, `tracing-subscriber`                                                                               | MIT                               | Logging                                                                                                                                                                                                                                                                                                                           |
| `ropey`                                                                                                       | MIT                               | Rope text storage (`buffer`)                                                                                                                                                                                                                                                                                                      |
| `tree-sitter`, `streaming-iterator`                                                                           | MIT / MIT OR Apache-2.0           | Incremental parsing, highlight queries (`syntax`)                                                                                                                                                                                                                                                                                 |
| `tree-sitter-typescript`, `tree-sitter-javascript`, `tree-sitter-json`, `tree-sitter-css`, `tree-sitter-html` | MIT                               | Grammars and their bundled highlight queries (used unmodified, loaded from the crates)                                                                                                                                                                                                                                            |
| `tokio`, `tokio-util`                                                                                         | MIT                               | Async runtime, cancellation                                                                                                                                                                                                                                                                                                       |
| `tauri-plugin-dialog`                                                                                         | Apache-2.0 OR MIT                 | Native "Open Folder" dialog                                                                                                                                                                                                                                                                                                       |
| `tiny_http` (`headless` test feature only)                                                                    | MIT OR Apache-2.0                 | HTTP bridge of the UI-test backend; not shipped                                                                                                                                                                                                                                                                                   |
| `ignore` (with `globset`)                                                                                     | Unlicense OR MIT (used under MIT) | Project walk honouring `.gitignore` (`indexer`)                                                                                                                                                                                                                                                                                   |
| `notify`                                                                                                      | CC0-1.0                           | File watching (`vfs`)                                                                                                                                                                                                                                                                                                             |
| `inotify` (Linux, via `notify`)                                                                               | ISC                               | File watching backend; ISC is MIT-equivalent and allowed in `deny.toml`                                                                                                                                                                                                                                                           |
| `tree-sitter-scss`, `tree-sitter-less`, `tree-sitter-yaml`, `tree-sitter-md`, `tree-sitter-svelte-ng`         | MIT                               | SCSS, LESS, YAML, Markdown, Svelte grammars and bundled queries (`tree-sitter-scss` vendored in `third_party/`, see NOTICE)                                                                                                                                                                                                       |
| `globset`                                                                                                     | Unlicense OR MIT (used under MIT) | EditorConfig section globs (`settings`)                                                                                                                                                                                                                                                                                           |
| `x11rb` (`ferrule-perf` only, Linux)                                                                          | MIT OR Apache-2.0                 | Benchmark harness: screen capture and XTest input; not shipped                                                                                                                                                                                                                                                                    |
| `regex`                                                                                                       | MIT OR Apache-2.0                 | Find/Replace in Files (`search`)                                                                                                                                                                                                                                                                                                  |
| `tempfile`                                                                                                    | MIT OR Apache-2.0                 | Atomic saves (`vfs`) and temporary files in tests                                                                                                                                                                                                                                                                                 |
| `portable-pty` (`native` feature)                                                                             | MIT                               | Pseudo-terminals and shell processes, ConPTY on Windows (`terminal`); its Unix dependency `nix` is MIT                                                                                                                                                                                                                            |
| `alacritty_terminal` (with `vte`) (`native` feature)                                                          | Apache-2.0 / Apache-2.0 OR MIT    | Terminal emulation: VT parser, screen grid, scrollback, selection (`terminal`)                                                                                                                                                                                                                                                    |
| `libc` (Unix), `windows-sys` (Windows) (`native` feature)                                                     | MIT OR Apache-2.0                 | Ending a terminal's process group (Unix) and its Job Object (Windows)                                                                                                                                                                                                                                                             |
| `tokio-tungstenite` (no TLS: `connect` feature only), `tungstenite`                                           | MIT / MIT OR Apache-2.0           | WebSocket to Node's inspector on `127.0.0.1` (`cdp-client`); justified over a hand-written WebSocket (framing, masking, close handshake). Transitive, all permissive: `data-encoding` (MIT), `utf-8`, `sha1`, `rand`, `rand_chacha`, `rand_core`, `ppv-lite86`, `zerocopy`, `zerocopy-derive` (BSD-2-Clause OR Apache-2.0 OR MIT) |

## Rust: accepted exceptions

| Crate                                                      | License | Pulled in by                  | Reason                                                                                                                                                                  |
| ---------------------------------------------------------- | ------- | ----------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `cssparser`, `cssparser-macros`, `dtoa-short`, `selectors` | MPL-2.0 | `tauri-utils` → `dom_query`   | Required by Tauri v2 for HTML processing at build time and runtime. Used unmodified; source is available on crates.io, which satisfies MPL-2.0 for binary distribution. |
| `option-ext`                                               | MPL-2.0 | `tauri` → `dirs` → `dirs-sys` | Required by Tauri v2. Used unmodified; same reasoning.                                                                                                                  |

## Rust: accepted advisories

| Advisory          | Crate                             | Reason                                                                   |
| ----------------- | --------------------------------- | ------------------------------------------------------------------------ |
| RUSTSEC-2024-0370 | `proc-macro-error` (unmaintained) | Compile-time only, via gtk3-rs `glib-macros`, which Tauri uses on Linux. |
| RUSTSEC-2024-0436 | `paste` (unmaintained)            | Compile-time only proc macro, via `specta`.                              |

## JavaScript: runtime dependencies (bundled into the app)

| Package                                                                                                                                                                             | License           |
| ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------- |
| `@tauri-apps/api`                                                                                                                                                                   | Apache-2.0 OR MIT |
| `@tauri-apps/plugin-dialog`                                                                                                                                                         | Apache-2.0 OR MIT |
| `@codemirror/view`, `@codemirror/state`, `@codemirror/collab`, `@codemirror/commands`, `@codemirror/language` (folding UI), `@codemirror/autocomplete` (auto-closing brackets only) | MIT               |

## JavaScript: development tools (not distributed)

| Package                                                                          | License           |
| -------------------------------------------------------------------------------- | ----------------- |
| `@tauri-apps/cli`                                                                | Apache-2.0 OR MIT |
| `vite`                                                                           | MIT               |
| `typescript`                                                                     | Apache-2.0        |
| `eslint`, `@eslint/js`, `typescript-eslint`, `eslint-config-prettier`, `globals` | MIT               |
| `prettier`                                                                       | MIT               |
| `vitest`, `happy-dom`                                                            | MIT               |
| `@playwright/test`                                                               | Apache-2.0        |
| `@types/node`                                                                    | MIT               |

## Fonts (bundled into the app)

The fonts are served from our own origin (the CSP forbids remote fonts). Only
the Latin subset is bundled, as WOFF2 files taken unmodified from the
`@fontsource` packages (version 5.3.0, themselves unmodified conversions of
the upstream releases) and declared in `src/styles/tokens.css`. Both fonts are
licensed under the SIL Open Font License 1.1, whose full text follows the
table and is also kept next to the files.

| Font                       | Files in `src/assets/fonts/`                                                   | Copyright                                                                                      | License | Used for          |
| -------------------------- | ------------------------------------------------------------------------------ | ---------------------------------------------------------------------------------------------- | ------- | ----------------- |
| Inter (weights 400 to 700) | `inter-latin-{400,500,600,700}-normal.woff2`, license `Inter-OFL.txt`          | Copyright 2016 The Inter Project Authors (https://github.com/rsms/inter)                       | OFL-1.1 | UI text           |
| JetBrains Mono (400, 700)  | `jetbrains-mono-latin-{400,700}-normal.woff2`, license `JetBrainsMono-OFL.txt` | Copyright 2020 The JetBrains Mono Project Authors (https://github.com/JetBrains/JetBrainsMono) | OFL-1.1 | Code and terminal |

The OFL allows bundling and redistribution with software, provided the
copyright notices and the license travel with the fonts, the fonts are not
sold on their own, and a modified font does not use a Reserved Font Name. We
do not modify the fonts. "JetBrains" in the font's name is the name of an
open-source font family under this license, not a product logo, and it is used
only in the CSS `font-family` and in this license notice, never in the UI.

```text
SIL OPEN FONT LICENSE Version 1.1 - 26 February 2007
-----------------------------------------------------------

PREAMBLE
The goals of the Open Font License (OFL) are to stimulate worldwide
development of collaborative font projects, to support the font creation
efforts of academic and linguistic communities, and to provide a free and
open framework in which fonts may be shared and improved in partnership
with others.

The OFL allows the licensed fonts to be used, studied, modified and
redistributed freely as long as they are not sold by themselves. The
fonts, including any derivative works, can be bundled, embedded,
redistributed and/or sold with any software provided that any reserved
names are not used by derivative works. The fonts and derivatives,
however, cannot be released under any other type of license. The
requirement for fonts to remain under this license does not apply
to any document created using the fonts or their derivatives.

DEFINITIONS
"Font Software" refers to the set of files released by the Copyright
Holder(s) under this license and clearly marked as such. This may
include source files, build scripts and documentation.

"Reserved Font Name" refers to any names specified as such after the
copyright statement(s).

"Original Version" refers to the collection of Font Software components as
distributed by the Copyright Holder(s).

"Modified Version" refers to any derivative made by adding to, deleting,
or substituting -- in part or in whole -- any of the components of the
Original Version, by changing formats or by porting the Font Software to a
new environment.

"Author" refers to any designer, engineer, programmer, technical
writer or other person who contributed to the Font Software.

PERMISSION & CONDITIONS
Permission is hereby granted, free of charge, to any person obtaining
a copy of the Font Software, to use, study, copy, merge, embed, modify,
redistribute, and sell modified and unmodified copies of the Font
Software, subject to the following conditions:

1) Neither the Font Software nor any of its individual components,
in Original or Modified Versions, may be sold by itself.

2) Original or Modified Versions of the Font Software may be bundled,
redistributed and/or sold with any software, provided that each copy
contains the above copyright notice and this license. These can be
included either as stand-alone text files, human-readable headers or
in the appropriate machine-readable metadata fields within text or
binary files as long as those fields can be easily viewed by the user.

3) No Modified Version of the Font Software may use the Reserved Font
Name(s) unless explicit written permission is granted by the corresponding
Copyright Holder. This restriction only applies to the primary font name as
presented to the users.

4) The name(s) of the Copyright Holder(s) or the Author(s) of the Font
Software shall not be used to promote, endorse or advertise any
Modified Version, except to acknowledge the contribution(s) of the
Copyright Holder(s) and the Author(s) or with their explicit written
permission.

5) The Font Software, modified or unmodified, in part or in whole,
must be distributed entirely under this license, and must not be
distributed under any other license. The requirement for fonts to
remain under this license does not apply to any document created
using the Font Software.

TERMINATION
This license becomes null and void if any of the above conditions are
not met.

DISCLAIMER
THE FONT SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND,
EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO ANY WARRANTIES OF
MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT
OF COPYRIGHT, PATENT, TRADEMARK, OR OTHER RIGHT. IN NO EVENT SHALL THE
COPYRIGHT HOLDER BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY,
INCLUDING ANY GENERAL, SPECIAL, INDIRECT, INCIDENTAL, OR CONSEQUENTIAL
DAMAGES, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING
FROM, OUT OF THE USE OR INABILITY TO USE THE FONT SOFTWARE OR FROM
OTHER DEALINGS IN THE FONT SOFTWARE.
```

## Artwork

The application icon (`docs/media/app-icon.svg` and the generated files in
`src-tauri/icons/`) is original artwork made for this project, licensed with
the project under Apache-2.0.
