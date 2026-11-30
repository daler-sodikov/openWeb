//! What an editor needs from an `.http` file besides highlighting: completion,
//! go to definition and diagnostics.
//!
//! Pure logic: the caller passes the text of the document and the text of the
//! environment files next to it. Values of environment variables are never
//! read or returned, only their names and where they are written, because the
//! private environment file may hold secrets and these answers end up on screen.

use std::collections::BTreeMap;

use crate::env::SHARED_ENVIRONMENT;
use crate::lex::{Line, LineKind, Scan, Section, scan};
use crate::model::{HttpFile, Severity, Variable};
use crate::parse::{METHODS, parse};

/// The dynamic variables that are replaced when a request is sent. Other
/// `{{$name}}` stay unresolved, so they are reported.
pub const DYNAMIC_VARIABLES: &[&str] = &["$timestamp"];

/// Header names offered after the request line.
const HEADER_NAMES: &[&str] = &[
    "Accept",
    "Accept-Charset",
    "Accept-Encoding",
    "Accept-Language",
    "Access-Control-Request-Headers",
    "Access-Control-Request-Method",
    "Authorization",
    "Cache-Control",
    "Connection",
    "Content-Disposition",
    "Content-Encoding",
    "Content-Language",
    "Content-Length",
    "Content-Type",
    "Cookie",
    "DNT",
    "Date",
    "ETag",
    "Expect",
    "Forwarded",
    "From",
    "Host",
    "If-Match",
    "If-Modified-Since",
    "If-None-Match",
    "If-Range",
    "If-Unmodified-Since",
    "Origin",
    "Pragma",
    "Prefer",
    "Range",
    "Referer",
    "TE",
    "Upgrade",
    "User-Agent",
    "X-API-Key",
    "X-Correlation-ID",
    "X-Forwarded-For",
    "X-Forwarded-Host",
    "X-Forwarded-Proto",
    "X-Request-ID",
    "X-Requested-With",
];

/// Which environment file a variable is written in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum EnvFileKind {
    /// `http-client.env.json`.
    Shared,
    /// `http-client.private.env.json`.
    Private,
}

/// The text of one environment file.
#[derive(Debug, Clone, Copy)]
pub struct EnvText<'a> {
    /// Which file it is.
    pub kind: EnvFileKind,
    /// Its text (it may be broken: what can be read is used).
    pub text: &'a str,
}

/// What the answers depend on besides the document itself.
#[derive(Debug, Clone, Copy, Default)]
pub struct LangContext<'a> {
    /// The environment files next to the document.
    pub env_files: &'a [EnvText<'a>],
    /// The environment requests are sent in. Without one, a variable counts
    /// as defined if any environment defines it.
    pub active_environment: Option<&'a str>,
}

/// Where an environment variable is written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnvKey {
    /// The file.
    pub file: EnvFileKind,
    /// The environment (`$shared` for variables of all of them).
    pub environment: String,
    /// The variable.
    pub name: String,
    /// Zero-based line of the name.
    pub line: u32,
    /// Zero-based UTF-16 column of the first character of the name.
    pub column: u32,
}

fn utf16_len(text: &str) -> u32 {
    u32::try_from(text.encode_utf16().count()).unwrap_or(u32::MAX)
}

/// The variable names of an environment file with their positions, read
/// without validating the file (a half-typed file still gives its names).
/// Values are skipped.
pub fn env_keys(text: &str, file: EnvFileKind) -> Vec<EnvKey> {
    let bytes = text.as_bytes();
    let mut keys = Vec::new();
    let mut depth = 0_usize;
    let mut environment: Option<String> = None;
    let mut line = 0_u32;
    let mut line_start = 0_usize;
    let mut index = 0;
    while let Some(&byte) = bytes.get(index) {
        match byte {
            b'\n' => {
                line = line.saturating_add(1);
                line_start = index + 1;
            }
            b'{' | b'[' => depth += 1,
            b'}' | b']' => depth = depth.saturating_sub(1),
            b'"' => {
                let start = index + 1;
                let mut end = start;
                while let Some(&inner) = bytes.get(end) {
                    if inner == b'\\' {
                        end += 2;
                        continue;
                    }
                    if inner == b'"' || inner == b'\n' {
                        break;
                    }
                    end += 1;
                }
                let end = end.min(bytes.len());
                let after = text
                    .get(end..)
                    .and_then(|rest| rest.strip_prefix('"'))
                    .unwrap_or("")
                    .trim_start();
                if after.starts_with(':')
                    && let Some(raw) = text.get(start..end)
                {
                    let name = serde_json::from_str::<String>(&format!("\"{raw}\""))
                        .unwrap_or_else(|_| raw.to_owned());
                    if depth == 1 {
                        environment = Some(name);
                    } else if depth == 2
                        && let Some(environment) = &environment
                    {
                        keys.push(EnvKey {
                            file,
                            environment: environment.clone(),
                            name,
                            line,
                            column: utf16_len(text.get(line_start..start).unwrap_or("")),
                        });
                    }
                }
                index = end;
            }
            _ => {}
        }
        index += 1;
    }
    keys
}

