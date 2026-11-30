//! The bookmark store: a project's bookmarks (file and line, an optional
//! mnemonic 0 to 9 and a description), sorted, following edits of the text
//! and re-anchoring after changes made outside the editor.
//!
//! Pure: no IO. `ferrule-core` keeps the file (in Ferrule's data folder, next
//! to the project's other per-project state, never in the project itself),
//! feeds the store the edits of open documents and tells the user about
//! changes.
//!
//! A bookmark remembers the text of its line (`anchor`). Edits made in the
//! buffer move the bookmark exactly (see [`BookmarkStore::shift_for_edit`]).
//! A change made outside Ferrule gives no edits, only new text, so
//! [`BookmarkStore::reanchor`] looks for the remembered line: where it was,
//! else the nearest line with the same text, else the bookmark is marked
//! stale and stays at the nearest line that still exists.

use serde::{Deserialize, Serialize};

/// Version of the stored form.
const FORMAT_VERSION: u32 = 1;
/// The highest mnemonic.
pub const MAX_MNEMONIC: u8 = 9;
/// Longest description kept, in characters.
pub const MAX_DESCRIPTION: usize = 500;
/// Longest anchor kept, in characters.
const MAX_ANCHOR: usize = 200;

/// A bookmark.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Bookmark {
    /// Ferrule's id, stable across sessions.
    pub id: u64,
    /// Project-relative path with `/`.
    pub path: String,
    /// Zero-based line.
    pub line: u32,
    /// `0` to `9`: jump to it by number. Unique in the project.
    pub mnemonic: Option<u8>,
    /// The user's note; empty when there is none.
    pub description: String,
    /// The trimmed text of the line as last seen, to find it again after the
    /// file changed outside the editor. Empty for a blank line.
    pub anchor: String,
    /// The line this bookmark was on is gone: it is kept, at the nearest
    /// line that exists, until the user looks at it.
    #[serde(default)]
    pub stale: bool,
}

/// Why a store operation was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BookmarkError {
    /// There is no bookmark with that id.
    #[error("no bookmark with id {0}")]
    NotFound(u64),
    /// A mnemonic is a digit from 0 to 9.
    #[error("a mnemonic is a digit from 0 to 9, not {0}")]
    BadMnemonic(u32),
    /// The stored text is not a bookmark file.
    #[error("not a bookmark file: {0}")]
    Invalid(String),
    /// The stored file was written by a newer Ferrule.
    #[error("the bookmark file has version {0}, which this Ferrule does not know")]
    UnsupportedVersion(u32),
}

/// What toggling a line did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Toggled {
    /// A bookmark was added.
    Added(Bookmark),
    /// The line had one; it was removed.
    Removed(Bookmark),
}

/// What an edit or a re-anchoring did to the bookmarks of a file.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Shifted {
    /// Ids that now sit on another line.
    pub moved: Vec<u64>,
    /// Bookmarks that went away with their line.
    pub removed: Vec<Bookmark>,
    /// Ids that became stale.
    pub went_stale: Vec<u64>,
}

impl Shifted {
    /// Whether anything changed.
    pub fn is_empty(&self) -> bool {
        self.moved.is_empty() && self.removed.is_empty() && self.went_stale.is_empty()
    }
}

#[derive(Serialize, Deserialize)]
struct Stored {
    version: u32,
    bookmarks: Vec<Bookmark>,
}

/// A project's bookmarks, sorted by path and line.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BookmarkStore {
    items: Vec<Bookmark>,
    next_id: u64,
}

/// The text a line is remembered by.
fn anchor_of(line: &str) -> String {
    line.trim().chars().take(MAX_ANCHOR).collect()
}

impl BookmarkStore {
    /// An empty store.
    pub fn new() -> Self {
        Self::default()
    }

    fn sort(&mut self) {
        self.items
            .sort_by(|a, b| (&a.path, a.line, a.id).cmp(&(&b.path, b.line, b.id)));
    }

    /// Every bookmark, by path and line.
    pub fn all(&self) -> &[Bookmark] {
        &self.items
    }

