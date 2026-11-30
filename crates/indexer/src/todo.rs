//! TODO and FIXME markers in comments.
//!
//! A marker counts only inside a comment: the file is parsed with its
//! language (embedded languages too, for `<script>` in HTML, Vue and Svelte)
//! and the text of the parts the highlighter classes as comments is searched.
//! The same words in a string literal, an identifier or Markdown text are not
//! found.

use std::path::Path;
use std::sync::Arc;

use ferrule_buffer::Rope;
use ferrule_syntax::{LanguageRegistry, SyntaxTree, TokenClass};
use regex::{Regex, RegexBuilder};
use serde::{Deserialize, Serialize};

/// Bumped when the way markers are found changes, so cached results are
/// computed again.
const EXTRACTOR_VERSION: u64 = 1;

/// Which markers to look for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TodoConfig {
    /// Regular expressions, each matched against every line of every comment.
    pub patterns: Vec<String>,
    /// Whether upper and lower case differ.
    pub case_sensitive: bool,
}

impl Default for TodoConfig {
    /// `TODO` and `FIXME` as whole words, case-sensitive.
    fn default() -> Self {
        Self {
            patterns: vec![r"\bTODO\b".to_owned(), r"\bFIXME\b".to_owned()],
            case_sensitive: true,
        }
    }
}

/// A [`TodoConfig`] with its patterns compiled.
#[derive(Debug, Clone)]
pub struct TodoMatcher {
    regexes: Vec<Regex>,
    invalid: Vec<String>,
    key: u64,
}

impl Default for TodoMatcher {
    fn default() -> Self {
        Self::new(&TodoConfig::default())
    }
}

impl TodoMatcher {
    /// Compiles `config`. A pattern that is not a valid regular expression
    /// is skipped and listed in [`TodoMatcher::invalid`].
    pub fn new(config: &TodoConfig) -> Self {
        let mut regexes = Vec::new();
        let mut invalid = Vec::new();
        // FNV-1a: stable across Rust versions, unlike `DefaultHasher`.
        let mut key: u64 = 0xcbf2_9ce4_8422_2325;
        let mut feed = |bytes: &[u8]| {
            for byte in bytes {
                key ^= u64::from(*byte);
                key = key.wrapping_mul(0x0100_0000_01b3);
            }
        };
        feed(&EXTRACTOR_VERSION.to_le_bytes());
        feed(&[u8::from(config.case_sensitive)]);
        for pattern in &config.patterns {
            // Every pattern counts, even an invalid one, so fixing a typo
            // makes the cache stale.
            feed(pattern.as_bytes());
            feed(&[0]);
            match RegexBuilder::new(pattern)
                .case_insensitive(!config.case_sensitive)
                .build()
            {
                Ok(regex) if !pattern.is_empty() => regexes.push(regex),
                _ => invalid.push(pattern.clone()),
            }
        }
        Self {
            regexes,
            invalid,
            key,
        }
    }

    /// Identifies the patterns and the case setting; results found with a
    /// different key are out of date.
    pub fn key(&self) -> u64 {
        self.key
    }

    /// Patterns that could not be used.
    pub fn invalid(&self) -> &[String] {
        &self.invalid
    }

    /// Whether there is nothing to look for.
    pub fn is_empty(&self) -> bool {
        self.regexes.is_empty()
    }
}

/// One marker in a comment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TodoItem {
    /// Zero-based line.
    pub line: u32,
    /// Zero-based UTF-16 column where the match starts.
    pub column: u32,
    /// The text the pattern matched (`TODO`).
    pub tag: String,
    /// From the match to the end of the comment line, trimmed.
    pub text: String,
    /// Index of the pattern in [`TodoConfig::patterns`].
    pub pattern: u32,
}

/// Finds the markers in the comments of `text`, which is the content of the
/// file at `path` (its extension picks the language). Files of languages
/// without comments, and unknown extensions, give nothing.
pub fn find_todos(
    registry: &Arc<LanguageRegistry>,
    path: &Path,
    text: &str,
    matcher: &TodoMatcher,
) -> Vec<TodoItem> {
    if matcher.is_empty() || !matcher.regexes.iter().any(|r| r.is_match(text)) {
        // Most files have no marker at all: no need to parse them.
        return Vec::new();
    }
    let Some(language) = registry.for_path(path) else {
        return Vec::new();
    };
    if language.id().starts_with("markdown") {
        // Code in a Markdown fence is an example, not a note to the author.
        return Vec::new();
    }
    let Ok(tree) = SyntaxTree::new(language) else {
        return Vec::new();
    };
    let mut tree = tree.with_registry(registry.clone());
    let rope = Rope::from_str(text);
    let spans = tree.highlight(&rope, 0..rope.len_bytes());

    // Adjacent comment spans (a block comment cut by an inner token) are one comment.
    let mut comments: Vec<(usize, usize)> = Vec::new();
    for span in spans.iter().filter(|s| s.class == TokenClass::Comment) {
        match comments.last_mut() {
            Some(last) if last.1 == span.start => last.1 = span.end,
            _ => comments.push((span.start, span.end)),
        }
    }

    let mut items = Vec::new();
    for (start, end) in comments {
        let Some(comment) = text.get(start..end) else {
            continue;
        };
        let mut offset = start;
        for raw in comment.split_inclusive('\n') {
            let line_start = offset;
            offset += raw.len();
            let line = raw.trim_end_matches(['\n', '\r']);
            // The earliest match on the line; the first pattern on a tie.
            let best = matcher
                .regexes
                .iter()
                .enumerate()
                .filter_map(|(index, regex)| regex.find(line).map(|m| (m.start(), index, m)))
                .min_by_key(|(at, index, _)| (*at, *index));
            let Some((at, index, found)) = best else {
                continue;
            };
            let absolute = line_start + at;
            let row = rope.byte_to_line(absolute.min(rope.len_bytes()));
            let row_start = rope.line_to_byte(row);
            let column = text
                .get(row_start..absolute)
                .map_or(0, |s| s.encode_utf16().count());
            items.push(TodoItem {
                line: u32::try_from(row).unwrap_or(u32::MAX),
                column: u32::try_from(column).unwrap_or(u32::MAX),
                tag: found.as_str().to_owned(),
                text: clean(&line[at..]),
                pattern: u32::try_from(index).unwrap_or(u32::MAX),
            });
        }
    }
    items.sort_by_key(|i| (i.line, i.column));
    items.dedup_by_key(|i| (i.line, i.column));
    items
}

/// Trims a comment line's tail: closing delimiters and surrounding space.
fn clean(tail: &str) -> String {
    let mut text = tail.trim();
    loop {
        let before = text;
        for closer in ["*/", "-->", "--%>"] {
            if let Some(rest) = text.strip_suffix(closer) {
                text = rest.trim_end();
            }
        }
        if text == before {
            return text.to_owned();
        }
    }
}
