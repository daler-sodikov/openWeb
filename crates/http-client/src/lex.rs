//! The line structure and the highlighting of `.http` text.
//!
//! One scan follows the same rules as the parser (`parse.rs`): it tracks
//! whether a line is before the request line, in the headers or in the body,
//! and from that gives each line a kind, the highlight spans and every
//! `{{variable}}` reference. It never fails: text that is not valid still gets
//! a best-effort result, which is what an editor needs while the user types.

use ferrule_syntax::{HighlightSpan, LanguageDef, TokenClass};

use crate::parse::{is_method, is_version};

/// Where in a request a line is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Section {
    /// Before the request line.
    Preamble,
    /// After the request line, before the first blank line.
    Headers,
    /// After the blank line.
    Body,
}

/// What a line is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LineKind {
    /// `###` and a title.
    Separator,
    /// `#` or `//` (before the body).
    Comment,
    /// `@name = value`.
    Variable,
    /// `METHOD URL [HTTP/version]`.
    RequestLine,
    /// An indented `?a=b` or `&c=d` line after the request line.
    Continuation,
    /// `Name: value`.
    Header,
    /// Nothing but white space.
    Blank,
    /// A line of the body.
    Body,
    /// `< path` or `<@ path` in the body.
    FileRef,
    /// `> {% ... %}` and `>> file`.
    Handler,
}

/// One line of the text.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Line {
    /// Byte offset of the first character.
    pub start: usize,
    /// Byte offset after the last character (before `\r` and `\n`).
    pub end: usize,
    /// What the line is.
    pub kind: LineKind,
    /// The section the scan was in when it read the line.
    pub section: Section,
}

/// A `{{name}}` in the text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Reference {
    /// The name, trimmed (empty for `{{}}`).
    pub name: String,
    /// Byte offset of `{{`.
    pub open: usize,
    /// Byte offset after `}}`.
    pub close: usize,
    /// Byte offset of the first character of the name.
    pub name_start: usize,
    /// Byte offset after the last character of the name.
    pub name_end: usize,
    /// One-based line.
    pub line: u32,
}

/// Everything one pass finds.
#[derive(Debug)]
pub(crate) struct Scan {
    /// Highlight spans, sorted and not overlapping.
    pub spans: Vec<HighlightSpan>,
    /// The lines in order.
    pub lines: Vec<Line>,
    /// The references in order.
    pub references: Vec<Reference>,
    /// The section after the last line: where a new line would be.
    pub end_section: Section,
}

impl Scan {
    /// The index of the line containing byte `offset` (the last line when it
    /// is past the end, which is where a caret at the end of the text is).
    pub fn line_at(&self, offset: usize) -> Option<usize> {
        self.lines
            .partition_point(|line| line.start <= offset)
            .checked_sub(1)
    }
}

struct Scanner {
    out: Scan,
}

impl Scanner {
    fn span(&mut self, start: usize, end: usize, class: TokenClass) {
        if start < end {
            self.out.spans.push(HighlightSpan { start, end, class });
        }
    }

    /// Text that may contain `{{references}}`: `class` for the text around
    /// them (`None` for plain), and the references themselves.
    fn text(&mut self, at: usize, text: &str, class: Option<TokenClass>, line: u32) {
        let mut done = 0;
        while let Some(found) = text[done..].find("{{") {
            let open = done + found;
            let Some(length) = text[open + 2..].find("}}") else {
                break;
            };
            let inner_start = open + 2;
            let inner_end = inner_start + length;
            if let Some(class) = class {
                self.span(at + done, at + open, class);
            }
            let inner = &text[inner_start..inner_end];
            let lead = inner.len() - inner.trim_start().len();
            let name = inner.trim();
            let name_start = at + inner_start + lead;
            let name_end = name_start + name.len();
            self.span(at + open, at + open + 2, TokenClass::Punctuation);
            let name_class = if name.starts_with('$') {
                TokenClass::VariableBuiltin
            } else {
                TokenClass::Variable
            };
            self.span(name_start, name_end, name_class);
            self.span(at + inner_end, at + inner_end + 2, TokenClass::Punctuation);
            self.out.references.push(Reference {
                name: name.to_owned(),
                open: at + open,
                close: at + inner_end + 2,
                name_start,
                name_end,
                line,
            });
            done = inner_end + 2;
        }
        if let Some(class) = class {
            self.span(at + done, at + text.len(), class);
        }
    }
}

