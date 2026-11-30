//! The parsed form of an `.http` file.

use std::fmt;

/// How serious a [`Diagnostic`] is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    /// The request it belongs to is not returned.
    Error,
    /// Something was ignored; the request is returned.
    Warning,
}

/// A problem found while parsing, with the line it is on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    /// One-based line number.
    pub line: u32,
    /// Error or warning.
    pub severity: Severity,
    /// What is wrong, in a sentence.
    pub message: String,
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let kind = match self.severity {
            Severity::Error => "error",
            Severity::Warning => "warning",
        };
        write!(f, "line {}: {kind}: {}", self.line, self.message)
    }
}

/// A file variable: `@name = value`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Variable {
    /// The name, without `@`.
    pub name: String,
    /// The value as written (it may use `{{other}}`).
    pub value: String,
    /// One-based line of the definition.
    pub line: u32,
}

/// A request header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Header {
    /// The name as written.
    pub name: String,
    /// The value as written, trimmed.
    pub value: String,
    /// One-based line.
    pub line: u32,
}

/// A `# @flag value` comment other than `@name`, kept for later tasks
/// (`@no-redirect`, `@no-cookie-jar`, ...).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Directive {
    /// The flag, without `@`.
    pub name: String,
    /// What follows it, if anything.
    pub value: Option<String>,
    /// One-based line.
    pub line: u32,
}

/// A piece of a request body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BodyPart {
    /// Literal text (lines joined with `\n`, no trailing newline).
    Text {
        /// The text, variables not yet replaced.
        text: String,
        /// One-based line of its first line.
        line: u32,
    },
    /// `< path` or `<@ path`: the content of a file.
    File {
        /// The path as written (relative to the `.http` file).
        path: String,
        /// `<@`: variables in the file are replaced too.
        substitute: bool,
        /// One-based line.
        line: u32,
    },
}

/// One request of the file, as written (no variable replaced yet).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    /// `# @name`, for requests that refer to one another.
    pub name: Option<String>,
    /// The text after `###` on the line that started the request.
    pub title: Option<String>,
    /// `# @flag` comments other than `@name`.
    pub directives: Vec<Directive>,
    /// The method, upper case (`GET` when the line has only a URL).
    pub method: String,
    /// The URL as written, continuation lines joined.
    pub url: String,
    /// `HTTP/1.1` and the like, if given.
    pub version: Option<String>,
    /// The headers in order.
    pub headers: Vec<Header>,
    /// The body in order; empty for no body.
    pub body: Vec<BodyPart>,
    /// One-based line of the request line.
    pub line: u32,
    /// First line of the block: the `###` line, or the first comment.
    pub first_line: u32,
    /// Last line with content in the block.
    pub last_line: u32,
    /// How many of [`HttpFile::variables`] are defined before this request.
    pub variables_before: usize,
}

/// A parsed file.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct HttpFile {
    /// The requests that parsed without an error, in file order.
    pub requests: Vec<Request>,
    /// Every `@name = value`, in file order.
    pub variables: Vec<Variable>,
    /// Errors and warnings, in line order.
    pub diagnostics: Vec<Diagnostic>,
}

impl HttpFile {
    /// Whether any diagnostic is an error.
    pub fn has_errors(&self) -> bool {
        self.diagnostics
            .iter()
            .any(|d| d.severity == Severity::Error)
    }

    /// The errors only.
    pub fn errors(&self) -> impl Iterator<Item = &Diagnostic> {
        self.diagnostics
            .iter()
            .filter(|d| d.severity == Severity::Error)
    }

    /// The variables a request can use: those defined before it.
    pub fn variables_for(&self, request: &Request) -> &[Variable] {
        let end = request.variables_before.min(self.variables.len());
        self.variables.get(..end).unwrap_or(&[])
    }

    /// The request named `name` (`# @name name`).
    pub fn request_named(&self, name: &str) -> Option<&Request> {
        self.requests
            .iter()
            .find(|request| request.name.as_deref() == Some(name))
    }

    /// The request whose block contains the one-based `line` (what a gutter
    /// icon or "run request at the caret" needs).
    pub fn request_at_line(&self, line: u32) -> Option<&Request> {
        self.requests
            .iter()
            .find(|request| request.first_line <= line && line <= request.last_line)
    }
}
