//! Merge conflicts: the three index stages, the conflict markers Git wrote
//! into the working file, and applying one resolution per hunk.
//!
//! Only plain text conflicts with all three stages are resolvable here.
//! Add/add, delete/modify, both-deleted, binary or non-UTF-8 files and files
//! with malformed markers are reported with a [`ManualReason`]; nothing is
//! guessed for them.

use crate::error::GitError;

/// The kind of a conflicted path, from which index stages exist.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConflictKind {
    /// Changed on both sides from a common base.
    Text,
    /// Added on both sides (no common base).
    AddAdd,
    /// Deleted on one side, modified on the other.
    DeleteModify,
    /// Deleted on both sides.
    BothDeleted,
    /// Binary (or not valid UTF-8) content.
    Binary,
}

/// Why a conflict is not resolved hunk by hunk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ManualReason {
    /// Added on both sides.
    AddAdd,
    /// Deleted on one side, modified on the other.
    DeleteModify,
    /// Deleted on both sides.
    BothDeleted,
    /// Binary or not UTF-8.
    Binary,
    /// The working file has no (or broken) conflict markers.
    MalformedMarkers,
}

/// One entry of `git ls-files -u`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StageEntry {
    pub stage: u8,
    pub oid: String,
    pub path: String,
}

/// Parses `git ls-files -u -z`: `<mode> <oid> <stage>\t<path>` per entry.
pub(crate) fn parse_unmerged(out: &[u8]) -> Result<Vec<StageEntry>, GitError> {
    let mut entries = Vec::new();
    for rec in out.split(|b| *b == 0).filter(|r| !r.is_empty()) {
        let text = String::from_utf8_lossy(rec);
        let bad = || GitError::Parse(format!("ls-files -u: {text}"));
        let (meta, path) = text.split_once('\t').ok_or_else(bad)?;
        let mut fields = meta.split(' ');
        let (_mode, oid, stage) = (
            fields.next().ok_or_else(bad)?,
            fields.next().ok_or_else(bad)?,
            fields.next().ok_or_else(bad)?,
        );
        let stage: u8 = stage.parse().map_err(|_| bad())?;
        if !(1..=3).contains(&stage) {
            return Err(bad());
        }
        entries.push(StageEntry {
            stage,
            oid: oid.to_owned(),
            path: path.to_owned(),
        });
    }
    Ok(entries)
}

/// Which stages exist for a path (base, ours, theirs).
pub(crate) fn kind_of(has_base: bool, has_ours: bool, has_theirs: bool) -> ConflictKind {
    match (has_base, has_ours, has_theirs) {
        (_, true, true) if !has_base => ConflictKind::AddAdd,
        (true, true, true) => ConflictKind::Text,
        (true, false, false) => ConflictKind::BothDeleted,
        _ => ConflictKind::DeleteModify,
    }
}

/// The three sides of a conflicted file; `None` where a side has no file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConflictStages {
    /// Stage 1: the common ancestor.
    pub base: Option<Vec<u8>>,
    /// Stage 2: our side (HEAD).
    pub ours: Option<Vec<u8>>,
    /// Stage 3: their side (the branch being merged).
    pub theirs: Option<Vec<u8>>,
}

impl ConflictStages {
    /// True if any side holds a NUL byte or invalid UTF-8.
    pub(crate) fn is_binary(&self) -> bool {
        [&self.base, &self.ours, &self.theirs]
            .into_iter()
            .flatten()
            .any(|b| b.contains(&0) || std::str::from_utf8(b).is_err())
    }
}

/// One conflict in the working file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConflictHunk {
    /// Our text (kept line endings).
    pub ours: String,
    /// Their text.
    pub theirs: String,
    /// The base text, if the file was written with `merge.conflictStyle=diff3`
    /// or `zdiff3`.
    pub base: Option<String>,
    /// Text after `<<<<<<<` (usually `HEAD`).
    pub ours_label: String,
    /// Text after `>>>>>>>` (usually the merged branch).
    pub theirs_label: String,
    /// Zero-based line of the `<<<<<<<` marker in the working file.
    pub start_line: u32,
    /// Zero-based line of the `>>>>>>>` marker.
    pub end_line: u32,
}

/// A piece of the working file: plain text or a conflict.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConflictPart {
    /// Text outside any conflict.
    Text(String),
    /// A conflict.
    Hunk(ConflictHunk),
}

/// What to put in place of one hunk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Resolution {
    /// Our side.
    Ours,
    /// Their side.
    Theirs,
    /// Ours, then theirs.
    OursThenTheirs,
    /// Theirs, then ours.
    TheirsThenOurs,
    /// Text the user edited (used as is).
    Edited(String),
}