/// The length of the `#` or `//` that starts a comment.
fn comment_marker(text: &str) -> Option<usize> {
    if text.starts_with("//") {
        Some(2)
    } else if text.starts_with('#') {
        Some(1)
    } else {
        None
    }
}

/// Where the scan stands between lines.
struct State {
    section: Section,
    headers: usize,
    in_script: bool,
}

/// Scans `text`.
pub(crate) fn scan(text: &str) -> Scan {
    let mut scanner = Scanner {
        out: Scan {
            spans: Vec::new(),
            lines: Vec::new(),
            references: Vec::new(),
            end_section: Section::Preamble,
        },
    };
    let bom = if text.starts_with('\u{feff}') { 3 } else { 0 };
    let mut state = State {
        section: Section::Preamble,
        headers: 0,
        in_script: false,
    };
    let mut offset = bom;
    let mut number = 0_u32;
    for piece in text[bom..].split_inclusive('\n') {
        number = number.saturating_add(1);
        let start = offset;
        offset += piece.len();
        let content = piece.strip_suffix('\n').unwrap_or(piece);
        let content = content.strip_suffix('\r').unwrap_or(content);
        let section = state.section;
        let kind = scan_line(&mut scanner, start, content, number, &mut state);
        scanner.out.lines.push(Line {
            start,
            end: start + content.len(),
            kind,
            section,
        });
    }
    scanner.out.end_section = state.section;
    scanner.out
}

fn scan_line(
    scanner: &mut Scanner,
    start: usize,
    raw: &str,
    number: u32,
    state: &mut State,
) -> LineKind {
    if raw.starts_with("###") {
        let hashes = raw.len() - raw.trim_start_matches('#').len();
        scanner.span(start, start + hashes, TokenClass::Keyword);
        let rest = &raw[hashes..];
        let lead = rest.len() - rest.trim_start().len();
        scanner.span(
            start + hashes + lead,
            start + raw.trim_end().len(),
            TokenClass::Heading,
        );
        *state = State {
            section: Section::Preamble,
            headers: 0,
            in_script: false,
        };
        return LineKind::Separator;
    }
    match state.section {
        Section::Preamble => preamble_line(scanner, start, raw, number, state),
        Section::Headers => header_line(scanner, start, raw, number, state),
        Section::Body => body_line(scanner, start, raw, number, state),
    }
}

fn comment_line(scanner: &mut Scanner, at: usize, text: &str, marker: usize) {
    let body = &text[marker..];
    let lead = body.len() - body.trim_start().len();
    let directive = &body[lead..];
    if directive.starts_with('@') {
        let key_end = directive
            .find(char::is_whitespace)
            .unwrap_or(directive.len());
        let key_start = at + marker + lead;
        scanner.span(at, key_start, TokenClass::Comment);
        scanner.span(key_start, key_start + key_end, TokenClass::Attribute);
        let value = &directive[key_end..];
        let value_lead = value.len() - value.trim_start().len();
        scanner.span(
            key_start + key_end + value_lead,
            at + text.len(),
            TokenClass::Constant,
        );
    } else {
        scanner.span(at, at + text.len(), TokenClass::Comment);
    }
}

fn preamble_line(
    scanner: &mut Scanner,
    start: usize,
    raw: &str,
    number: u32,
    state: &mut State,
) -> LineKind {
    let text = raw.trim();
    let at = start + (raw.len() - raw.trim_start().len());
    if text.is_empty() {
        return LineKind::Blank;
    }
    if let Some(marker) = comment_marker(text) {
        comment_line(scanner, at, text, marker);
        return LineKind::Comment;
    }
    if let Some(rest) = text.strip_prefix('@') {
        match rest.split_once('=') {
            Some((name, value)) => {
                scanner.span(at, at + 1 + name.trim_end().len(), TokenClass::Variable);
                let equals = at + 1 + name.len();
                scanner.span(equals, equals + 1, TokenClass::Operator);
                let value_lead = value.len() - value.trim_start().len();
                scanner.text(
                    equals + 1 + value_lead,
                    value.trim(),
                    Some(TokenClass::String),
                    number,
                );
            }
            None => scanner.span(at, at + text.len(), TokenClass::Variable),
        }
        return LineKind::Variable;
    }
    request_line(scanner, at, text, number);
    state.section = Section::Headers;
    LineKind::RequestLine
}