    /// The bookmark with `id`.
    pub fn get(&self, id: u64) -> Option<&Bookmark> {
        self.items.iter().find(|b| b.id == id)
    }

    /// The bookmarks of one file, by line.
    pub fn for_path<'a>(&'a self, path: &'a str) -> impl Iterator<Item = &'a Bookmark> {
        self.items.iter().filter(move |b| b.path == path)
    }

    /// The bookmark with mnemonic `n`.
    pub fn by_mnemonic(&self, n: u8) -> Option<&Bookmark> {
        self.items.iter().find(|b| b.mnemonic == Some(n))
    }

    /// Adds a bookmark at `line` of `path`, or removes the one that is there.
    /// `line_text` is the text of that line, to find it again later.
    pub fn toggle(&mut self, path: &str, line: u32, line_text: &str) -> Toggled {
        if let Some(i) = self
            .items
            .iter()
            .position(|b| b.path == path && b.line == line)
        {
            return Toggled::Removed(self.items.remove(i));
        }
        let bookmark = Bookmark {
            id: self.next_id,
            path: path.to_owned(),
            line,
            mnemonic: None,
            description: String::new(),
            anchor: anchor_of(line_text),
            stale: false,
        };
        self.next_id += 1;
        self.items.push(bookmark.clone());
        self.sort();
        Toggled::Added(bookmark)
    }

    /// Gives a bookmark a mnemonic, or none. A mnemonic belongs to one
    /// bookmark: it is taken from the one that had it, whose id is returned.
    ///
    /// # Errors
    /// An unknown id, or a mnemonic above 9.
    pub fn set_mnemonic(
        &mut self,
        id: u64,
        mnemonic: Option<u32>,
    ) -> Result<Option<u64>, BookmarkError> {
        let value = match mnemonic {
            None => None,
            Some(n) => Some(
                u8::try_from(n)
                    .ok()
                    .filter(|n| *n <= MAX_MNEMONIC)
                    .ok_or(BookmarkError::BadMnemonic(n))?,
            ),
        };
        if self.get(id).is_none() {
            return Err(BookmarkError::NotFound(id));
        }
        let mut taken_from = None;
        if let Some(n) = value {
            for other in &mut self.items {
                if other.id != id && other.mnemonic == Some(n) {
                    other.mnemonic = None;
                    taken_from = Some(other.id);
                }
            }
        }
        if let Some(b) = self.items.iter_mut().find(|b| b.id == id) {
            b.mnemonic = value;
        }
        Ok(taken_from)
    }

    /// Sets the description (cut at [`MAX_DESCRIPTION`] characters, trimmed).
    ///
    /// # Errors
    /// An unknown id.
    pub fn set_description(&mut self, id: u64, text: &str) -> Result<(), BookmarkError> {
        let b = self
            .items
            .iter_mut()
            .find(|b| b.id == id)
            .ok_or(BookmarkError::NotFound(id))?;
        b.description = text.trim().chars().take(MAX_DESCRIPTION).collect();
        Ok(())
    }

    /// Removes a bookmark.
    ///
    /// # Errors
    /// An unknown id.
    pub fn remove(&mut self, id: u64) -> Result<Bookmark, BookmarkError> {
        let i = self
            .items
            .iter()
            .position(|b| b.id == id)
            .ok_or(BookmarkError::NotFound(id))?;
        Ok(self.items.remove(i))
    }

    /// The bookmark after `(path, line)` in list order, wrapping to the
    /// first. `None` when there are none.
    pub fn next_after(&self, path: &str, line: u32) -> Option<&Bookmark> {
        self.items
            .iter()
            .find(|b| (b.path.as_str(), b.line) > (path, line))
            .or_else(|| self.items.first())
    }

    /// The bookmark before `(path, line)` in list order, wrapping to the
    /// last. `None` when there are none.
    pub fn previous_before(&self, path: &str, line: u32) -> Option<&Bookmark> {
        self.items
            .iter()
            .rev()
            .find(|b| (b.path.as_str(), b.line) < (path, line))
            .or_else(|| self.items.last())
    }

