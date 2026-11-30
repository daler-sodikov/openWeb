//! The line-by-line parser. One chunk is the text between two `###` lines.

use std::collections::HashMap;

use crate::model::{
    BodyPart, Diagnostic, Directive, Header, HttpFile, Request, Severity, Variable,
};

/// Methods accepted on a request line: HTTP's, and WebDAV's.
pub(crate) const METHODS: &[&str] = &[
    "GET",
    "HEAD",
    "POST",
    "PUT",
    "DELETE",
    "PATCH",
    "OPTIONS",
    "TRACE",
    "CONNECT",
    "PROPFIND",
    "PROPPATCH",
    "MKCOL",
    "COPY",
    "MOVE",
    "LOCK",
    "UNLOCK",
    "REPORT",
    "SEARCH",
    "PURGE",
    "LINK",
    "UNLINK",
];

/// What follows a URL-looking first word.
const URL_PREFIXES: &[&str] = &["http://", "https://", "ws://", "wss://", "/", "{{"];

/// Parses the text of an `.http` file. Never panics; problems are in
/// [`HttpFile::diagnostics`] with their line numbers.
pub fn parse(text: &str) -> HttpFile {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut parser = Parser::default();
    for (index, raw) in text.lines().enumerate() {
        let number = u32::try_from(index.saturating_add(1)).unwrap_or(u32::MAX);
        parser.feed(number, raw);
    }
    parser.finish()
}

/// A request while it is being read.
#[derive(Default)]
struct Building {
    method: String,
    url: String,
    version: Option<String>,
    headers: Vec<Header>,
    body: Vec<BodyPart>,
    line: u32,
    in_body: bool,
    /// Blank lines seen since the last body text: kept only between texts.
    blank_run: usize,
    /// Inside a `> {% ... %}` script that is being skipped.
    skipping_script: bool,
    variables_before: usize,
}

/// The text between two `###` lines.
#[derive(Default)]
struct Chunk {
    first_line: Option<u32>,
    last_line: u32,
    title: Option<String>,
    name: Option<(String, u32)>,
    directives: Vec<Directive>,
    request: Option<Building>,
    /// An error was reported: the rest of the chunk is skipped.
    broken: bool,
}

/// Where in a request the parser is.
enum State {
    Preamble,
    Headers,
    Body,
}

#[derive(Default)]
struct Parser {
    variables: Vec<Variable>,
    requests: Vec<Request>,
    diagnostics: Vec<Diagnostic>,
    names: HashMap<String, u32>,
    chunk: Chunk,
}

impl Parser {
    fn error(&mut self, line: u32, message: String) {
        self.diagnostics.push(Diagnostic {
            line,
            severity: Severity::Error,
            message,
        });
    }

    fn warning(&mut self, line: u32, message: String) {
        self.diagnostics.push(Diagnostic {
            line,
            severity: Severity::Warning,
            message,
        });
    }

    /// Records a line with content: the block's first and last line.
    fn touch(&mut self, line: u32) {
        if self.chunk.first_line.is_none() {
            self.chunk.first_line = Some(line);
        }
        self.chunk.last_line = line;
    }

    fn feed(&mut self, line: u32, raw: &str) {
        if raw.starts_with("###") {
            self.finish_chunk();
            let title = raw.trim_start_matches('#').trim();
            self.chunk.first_line = Some(line);
            self.chunk.last_line = line;
            if !title.is_empty() {
                self.chunk.title = Some(title.to_owned());
            }
            return;
        }
        let state = match self.chunk.request.as_ref() {
            None => State::Preamble,
            Some(request) if request.in_body => State::Body,
            Some(_) => State::Headers,
        };
        match state {
            State::Preamble => self.feed_preamble(line, raw),
            State::Headers => self.feed_headers(line, raw),
            State::Body => self.feed_body(line, raw),
        }
    }

    /// Before the request line: comments, directives, variables, the request line.
    fn feed_preamble(&mut self, line: u32, raw: &str) {
        let text = raw.trim();
        if text.is_empty() {
            return;
        }
        self.touch(line);
        if let Some(comment) = comment_text(text) {
            self.directive(line, comment);
            return;
        }
        if let Some(rest) = text.strip_prefix('@') {
            self.variable(line, rest);
            return;
        }
        let variables_before = self.variables.len();
        match parse_request_line(text) {
            Ok((method, url, version)) => {
                self.chunk.request = Some(Building {
                    method,
                    url,
                    version,
                    line,
                    variables_before,
                    ..Building::default()
                });
            }
            Err(message) => {
                self.error(line, message);
                // Headers and body of this request are skipped without more errors.
                self.chunk.broken = true;
                self.chunk.request = Some(Building {
                    line,
                    ..Building::default()
                });
            }
        }
    }