/// `METHOD URL [HTTP/version]`, each word with its offset.
fn request_line(scanner: &mut Scanner, at: usize, text: &str, number: u32) {
    let mut words: Vec<(usize, &str)> = Vec::new();
    let mut index = 0;
    for word in text.split_whitespace() {
        let offset = text[index..]
            .find(word)
            .map_or(index, |found| index + found);
        words.push((at + offset, word));
        index = offset + word.len();
    }
    let mut position = 0;
    if let Some((word_at, word)) = words.first()
        && is_method(word)
    {
        scanner.span(*word_at, word_at + word.len(), TokenClass::Keyword);
        position = 1;
    }
    if let Some((word_at, word)) = words.get(position) {
        scanner.text(*word_at, word, Some(TokenClass::Link), number);
        position += 1;
    }
    if let Some((word_at, word)) = words.get(position)
        && is_version(word)
    {
        scanner.span(*word_at, word_at + word.len(), TokenClass::Constant);
    }
}

fn header_line(
    scanner: &mut Scanner,
    start: usize,
    raw: &str,
    number: u32,
    state: &mut State,
) -> LineKind {
    let lead = raw.len() - raw.trim_start().len();
    let text = raw.trim();
    let at = start + lead;
    if text.is_empty() {
        state.section = Section::Body;
        return LineKind::Blank;
    }
    if comment_marker(text).is_some() {
        scanner.span(at, at + text.len(), TokenClass::Comment);
        return LineKind::Comment;
    }
    if state.headers == 0 && lead > 0 && (text.starts_with('?') || text.starts_with('&')) {
        scanner.text(at, text, Some(TokenClass::Link), number);
        return LineKind::Continuation;
    }
    state.headers += 1;
    match text.split_once(':') {
        Some((name, value)) => {
            scanner.span(at, at + name.trim_end().len(), TokenClass::Property);
            let colon = at + name.len();
            scanner.span(colon, colon + 1, TokenClass::Punctuation);
            let value_lead = value.len() - value.trim_start().len();
            scanner.text(
                colon + 1 + value_lead,
                value.trim(),
                Some(TokenClass::String),
                number,
            );
        }
        None => scanner.span(at, at + text.len(), TokenClass::Property),
    }
    LineKind::Header
}

fn body_line(
    scanner: &mut Scanner,
    start: usize,
    raw: &str,
    number: u32,
    state: &mut State,
) -> LineKind {
    if state.in_script {
        scanner.span(start, start + raw.len(), TokenClass::Comment);
        if raw.contains("%}") {
            state.in_script = false;
        }
        return LineKind::Handler;
    }
    if raw.trim().is_empty() {
        return LineKind::Blank;
    }
    if raw.starts_with('>') {
        let after = raw.trim_start_matches('>').trim_start();
        state.in_script = after.starts_with("{%") && !raw.contains("%}");
        scanner.span(start, start + raw.len(), TokenClass::Comment);
        return LineKind::Handler;
    }
    if let Some(rest) = raw.strip_prefix('<')
        && (rest.starts_with('@') || rest.starts_with(char::is_whitespace))
    {
        // `<`, `<@` and `<@encoding`, then the path.
        let mut marker = 1;
        if let Some(encoding) = rest.strip_prefix('@') {
            marker += 1 + encoding.find(char::is_whitespace).unwrap_or(encoding.len());
        }
        scanner.span(start, start + marker, TokenClass::Operator);
        let path = &raw[marker..];
        let lead = path.len() - path.trim_start().len();
        scanner.text(
            start + marker + lead,
            path.trim(),
            Some(TokenClass::StringSpecial),
            number,
        );
        return LineKind::FileRef;
    }
    scanner.text(start, raw, None, number);
    LineKind::Body
}

fn highlight(text: &str) -> Vec<HighlightSpan> {
    scan(text).spans
}

/// The `.http` language: highlighting only (the structure comes from the
/// parser). It has no tree-sitter grammar, so a line scanner colors it.
pub fn language() -> LanguageDef {
    LanguageDef::lexed("http", "HTTP", &["http", "rest"], highlight).aliases(&["rest"])
}