    /// Follows an edit of an open document: it replaced `removed_lines` whole
    /// lines from `start_line` with `inserted_lines` lines (a text edit is
    /// widened to the lines it touches), so:
    ///
    /// - lines before `start_line` stay;
    /// - of the replaced lines, the first `min(removed, inserted)` keep their
    ///   bookmarks (typing in a line, Enter in a line) and the rest are
    ///   removed (deleting a line, joining two lines);
    /// - lines after the edit move by `inserted - removed`.
    ///
    /// Anchors are refreshed by [`BookmarkStore::refresh_anchors`] once the
    /// document text is at hand.
    pub fn shift_for_edit(
        &mut self,
        path: &str,
        start_line: u32,
        removed_lines: u32,
        inserted_lines: u32,
    ) -> Shifted {
        let mut shifted = Shifted::default();
        let kept = removed_lines.min(inserted_lines);
        let replaced_end = start_line.saturating_add(removed_lines);
        let items = std::mem::take(&mut self.items);
        for mut b in items {
            if b.path != path || b.line < start_line {
                self.items.push(b);
            } else if b.line < replaced_end {
                if b.line - start_line < kept {
                    self.items.push(b);
                } else {
                    shifted.removed.push(b);
                }
            } else {
                let line = i64::from(b.line) + i64::from(inserted_lines) - i64::from(removed_lines);
                if line != i64::from(b.line) {
                    // `b.line >= replaced_end`, so the result is not negative.
                    b.line = u32::try_from(line).unwrap_or(u32::MAX);
                    shifted.moved.push(b.id);
                }
                self.items.push(b);
            }
        }
        self.sort();
        shifted
    }

    /// Remembers the current text of every bookmarked line of `path`.
    /// `line_text` gives the text of a zero-based line, `None` past the end.
    /// Returns whether an anchor changed.
    pub fn refresh_anchors(
        &mut self,
        path: &str,
        line_text: &dyn Fn(u32) -> Option<String>,
    ) -> bool {
        let mut changed = false;
        for b in self.items.iter_mut().filter(|b| b.path == path && !b.stale) {
            if let Some(text) = line_text(b.line) {
                let anchor = anchor_of(&text);
                if anchor != b.anchor {
                    b.anchor = anchor;
                    changed = true;
                }
            }
        }
        changed
    }

    /// The text of `path` changed outside the editor (an external change, or
    /// the file was opened after it changed): finds each bookmark's line
    /// again by its remembered text, nearest first. A bookmark whose text is
    /// gone is marked stale and put on the nearest line that exists; one
    /// whose text is back is no longer stale. A blank line cannot be told
    /// from another, so it stays where it is when that line exists.
    pub fn reanchor(&mut self, path: &str, lines: &[&str]) -> Shifted {
        let mut shifted = Shifted::default();
        let count = u32::try_from(lines.len()).unwrap_or(u32::MAX);
        let last = count.saturating_sub(1);
        let mut taken: Vec<u32> = Vec::new();
        let mut lost: Vec<u64> = Vec::new();
        for b in self.items.iter_mut().filter(|b| b.path == path) {
            let text_at =
                |line: u32| -> Option<String> { lines.get(line as usize).map(|t| anchor_of(t)) };
            let free = |line: u32, taken: &[u32]| line < count && !taken.contains(&line);
            let old_line = b.line;
            let found = if b.anchor.is_empty() {
                free(b.line, &taken).then_some(b.line)
            } else if free(b.line, &taken) && text_at(b.line).as_deref() == Some(&b.anchor) {
                Some(b.line)
            } else {
                // The nearest free line with the same text.
                (1..=count)
                    .flat_map(|d| [b.line.checked_sub(d), b.line.checked_add(d)])
                    .flatten()
                    .find(|l| free(*l, &taken) && text_at(*l).as_deref() == Some(&b.anchor))
            };
            match found {
                Some(line) => {
                    b.line = line;
                    b.stale = false;
                }
                None => {
                    // Gone: the nearest free line to where it was (inside
                    // the file), marked stale. With no free line at all (more
                    // bookmarks than lines, or an empty file) it cannot be
                    // kept without sharing a line, so it goes.
                    let start = b.line.min(last);
                    let fallback = (0..=count)
                        .flat_map(|d| [start.checked_sub(d), start.checked_add(d)])
                        .flatten()
                        .find(|l| free(*l, &taken));
                    let Some(line) = fallback else {
                        lost.push(b.id);
                        continue;
                    };
                    b.line = line;
                    if !b.stale {
                        b.stale = true;
                        shifted.went_stale.push(b.id);
                    }
                }
            }
            taken.push(b.line);
            if b.line != old_line {
                shifted.moved.push(b.id);
            }
        }
        if !lost.is_empty() {
            let (gone, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut self.items)
                .into_iter()
                .partition(|b| lost.contains(&b.id));
            self.items = kept;
            shifted.removed.extend(gone);
        }
        self.sort();
        shifted
    }