const OURS: &str = "<<<<<<<";
const BASE: &str = "|||||||";
const SEP: &str = "=======";
const THEIRS: &str = ">>>>>>>";

/// `Some(label)` if `line` is `marker` alone or followed by a space and a label.
fn marker<'a>(line: &'a str, marker: &str) -> Option<&'a str> {
    let line = line.trim_end_matches(['\n', '\r']);
    let rest = line.strip_prefix(marker)?;
    if rest.is_empty() {
        Some("")
    } else {
        rest.strip_prefix(' ')
    }
}

/// Splits working-file text into plain parts and conflict hunks. `None` if
/// the markers are broken (unterminated, nested or out of order).
pub fn parse_conflict_markers(text: &str) -> Option<Vec<ConflictPart>> {
    #[derive(PartialEq)]
    enum State {
        Outside,
        Ours,
        Base,
        Theirs,
    }
    let mut parts = Vec::new();
    let mut plain = String::new();
    let mut state = State::Outside;
    let mut hunk = ConflictHunk {
        ours: String::new(),
        theirs: String::new(),
        base: None,
        ours_label: String::new(),
        theirs_label: String::new(),
        start_line: 0,
        end_line: 0,
    };
    for (n, line) in text.split_inclusive('\n').enumerate() {
        let n = u32::try_from(n).unwrap_or(u32::MAX);
        match state {
            State::Outside => {
                if let Some(label) = marker(line, OURS) {
                    if !plain.is_empty() {
                        parts.push(ConflictPart::Text(std::mem::take(&mut plain)));
                    }
                    hunk = ConflictHunk {
                        ours: String::new(),
                        theirs: String::new(),
                        base: None,
                        ours_label: label.to_owned(),
                        theirs_label: String::new(),
                        start_line: n,
                        end_line: n,
                    };
                    state = State::Ours;
                } else if marker(line, THEIRS).is_some() {
                    return None;
                } else {
                    plain.push_str(line);
                }
            }
            State::Ours => {
                if marker(line, BASE).is_some() {
                    hunk.base = Some(String::new());
                    state = State::Base;
                } else if marker(line, SEP).is_some() {
                    state = State::Theirs;
                } else if marker(line, OURS).is_some() || marker(line, THEIRS).is_some() {
                    return None;
                } else {
                    hunk.ours.push_str(line);
                }
            }
            State::Base => {
                if marker(line, SEP).is_some() {
                    state = State::Theirs;
                } else if marker(line, OURS).is_some()
                    || marker(line, BASE).is_some()
                    || marker(line, THEIRS).is_some()
                {
                    return None;
                } else if let Some(base) = hunk.base.as_mut() {
                    base.push_str(line);
                }
            }
            State::Theirs => {
                if let Some(label) = marker(line, THEIRS) {
                    hunk.theirs_label = label.to_owned();
                    hunk.end_line = n;
                    parts.push(ConflictPart::Hunk(hunk.clone()));
                    state = State::Outside;
                } else if marker(line, OURS).is_some()
                    || marker(line, BASE).is_some()
                    || marker(line, SEP).is_some()
                {
                    return None;
                } else {
                    hunk.theirs.push_str(line);
                }
            }
        }
    }
    if state != State::Outside {
        return None;
    }
    if !plain.is_empty() {
        parts.push(ConflictPart::Text(plain));
    }
    Some(parts)
}