/// The variables of the environment files that apply: those of the active
/// environment and of `$shared`, or all of them without an active one.
fn visible_keys(context: &LangContext<'_>) -> Vec<EnvKey> {
    context
        .env_files
        .iter()
        .flat_map(|file| env_keys(file.text, file.kind))
        .filter(|key| match context.active_environment {
            Some(active) => key.environment == active || key.environment == SHARED_ENVIRONMENT,
            None => true,
        })
        .collect()
}

/// The file variables a reference on `line` can use.
fn file_variables_before(file: &HttpFile, line: u32) -> impl Iterator<Item = &Variable> {
    let boundary = file
        .request_at_line(line)
        .map_or(line, |request| request.line);
    file.variables
        .iter()
        .filter(move |variable| variable.line < boundary)
}

/// What kind of thing a completion item is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompletionKind {
    /// A `{{variable}}`.
    Variable,
    /// A request method.
    Method,
    /// A header name.
    Property,
}

/// One completion item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompletionEntry {
    /// What the list shows.
    pub label: String,
    /// Its kind.
    pub kind: CompletionKind,
    /// Where it comes from, in a few words.
    pub detail: Option<String>,
    /// What replaces the typed prefix when it is accepted.
    pub insert: String,
}

/// Completion items and where the text they replace starts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Completions {
    /// Byte offset of the start of the typed prefix.
    pub from: usize,
    /// The items, unordered (the caller ranks them against the prefix).
    pub items: Vec<CompletionEntry>,
}

/// The line the caret is on; a caret after a final line break is on a line
/// that is not in the scan yet.
fn caret_line(scan: &Scan, text: &str, offset: usize) -> (Line, u32) {
    let count = u32::try_from(scan.lines.len()).unwrap_or(u32::MAX);
    let at_new_line = offset >= text.len() && (text.is_empty() || text.ends_with('\n'));
    if !at_new_line
        && let Some(index) = scan.line_at(offset)
        && let Some(line) = scan.lines.get(index)
    {
        let number = u32::try_from(index).unwrap_or(u32::MAX).saturating_add(1);
        return (*line, number);
    }
    (
        Line {
            start: text.len(),
            end: text.len(),
            kind: LineKind::Blank,
            section: scan.end_section,
        },
        count.saturating_add(1),
    )
}

/// The largest char boundary of `text` that is at most `offset`.
fn floor_boundary(text: &str, offset: usize) -> usize {
    let mut offset = offset.min(text.len());
    while !text.is_char_boundary(offset) {
        offset -= 1;
    }
    offset
}

fn is_name_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | '$')
}