    /// Marks every bookmark of `path` stale (the file is gone). Returns the
    /// ids that were not stale before.
    pub fn mark_file_missing(&mut self, path: &str) -> Vec<u64> {
        let mut ids = Vec::new();
        for b in self.items.iter_mut().filter(|b| b.path == path && !b.stale) {
            b.stale = true;
            ids.push(b.id);
        }
        ids
    }

    /// The stored form as text.
    ///
    /// # Errors
    /// [`BookmarkError::Invalid`] if serialization fails (it does not for
    /// this data; the error exists so no panic is needed).
    pub fn to_json(&self) -> Result<String, BookmarkError> {
        let stored = Stored {
            version: FORMAT_VERSION,
            bookmarks: self.items.clone(),
        };
        serde_json::to_string_pretty(&stored).map_err(|e| BookmarkError::Invalid(e.to_string()))
    }

    /// Reads the stored form. Bookmarks are sorted again; a second one on the
    /// same line, or with a mnemonic already taken, loses the duplicate.
    /// New ids start after the largest.
    ///
    /// # Errors
    /// [`BookmarkError::Invalid`] for text that is not the file,
    /// [`BookmarkError::UnsupportedVersion`] for a newer version.
    pub fn from_json(text: &str) -> Result<Self, BookmarkError> {
        let stored: Stored =
            serde_json::from_str(text).map_err(|e| BookmarkError::Invalid(e.to_string()))?;
        if stored.version != FORMAT_VERSION {
            return Err(BookmarkError::UnsupportedVersion(stored.version));
        }
        let mut store = Self::new();
        store.items = stored.bookmarks;
        store.sort();
        store
            .items
            .dedup_by(|later, first| later.path == first.path && later.line == first.line);
        let mut seen = [false; MAX_MNEMONIC as usize + 1];
        for b in &mut store.items {
            if let Some(n) = b.mnemonic {
                if usize::from(n) >= seen.len() || seen[usize::from(n)] {
                    b.mnemonic = None;
                } else {
                    seen[usize::from(n)] = true;
                }
            }
            b.description = b.description.chars().take(MAX_DESCRIPTION).collect();
        }
        store.next_id = store.items.iter().map(|b| b.id + 1).max().unwrap_or(0);
        Ok(store)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    fn store(lines: &[(&str, u32)]) -> BookmarkStore {
        let mut s = BookmarkStore::new();
        for (path, line) in lines {
            s.toggle(path, *line, &format!("line {line}"));
        }
        s
    }

    fn lines(s: &BookmarkStore, path: &str) -> Vec<u32> {
        s.for_path(path).map(|b| b.line).collect()
    }

    #[test]
    fn toggle_adds_then_removes() {
        let mut s = BookmarkStore::new();
        let Toggled::Added(b) = s.toggle("a.ts", 3, "  const x = 1;  ") else {
            panic!("added");
        };
        assert_eq!(b.anchor, "const x = 1;");
        assert!(matches!(s.toggle("a.ts", 3, "x"), Toggled::Removed(r) if r.id == b.id));
        assert!(s.all().is_empty());
        // Ids are never reused.
        let Toggled::Added(again) = s.toggle("a.ts", 3, "x") else {
            panic!("added");
        };
        assert_ne!(again.id, b.id);
    }

    #[test]
    fn list_is_sorted_by_path_then_line() {
        let s = store(&[("b.ts", 1), ("a.ts", 9), ("a.ts", 2)]);
        let order: Vec<_> = s.all().iter().map(|b| (b.path.as_str(), b.line)).collect();
        assert_eq!(order, [("a.ts", 2), ("a.ts", 9), ("b.ts", 1)]);
    }

    #[test]
    fn a_mnemonic_belongs_to_one_bookmark() {
        let mut s = store(&[("a.ts", 1), ("a.ts", 5)]);
        let (first, second) = (s.all()[0].id, s.all()[1].id);
        assert_eq!(s.set_mnemonic(first, Some(3)).unwrap(), None);
        // Taking it moves it, and says from whom.
        assert_eq!(s.set_mnemonic(second, Some(3)).unwrap(), Some(first));
        assert_eq!(s.get(first).unwrap().mnemonic, None);
        assert_eq!(s.by_mnemonic(3).unwrap().id, second);
        // Setting the same one again changes nothing.
        assert_eq!(s.set_mnemonic(second, Some(3)).unwrap(), None);
        // Clearing.
        s.set_mnemonic(second, None).unwrap();
        assert!(s.by_mnemonic(3).is_none());
        assert_eq!(
            s.set_mnemonic(first, Some(10)),
            Err(BookmarkError::BadMnemonic(10))
        );
        assert_eq!(
            s.set_mnemonic(77, Some(1)),
            Err(BookmarkError::NotFound(77))
        );
    }

    #[test]
    fn descriptions_are_trimmed_and_bounded() {
        let mut s = store(&[("a.ts", 1)]);
        let id = s.all()[0].id;
        s.set_description(id, "  look here \n").unwrap();
        assert_eq!(s.get(id).unwrap().description, "look here");
        s.set_description(id, &"x".repeat(MAX_DESCRIPTION + 50))
            .unwrap();
        assert_eq!(
            s.get(id).unwrap().description.chars().count(),
            MAX_DESCRIPTION
        );
        assert_eq!(s.set_description(9, "x"), Err(BookmarkError::NotFound(9)));
    }

    #[test]
    fn next_and_previous_wrap_around() {
        let s = store(&[("a.ts", 2), ("a.ts", 9), ("b.ts", 1)]);
        let at = |b: Option<&Bookmark>| b.map(|b| (b.path.clone(), b.line));
        assert_eq!(at(s.next_after("a.ts", 2)), Some(("a.ts".into(), 9)));
        assert_eq!(at(s.next_after("a.ts", 9)), Some(("b.ts".into(), 1)));
        assert_eq!(at(s.next_after("b.ts", 1)), Some(("a.ts".into(), 2)));
        // From a line without a bookmark.
        assert_eq!(at(s.next_after("a.ts", 5)), Some(("a.ts".into(), 9)));
        assert_eq!(at(s.previous_before("a.ts", 9)), Some(("a.ts".into(), 2)));
        assert_eq!(at(s.previous_before("a.ts", 2)), Some(("b.ts".into(), 1)));
        assert_eq!(at(s.previous_before("a.ts", 5)), Some(("a.ts".into(), 2)));
        assert!(BookmarkStore::new().next_after("a.ts", 0).is_none());
        assert!(BookmarkStore::new().previous_before("a.ts", 0).is_none());
    }

    #[test]
    fn inserting_lines_above_moves_a_bookmark_down() {
        let mut s = store(&[("a.ts", 5), ("a.ts", 1), ("b.ts", 5)]);
        // Two whole lines inserted at line 3.
        let shifted = s.shift_for_edit("a.ts", 3, 0, 2);
        assert_eq!(lines(&s, "a.ts"), [1, 7]);
        assert_eq!(lines(&s, "b.ts"), [5]);
        assert_eq!(shifted.moved.len(), 1);
    }

    #[test]
    fn deleting_lines_above_moves_up_and_deleting_the_line_removes_it() {
        let mut s = store(&[("a.ts", 2), ("a.ts", 6)]);
        let shifted = s.shift_for_edit("a.ts", 0, 2, 0);
        assert_eq!(lines(&s, "a.ts"), [0, 4]);
        assert!(shifted.removed.is_empty());
        // Deleting the bookmarked line itself.
        let shifted = s.shift_for_edit("a.ts", 4, 1, 0);
        assert_eq!(lines(&s, "a.ts"), [0]);
        assert_eq!(shifted.removed.len(), 1);
    }

    #[test]
    fn typing_in_a_line_and_enter_keep_the_bookmark_on_the_first_line() {
        let mut s = store(&[("a.ts", 4)]);
        // Typing: one line replaced by one line.
        assert!(s.shift_for_edit("a.ts", 4, 1, 1).is_empty());
        // Enter in the middle: one line becomes two; the bookmark stays up.
        s.shift_for_edit("a.ts", 4, 1, 2);
        assert_eq!(lines(&s, "a.ts"), [4]);
        // Joining two lines drops the second one's bookmark.
        let mut s = store(&[("a.ts", 4), ("a.ts", 5)]);
        let shifted = s.shift_for_edit("a.ts", 4, 2, 1);
        assert_eq!(lines(&s, "a.ts"), [4]);
        assert_eq!(shifted.removed.len(), 1);
    }

    #[test]
    fn anchors_follow_the_text() {
        let mut s = store(&[("a.ts", 1)]);
        let text = ["zero", "  let a = 2;  ", "two"];
        let line = |l: u32| text.get(l as usize).map(|t| (*t).to_owned());
        assert!(s.refresh_anchors("a.ts", &line));
        assert_eq!(s.all()[0].anchor, "let a = 2;");
        assert!(!s.refresh_anchors("a.ts", &line));
    }

    #[test]
    fn reanchor_finds_a_moved_line_the_nearest_first() {
        let mut s = BookmarkStore::new();
        s.toggle("a.ts", 2, "target();");
        // The text is now on lines 0, 5 and 6; from line 2, line 0 is two
        // away and line 5 three.
        let text = ["target();", "x", "y", "z", "w", "target();", "target();"];
        let shifted = s.reanchor("a.ts", &text);
        assert_eq!(lines(&s, "a.ts"), [0]);
        assert_eq!(shifted.moved.len(), 1);
        assert!(!s.all()[0].stale);
    }

    #[test]
    fn reanchor_keeps_a_line_that_is_still_there_and_marks_a_vanished_one_stale() {
        let mut s = BookmarkStore::new();
        s.toggle("a.ts", 1, "keep();");
        s.toggle("a.ts", 3, "gone();");
        let text = ["a", "keep();", "b", "something else", "c"];
        let shifted = s.reanchor("a.ts", &text);
        let by_anchor =
            |s: &BookmarkStore, a: &str| s.all().iter().find(|b| b.anchor == a).unwrap().clone();
        assert_eq!(by_anchor(&s, "keep();").line, 1);
        assert!(!by_anchor(&s, "keep();").stale);
        let gone = by_anchor(&s, "gone();");
        assert!(gone.stale);
        assert_eq!(gone.line, 3, "it stays where it was, the line exists");
        assert_eq!(shifted.went_stale, [gone.id]);
        // The text comes back: no longer stale.
        let text = ["a", "keep();", "b", "gone();", "c"];
        s.reanchor("a.ts", &text);
        assert!(s.all().iter().all(|b| !b.stale));
    }

    #[test]
    fn a_stale_bookmark_past_the_end_goes_to_the_last_line_and_never_shares_one() {
        let mut s = BookmarkStore::new();
        s.toggle("a.ts", 8, "tail one");
        s.toggle("a.ts", 9, "tail two");
        // The file shrank to three lines and has neither text.
        let shifted = s.reanchor("a.ts", &["a", "b", "c"]);
        let at = lines(&s, "a.ts");
        assert_eq!(at.len(), 2);
        assert_ne!(at[0], at[1], "two bookmarks never share a line: {at:?}");
        assert!(at.iter().all(|l| *l <= 2));
        assert_eq!(shifted.went_stale.len(), 2);
    }

    #[test]
    fn more_stale_bookmarks_than_lines_drop_the_surplus_instead_of_sharing() {
        let mut s = BookmarkStore::new();
        for line in [5, 6, 7] {
            s.toggle("a.ts", line, &format!("gone {line}"));
        }
        let shifted = s.reanchor("a.ts", &["a", "b"]);
        let at = lines(&s, "a.ts");
        assert_eq!(at.len(), 2, "{at:?}");
        assert_ne!(at[0], at[1]);
        assert_eq!(shifted.removed.len(), 1);
        // An empty file keeps none.
        let mut s = store(&[("a.ts", 0)]);
        let shifted = s.reanchor("a.ts", &[]);
        assert!(s.all().is_empty());
        assert_eq!(shifted.removed.len(), 1);
    }

    #[test]
    fn a_blank_line_stays_when_it_still_exists() {
        let mut s = BookmarkStore::new();
        s.toggle("a.ts", 1, "   ");
        s.reanchor("a.ts", &["a", "", "b"]);
        assert_eq!(lines(&s, "a.ts"), [1]);
        assert!(!s.all()[0].stale);
    }

    #[test]
    fn a_missing_file_marks_its_bookmarks_stale() {
        let mut s = store(&[("a.ts", 1), ("b.ts", 1)]);
        let ids = s.mark_file_missing("a.ts");
        assert_eq!(ids.len(), 1);
        assert!(s.for_path("a.ts").all(|b| b.stale));
        assert!(s.for_path("b.ts").all(|b| !b.stale));
        assert!(s.mark_file_missing("a.ts").is_empty());
    }

    #[test]
    fn the_stored_form_round_trips() {
        let mut s = store(&[("a.ts", 1), ("a.ts", 5), ("b.ts", 2)]);
        let id = s.all()[1].id;
        s.set_mnemonic(id, Some(7)).unwrap();
        s.set_description(id, "the entry point").unwrap();
        s.reanchor("b.ts", &["x"]);
        let mut back = BookmarkStore::from_json(&s.to_json().unwrap()).unwrap();
        assert_eq!(back.all(), s.all());
        // New ids continue after the largest.
        let Toggled::Added(b) = back.toggle("c.ts", 0, "") else {
            panic!("added");
        };
        assert!(b.id > s.all().iter().map(|b| b.id).max().unwrap());
    }

    #[test]
    fn a_damaged_or_newer_file_is_refused_and_duplicates_are_dropped() {
        assert!(matches!(
            BookmarkStore::from_json("not json"),
            Err(BookmarkError::Invalid(_))
        ));
        assert_eq!(
            BookmarkStore::from_json(r#"{"version": 9, "bookmarks": []}"#),
            Err(BookmarkError::UnsupportedVersion(9))
        );
        let text = r#"{"version": 1, "bookmarks": [
            {"id": 1, "path": "a.ts", "line": 3, "mnemonic": 4, "description": "", "anchor": ""},
            {"id": 2, "path": "a.ts", "line": 3, "mnemonic": null, "description": "", "anchor": ""},
            {"id": 3, "path": "a.ts", "line": 8, "mnemonic": 4, "description": "", "anchor": ""},
            {"id": 4, "path": "a.ts", "line": 9, "mnemonic": 12, "description": "", "anchor": ""}
        ]}"#;
        let s = BookmarkStore::from_json(text).unwrap();
        assert_eq!(lines(&s, "a.ts"), [3, 8, 9]);
        let mnemonics: Vec<_> = s.all().iter().map(|b| b.mnemonic).collect();
        assert_eq!(
            mnemonics,
            [Some(4), None, None],
            "one holder per mnemonic, none above 9"
        );
    }
}