/// Builds the resolved file: one resolution per hunk, in order.
pub fn apply_resolutions(
    parts: &[ConflictPart],
    resolutions: &[Resolution],
) -> Result<String, GitError> {
    let hunks = parts
        .iter()
        .filter(|p| matches!(p, ConflictPart::Hunk(_)))
        .count();
    if hunks != resolutions.len() {
        return Err(GitError::Parse(format!(
            "the file has {hunks} conflicts but {} resolutions were given",
            resolutions.len()
        )));
    }
    let mut out = String::new();
    let mut next = resolutions.iter();
    for part in parts {
        match part {
            ConflictPart::Text(t) => out.push_str(t),
            ConflictPart::Hunk(h) => match next.next() {
                Some(Resolution::Ours) => out.push_str(&h.ours),
                Some(Resolution::Theirs) => out.push_str(&h.theirs),
                Some(Resolution::OursThenTheirs) => {
                    out.push_str(&h.ours);
                    out.push_str(&h.theirs);
                }
                Some(Resolution::TheirsThenOurs) => {
                    out.push_str(&h.theirs);
                    out.push_str(&h.ours);
                }
                Some(Resolution::Edited(t)) => out.push_str(t),
                None => {}
            },
        }
    }
    Ok(out)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    const TWO: &str = "a\n<<<<<<< HEAD\nours1\n=======\ntheirs1\n>>>>>>> topic\nmid\n<<<<<<< HEAD\nours2\n=======\ntheirs2\n>>>>>>> topic\nz\n";

    fn hunks(parts: &[ConflictPart]) -> Vec<&ConflictHunk> {
        parts
            .iter()
            .filter_map(|p| match p {
                ConflictPart::Hunk(h) => Some(h),
                ConflictPart::Text(_) => None,
            })
            .collect()
    }

    #[test]
    fn parses_hunks_with_labels_and_lines() {
        let parts = parse_conflict_markers(TWO).unwrap();
        let h = hunks(&parts);
        assert_eq!(h.len(), 2);
        assert_eq!(
            (h[0].ours.as_str(), h[0].theirs.as_str()),
            ("ours1\n", "theirs1\n")
        );
        assert_eq!(
            (h[0].ours_label.as_str(), h[0].theirs_label.as_str()),
            ("HEAD", "topic")
        );
        assert_eq!((h[0].start_line, h[0].end_line), (1, 5));
        assert_eq!((h[1].start_line, h[1].end_line), (7, 11));
        assert_eq!(h[0].base, None);
    }

    #[test]
    fn parses_diff3_base() {
        let t = "<<<<<<< HEAD\no\n||||||| base\nb\n=======\nt\n>>>>>>> topic\n";
        let parts = parse_conflict_markers(t).unwrap();
        assert_eq!(hunks(&parts)[0].base.as_deref(), Some("b\n"));
    }

    #[test]
    fn applies_each_choice_per_hunk() {
        let parts = parse_conflict_markers(TWO).unwrap();
        let out =
            apply_resolutions(&parts, &[Resolution::Ours, Resolution::TheirsThenOurs]).unwrap();
        assert_eq!(out, "a\nours1\nmid\ntheirs2\nours2\nz\n");
        let out = apply_resolutions(
            &parts,
            &[
                Resolution::OursThenTheirs,
                Resolution::Edited("mine\n".into()),
            ],
        )
        .unwrap();
        assert_eq!(out, "a\nours1\ntheirs1\nmid\nmine\nz\n");
        let out = apply_resolutions(&parts, &[Resolution::Theirs, Resolution::Theirs]).unwrap();
        assert_eq!(out, "a\ntheirs1\nmid\ntheirs2\nz\n");
    }

    #[test]
    fn keeps_crlf_and_missing_final_newline() {
        let t = "a\r\n<<<<<<< HEAD\r\no\r\n=======\r\nt\r\n>>>>>>> x\r\ntail";
        let parts = parse_conflict_markers(t).unwrap();
        assert_eq!(
            apply_resolutions(&parts, &[Resolution::Theirs]).unwrap(),
            "a\r\nt\r\ntail"
        );
    }

    #[test]
    fn wrong_resolution_count_is_an_error() {
        let parts = parse_conflict_markers(TWO).unwrap();
        assert!(apply_resolutions(&parts, &[Resolution::Ours]).is_err());
    }

    #[test]
    fn broken_markers_are_rejected() {
        assert!(parse_conflict_markers("<<<<<<< HEAD\no\n=======\nt\n").is_none());
        assert!(parse_conflict_markers("<<<<<<< a\n<<<<<<< b\n").is_none());
        assert!(parse_conflict_markers("x\n>>>>>>> topic\n").is_none());
        assert!(parse_conflict_markers("<<<<<<< a\no\n>>>>>>> b\n").is_none());
    }

    #[test]
    fn text_without_markers_has_no_hunks() {
        let parts = parse_conflict_markers("just\ntext\n").unwrap();
        assert!(hunks(&parts).is_empty());
        // Lines that only look similar are plain text.
        let parts = parse_conflict_markers("<<<<<<<<\n=======x\n").unwrap();
        assert!(hunks(&parts).is_empty());
    }

    #[test]
    fn parses_ls_files_unmerged() {
        let out = b"100644 aaa 1\ta b.txt\x00100644 bbb 2\ta b.txt\x00100644 ccc 3\ta b.txt\0";
        let e = parse_unmerged(out).unwrap();
        assert_eq!(e.len(), 3);
        assert_eq!(
            (e[1].stage, e[1].oid.as_str(), e[1].path.as_str()),
            (2, "bbb", "a b.txt")
        );
        assert!(parse_unmerged(b"garbage\0").is_err());
    }

    #[test]
    fn kind_from_stages() {
        assert_eq!(kind_of(true, true, true), ConflictKind::Text);
        assert_eq!(kind_of(false, true, true), ConflictKind::AddAdd);
        assert_eq!(kind_of(true, true, false), ConflictKind::DeleteModify);
        assert_eq!(kind_of(true, false, true), ConflictKind::DeleteModify);
        assert_eq!(kind_of(true, false, false), ConflictKind::BothDeleted);
    }
}
