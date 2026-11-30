//! Parser for `.http` and `.rest` files (`docs/ROADMAP.md`, P3R, HTTP-1).
//!
//! Parsing is pure logic: the caller hands over text (the `.http` file, the two
//! environment files) and gets a model back. Only [`execute`] opens a socket
//! (and reads `< file` bodies), and only when the caller calls it.
//!
//! # The syntax
//!
//! ```text
//! @host = https://api.example.com        # file variable
//!
//! ### Log in                              # starts a request; the text is its title
//! # @name login                          # a name other requests can refer to
//! POST {{host}}/login HTTP/1.1
//! Content-Type: application/json
//!
//! {"user": "{{user}}"}                   # body, up to the next ###
//!
//! ### Upload
//! POST {{host}}/upload
//! Content-Type: text/plain
//!
//! < ./payload.txt                        # body from a file (`<@` also substitutes variables)
//! ```
//!
//! - A line that starts with `###` ends the previous request and starts the
//!   next; the rest of that line is the request's title.
//! - `#` and `//` start a comment before the request line and between the
//!   headers. In a body they are text. `# @name x` names the request; any
//!   other `# @flag value` is kept as a directive.
//! - `@name = value` before a request line defines a variable for that request
//!   and all later ones. `{{name}}` is replaced when a request is resolved.
//! - The request line is `METHOD URL [HTTP/version]`; with only a URL the
//!   method is `GET`. A line after it that starts with white space and `?` or
//!   `&` continues the URL.
//! - Headers are `Name: value` lines up to the first blank line; the body is
//!   everything after it. A body line `< path` (or `<@ path`) is a file.
//! - Response handlers (`> {% ... %}`, `>> file`) are recognised and ignored,
//!   with a warning.
//!
//! A request with a syntax error is not returned (it must never be sent
//! half-parsed); the error carries its line number and parsing goes on with
//! the next `###`. Input of any kind is accepted without a panic.
//!
//! # Variables
//!
//! Environment variables come from `http-client.env.json` and
//! `http-client.private.env.json` ([`Environments`]); variables defined in the
//! file override them. Values may use other variables (up to 16 levels deep; a
//! cycle is unresolved). `{{$name}}` is a dynamic variable (`$uuid`, ...): the
//! caller supplies them, so this crate needs no clock and no randomness.

mod dump;
mod env;
mod lang;
mod lex;

mod exec;
mod model;
mod parse;
mod vars;

pub use dump::dump;
pub use env::{
    ENV_FILE, EnvError, EnvFile, Environment, Environments, PRIVATE_ENV_FILE, SHARED_ENVIRONMENT,
    is_private_env_file, parse_env_file,
};
pub use lang::{
    CompletionEntry, CompletionKind, Completions, DYNAMIC_VARIABLES, Definition, EnvFileKind,
    EnvKey, EnvText, LangContext, LangDiagnostic, complete, definition, diagnose, env_keys,
};
pub use lex::language;

pub use exec::{BodyKind, ExecError, ExecOptions, Hop, Response, ResponseBody, Timings, execute};
pub use model::{BodyPart, Diagnostic, Directive, Header, HttpFile, Request, Severity, Variable};
pub use parse::parse;
pub use vars::{
    DynamicVariables, Expanded, ResolvedBodyPart, ResolvedRequest, Scope, Unresolved, expand,
};