/// Completion at byte `offset`: variables inside `{{ }}`, methods on the
/// request line, header names in the headers. `None` where there is nothing to
/// offer.
pub fn complete(text: &str, offset: usize, context: &LangContext<'_>) -> Option<Completions> {
    let offset = floor_boundary(text, offset);
    let scan = scan(text);
    let (line, number) = caret_line(&scan, text, offset);
    let offset = offset.clamp(line.start, line.end.max(line.start));
    let before = text.get(line.start..offset)?;
    let after = text.get(offset..line.end.max(offset)).unwrap_or("");

    let may_hold_variables = !matches!(
        line.kind,
        LineKind::Comment | LineKind::Separator | LineKind::Handler
    );
    if may_hold_variables
        && let Some(open) = before.rfind("{{")
        && !before[open + 2..].contains("}}")
    {
        let prefix = before[open + 2..].trim_start();
        if !prefix.chars().all(is_name_char) {
            return None;
        }
        // Braces after the rest of the name (the caret is inside a reference
        // that is already closed) are not added a second time.
        let close = if after
            .trim_start_matches(is_name_char)
            .trim_start()
            .starts_with("}}")
        {
            ""
        } else {
            "}}"
        };
        return Some(Completions {
            from: offset - prefix.len(),
            items: variable_items(text, number, context, close),
        });
    }

    let prefix = before.trim_start();
    if prefix.contains(char::is_whitespace) {
        return None;
    }
    let from = offset - prefix.len();
    let request_line_position = line.section == Section::Preamble
        && matches!(line.kind, LineKind::RequestLine | LineKind::Blank);
    if request_line_position {
        let items = METHODS
            .iter()
            .map(|method| CompletionEntry {
                label: (*method).to_owned(),
                kind: CompletionKind::Method,
                detail: None,
                insert: format!("{method} "),
            })
            .collect();
        return Some(Completions { from, items });
    }
    let header_position = line.section == Section::Headers
        && matches!(line.kind, LineKind::Header | LineKind::Blank)
        && !prefix.contains(':');
    if header_position {
        let items = HEADER_NAMES
            .iter()
            .map(|name| CompletionEntry {
                label: (*name).to_owned(),
                kind: CompletionKind::Property,
                detail: None,
                insert: format!("{name}: "),
            })
            .collect();
        return Some(Completions { from, items });
    }
    None
}

/// The variables usable on `line`: the file's, the environment's, dynamic ones.
fn variable_items(
    text: &str,
    line: u32,
    context: &LangContext<'_>,
    close: &str,
) -> Vec<CompletionEntry> {
    let file = parse(text);
    let mut items: BTreeMap<String, String> = BTreeMap::new();
    for variable in file_variables_before(&file, line) {
        items.insert(variable.name.clone(), "file variable".to_owned());
    }
    let mut environments: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for key in visible_keys(context) {
        let list = environments.entry(key.name).or_default();
        if !list.contains(&key.environment) {
            list.push(key.environment);
        }
    }
    for (name, list) in environments {
        // A file variable of the same name wins when the request is sent.
        items.entry(name).or_insert_with(|| {
            let shown: Vec<&str> = list
                .iter()
                .take(3)
                .map(|environment| {
                    if environment == SHARED_ENVIRONMENT {
                        "all environments"
                    } else {
                        environment.as_str()
                    }
                })
                .collect();
            let more = if list.len() > 3 { ", …" } else { "" };
            format!("environment: {}{more}", shown.join(", "))
        });
    }
    for name in DYNAMIC_VARIABLES {
        items
            .entry((*name).to_owned())
            .or_insert_with(|| "dynamic variable".to_owned());
    }
    items
        .into_iter()
        .map(|(name, detail)| CompletionEntry {
            insert: format!("{name}{close}"),
            label: name,
            kind: CompletionKind::Variable,
            detail: Some(detail),
        })
        .collect()
}

/// Where a `{{variable}}` is defined.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Definition {
    /// `@name = value` in the same document.
    File {
        /// Zero-based line.
        line: u32,
        /// Zero-based UTF-16 column of the name.
        column: u32,
    },
    /// A variable of an environment file.
    Environment {
        /// The file.
        file: EnvFileKind,
        /// The environment that defines it.
        environment: String,
        /// Zero-based line of the name.
        line: u32,
        /// Zero-based UTF-16 column of the name.
        column: u32,
    },
}

