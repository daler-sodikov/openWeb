//! Core integration tests in one test binary (each file is a module), so
//! the core is linked once instead of once per file. The real
//! TypeScript-server tests (`lsp_real*.rs`) stay separate binaries: they
//! are slow and timing-sensitive, and would otherwise run in parallel with
//! everything here.

mod bookmarks;
mod cleanup;
mod debug;
mod git;
mod git_graph;
mod git_remote;
mod git_stash;
mod http_lang;

mod history;
mod http;
mod lsp_fake;
mod m2;
mod m2b;
mod package_commands;
mod packages;
mod runs;
mod session;
mod terminal;
mod todo;