    /// `# @name x` and `# @flag value`; anything else after `#` is a comment.
    fn directive(&mut self, line: u32, comment: &str) {
        let Some(directive) = comment.strip_prefix('@') else {
            return;
        };
        let (key, value) = match directive.split_once(char::is_whitespace) {
            Some((key, value)) => (key, value.trim()),
            None => (directive, ""),
        };
        if key.is_empty() {
            return;
        }
        if key != "name" {
            self.chunk.directives.push(Directive {
                name: key.to_owned(),
                value: (!value.is_empty()).then(|| value.to_owned()),
                line,
            });
            return;
        }
        if !is_name(value) {
            self.error(
                line,
                "@name needs a name made of letters, digits, '_', '-' and '.'".to_owned(),
            );
        } else if self.chunk.name.is_some() {
            self.error(line, "@name is given twice for one request".to_owned());
        } else {
            self.chunk.name = Some((value.to_owned(), line));
        }
    }

    /// `@name = value` (the `@` is already taken off).
    fn variable(&mut self, line: u32, rest: &str) {
        let Some((name, value)) = rest.split_once('=') else {
            self.error(
                line,
                format!(
                    "a variable is written '@name = value', found '@{}'",
                    clip(rest)
                ),
            );
            return;
        };
        let name = name.trim();
        if !is_name(name) {
            self.error(
                line,
                format!(
                    "'{}' is not a variable name (letters, digits, '_', '-', '.')",
                    clip(name)
                ),
            );
            return;
        }
        self.variables.push(Variable {
            name: name.to_owned(),
            value: value.trim().to_owned(),
            line,
        });
    }

    /// After the request line, before the first blank line.
    fn feed_headers(&mut self, line: u32, raw: &str) {
        if self.chunk.broken {
            return;
        }
        let text = raw.trim();
        if !text.is_empty() {
            self.touch(line);
        }
        let outcome: Result<(), String> = {
            let Some(request) = self.chunk.request.as_mut() else {
                return;
            };
            if text.is_empty() {
                request.in_body = true;
                Ok(())
            } else if comment_text(text).is_some() {
                Ok(())
            } else if request.headers.is_empty()
                && raw.starts_with(char::is_whitespace)
                && (text.starts_with('?') || text.starts_with('&'))
            {
                request.url.push_str(text);
                Ok(())
            } else {
                parse_header(text).map(|(name, value)| {
                    request.headers.push(Header { name, value, line });
                })
            }
        };
        if let Err(message) = outcome {
            self.error(line, message);
            self.chunk.broken = true;
        }
    }

    /// After the blank line: text, `< file` lines, ignored response handlers.
    fn feed_body(&mut self, line: u32, raw: &str) {
        if self.chunk.broken {
            return;
        }
        let skipping = self
            .chunk
            .request
            .as_ref()
            .is_some_and(|request| request.skipping_script);
        if skipping {
            self.touch(line);
            if raw.contains("%}")
                && let Some(request) = self.chunk.request.as_mut()
            {
                request.skipping_script = false;
            }
            return;
        }
        if raw.trim().is_empty() {
            if let Some(request) = self.chunk.request.as_mut() {
                request.blank_run = request.blank_run.saturating_add(1);
            }
            return;
        }
        self.touch(line);

        if raw.starts_with('>') {
            self.warning(
                line,
                "response handlers ('> ...' and '>> ...') are not supported and are ignored"
                    .to_owned(),
            );
            let opens_script =
                raw.trim_start_matches('>').trim_start().starts_with("{%") && !raw.contains("%}");
            if let Some(request) = self.chunk.request.as_mut() {
                request.blank_run = 0;
                request.skipping_script = opens_script;
            }
            return;
        }

        if let Some((path, substitute)) = file_reference(raw) {
            if path.is_empty() {
                self.error(line, "a file reference needs a path: '< ./file'".to_owned());
                self.chunk.broken = true;
                return;
            }
            if let Some(request) = self.chunk.request.as_mut() {
                request.blank_run = 0;
                request.body.push(BodyPart::File {
                    path,
                    substitute,
                    line,
                });
            }
            return;
        }

        let Some(request) = self.chunk.request.as_mut() else {
            return;
        };
        let blanks = std::mem::take(&mut request.blank_run);
        match request.body.last_mut() {
            Some(BodyPart::Text { text, .. }) => {
                for _ in 0..blanks {
                    text.push('\n');
                }
                text.push('\n');
                text.push_str(raw);
            }
            // Blank lines before the first text or after a file are dropped.
            _ => request.body.push(BodyPart::Text {
                text: raw.to_owned(),
                line,
            }),
        }
    }