/// Where the variable under byte `offset` is defined: the file's own
/// `@name` (it wins when a request is sent), else the environment's.
pub fn definition(text: &str, offset: usize, context: &LangContext<'_>) -> Vec<Definition> {
    let offset = floor_boundary(text, offset);
    let scan = scan(text);
    let Some(reference) = scan
        .references
        .iter()
        .find(|reference| reference.open <= offset && offset <= reference.close)
    else {
        return Vec::new();
    };
    let file = parse(text);
    if let Some(variable) = file_variables_before(&file, reference.line)
        .filter(|variable| variable.name == reference.name)
        .last()
    {
        let row = variable.line.saturating_sub(1);
        let column = text
            .lines()
            .nth(usize::try_from(row).unwrap_or(usize::MAX))
            .map_or(0, |line| {
                let indent = line.len() - line.trim_start().len();
                utf16_len(&line[..indent]) + 1
            });
        return vec![Definition::File { line: row, column }];
    }
    let matching: Vec<EnvKey> = visible_keys(context)
        .into_iter()
        .filter(|key| key.name == reference.name)
        .collect();
    let ordered: Vec<EnvKey> = match context.active_environment {
        // The same order the values are merged in: the environment beats
        // `$shared`, the private file beats the shared one.
        Some(active) => [
            (EnvFileKind::Private, active),
            (EnvFileKind::Shared, active),
            (EnvFileKind::Private, SHARED_ENVIRONMENT),
            (EnvFileKind::Shared, SHARED_ENVIRONMENT),
        ]
        .iter()
        .filter_map(|(kind, environment)| {
            matching
                .iter()
                .find(|key| key.file == *kind && key.environment == *environment)
                .cloned()
        })
        .take(1)
        .collect(),
        None => matching,
    };
    ordered
        .into_iter()
        .map(|key| Definition::Environment {
            file: key.file,
            environment: key.environment,
            line: key.line,
            column: key.column,
        })
        .collect()
}

/// A problem in the text, as byte offsets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LangDiagnostic {
    /// Start byte.
    pub start: usize,
    /// End byte.
    pub end: usize,
    /// How serious it is.
    pub severity: Severity,
    /// What is wrong, in a sentence.
    pub message: String,
}

/// The parser's errors and warnings, and every `{{variable}}` that nothing
/// defines.
pub fn diagnose(text: &str, context: &LangContext<'_>) -> Vec<LangDiagnostic> {
    let scan = scan(text);
    let file = parse(text);
    let mut out = Vec::new();
    for diagnostic in &file.diagnostics {
        let index = usize::try_from(diagnostic.line.saturating_sub(1)).unwrap_or(usize::MAX);
        let Some(line) = scan.lines.get(index) else {
            continue;
        };
        let content = text.get(line.start..line.end).unwrap_or("");
        let lead = content.len() - content.trim_start().len();
        out.push(LangDiagnostic {
            start: line.start + lead,
            end: line.start + content.trim_end().len().max(lead),
            severity: diagnostic.severity,
            message: diagnostic.message.clone(),
        });
    }
    let keys = visible_keys(context);
    for reference in &scan.references {
        let (start, end) = if reference.name.is_empty() {
            (reference.open, reference.close)
        } else {
            (reference.name_start, reference.name_end)
        };
        let message = if reference.name.is_empty() {
            "Empty variable reference".to_owned()
        } else if reference.name.starts_with('$') {
            if DYNAMIC_VARIABLES.contains(&reference.name.as_str()) {
                continue;
            }
            format!(
                "Unsupported dynamic variable '{}' (it stays unresolved when the request is sent)",
                reference.name
            )
        } else if file_variables_before(&file, reference.line)
            .any(|variable| variable.name == reference.name)
            || keys.iter().any(|key| key.name == reference.name)
        {
            continue;
        } else {
            let mut elsewhere: Vec<String> = context
                .env_files
                .iter()
                .flat_map(|file| env_keys(file.text, file.kind))
                .filter(|key| key.name == reference.name)
                .map(|key| key.environment)
                .collect();
            elsewhere.sort();
            elsewhere.dedup();
            match (context.active_environment, elsewhere.is_empty()) {
                (Some(active), false) => format!(
                    "Variable '{}' is not defined in the environment '{active}' (defined in: {})",
                    reference.name,
                    elsewhere.join(", ")
                ),
                _ => format!("Undefined variable '{}'", reference.name),
            }
        };
        out.push(LangDiagnostic {
            start,
            end,
            severity: Severity::Warning,
            message,
        });
    }
    out.sort_by_key(|diagnostic| (diagnostic.start, diagnostic.end));
    out
}