    /// Ends the current chunk: turns what was read into a request, or into an error.
    fn finish_chunk(&mut self) {
        let chunk = std::mem::take(&mut self.chunk);
        let Some(building) = chunk.request else {
            if let Some((name, line)) = chunk.name {
                self.error(line, format!("@name '{name}' is not followed by a request"));
            }
            return;
        };
        if chunk.broken {
            return;
        }
        if let Some((name, line)) = &chunk.name {
            if let Some(first) = self.names.get(name).copied() {
                self.error(
                    *line,
                    format!("the request name '{name}' is already used on line {first}"),
                );
                return;
            }
            self.names.insert(name.clone(), *line);
        }
        self.requests.push(Request {
            name: chunk.name.map(|(name, _)| name),
            title: chunk.title,
            directives: chunk.directives,
            method: building.method,
            url: building.url,
            version: building.version,
            headers: building.headers,
            body: building.body,
            line: building.line,
            first_line: chunk.first_line.unwrap_or(building.line),
            last_line: chunk.last_line.max(building.line),
            variables_before: building.variables_before,
        });
    }

    fn finish(mut self) -> HttpFile {
        self.finish_chunk();
        self.diagnostics.sort_by_key(|diagnostic| diagnostic.line);
        HttpFile {
            requests: self.requests,
            variables: self.variables,
            diagnostics: self.diagnostics,
        }
    }
}

/// The text of a `#` or `//` comment, trimmed.
fn comment_text(text: &str) -> Option<&str> {
    text.strip_prefix("//")
        .or_else(|| text.strip_prefix('#'))
        .map(str::trim)
}

/// A request or variable name: letters, digits, `_`, `-`, `.`.
fn is_name(text: &str) -> bool {
    !text.is_empty()
        && text
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.'))
}

/// At most 60 characters of `text`, for messages.
fn clip(text: &str) -> String {
    let mut shown: String = text.chars().take(60).collect();
    if text.chars().nth(60).is_some() {
        shown.push('…');
    }
    shown
}

fn looks_like_url(word: &str) -> bool {
    URL_PREFIXES.iter().any(|prefix| word.starts_with(prefix))
}

pub(crate) fn is_method(word: &str) -> bool {
    METHODS.contains(&word)
}

pub(crate) fn is_version(word: &str) -> bool {
    word.strip_prefix("HTTP/").is_some_and(|rest| {
        !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit() || c == '.')
    })
}

/// `(method, url, version)` of a request line.
fn parse_request_line(line: &str) -> Result<(String, String, Option<String>), String> {
    let parts: Vec<&str> = line.split_whitespace().collect();
    let unknown = |method: &str| {
        if looks_like_url(method) {
            format!("expected 'METHOD URL', found '{}'", clip(line))
        } else if method.chars().all(|c| c.is_ascii_uppercase()) {
            format!("unknown method '{}'", clip(method))
        } else {
            format!(
                "unknown method '{}' (a method is upper case, like GET)",
                clip(method)
            )
        }
    };
    match parts.as_slice() {
        [url] if looks_like_url(url) => Ok(("GET".to_owned(), (*url).to_owned(), None)),
        [_] => Err(format!(
            "expected a request line ('METHOD URL'), found '{}'",
            clip(line)
        )),
        [method, url] if is_method(method) => {
            Ok(((*method).to_owned(), (*url).to_owned(), None))
        }
        [url, version] if looks_like_url(url) && is_version(version) => Ok((
            "GET".to_owned(),
            (*url).to_owned(),
            Some((*version).to_owned()),
        )),
        [method, _] => Err(unknown(method)),
        [method, url, version] => {
            if !is_method(method) {
                Err(unknown(method))
            } else if !is_version(version) {
                Err(format!(
                    "expected an HTTP version like HTTP/1.1, found '{}'",
                    clip(version)
                ))
            } else {
                Ok((
                    (*method).to_owned(),
                    (*url).to_owned(),
                    Some((*version).to_owned()),
                ))
            }
        }
        _ => Err(
            "a request line has at most three parts: METHOD URL HTTP/version (no spaces in the URL)"
                .to_owned(),
        ),
    }
}

/// `Name: value`; the name is an HTTP token.
fn parse_header(text: &str) -> Result<(String, String), String> {
    let invalid = || format!("invalid header '{}': expected 'Name: value'", clip(text));
    let (name, value) = text.split_once(':').ok_or_else(invalid)?;
    let name = name.trim();
    let token = !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "!#$%&'*+-.^_`|~".contains(c));
    if !token {
        return Err(invalid());
    }
    Ok((name.to_owned(), value.trim().to_owned()))
}

/// `< path`, `<@ path` and `<@encoding path` at the start of a body line:
/// `(path, substitute)`. A line such as `<html>` is text, not a reference.
fn file_reference(raw: &str) -> Option<(String, bool)> {
    let rest = raw.strip_prefix('<')?;
    if let Some(after) = rest.strip_prefix('@') {
        // `<@ path` or `<@utf-8 path`: an optional encoding word, then the path.
        let path = if after.starts_with(char::is_whitespace) {
            after.trim()
        } else {
            after
                .split_once(char::is_whitespace)
                .map_or("", |(_, path)| path.trim())
        };
        return Some((path.to_owned(), true));
    }
    if rest.starts_with(char::is_whitespace) {
        return Some((rest.trim().to_owned(), false));
    }
    None
}
