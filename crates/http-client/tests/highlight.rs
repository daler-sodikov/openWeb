//! Golden highlight tests: every `fixtures/http/<name>.http` is highlighted
//! and compared with `fixtures/http/<name>.highlight.golden`. Run with
//! `UPDATE_GOLDEN=1 cargo test` to rewrite the expectations, then review the
//! diff by hand.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::path::PathBuf;

use ferrule_buffer::Point;
use ferrule_syntax::{LanguageRegistry, SyntaxTree, render_highlights};

fn dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/http")
}

#[test]
fn golden_highlights() {
    let update = std::env::var_os("UPDATE_GOLDEN").is_some();
    let mut checked = 0;
    for entry in fs::read_dir(dir()).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|ext| ext != "http") {
            continue;
        }
        let input = fs::read_to_string(&path).unwrap();
        let actual = render_highlights(ferrule_http_client::language(), &input, None).unwrap();
        let golden = path.with_extension("highlight.golden");
        if update {
            fs::write(&golden, &actual).unwrap();
        } else {
            let expected = fs::read_to_string(&golden).unwrap_or_else(|_| {
                panic!("missing {}; run with UPDATE_GOLDEN=1", golden.display())
            });
            for (index, (got, want)) in actual.lines().zip(expected.lines()).enumerate() {
                assert_eq!(got, want, "{}, line {}", path.display(), index + 1);
            }
            assert_eq!(actual, expected, "{}", path.display());
        }
        checked += 1;
    }
    assert!(checked >= 2, "expected the .http fixtures, found {checked}");
}

#[test]
fn the_registry_finds_the_language_by_extension_and_name() {
    let mut registry = LanguageRegistry::default();
    registry.register(ferrule_http_client::language()).unwrap();
    for file in ["a.http", "b.REST", "dir/c.http"] {
        let found = registry.for_path(std::path::Path::new(file));
        assert_eq!(found.map(|l| l.id()), Some("http"), "{file}");
    }
    assert!(registry.for_name("rest").is_some());
    assert!(registry.for_path(std::path::Path::new("a.txt")).is_none());
}

#[test]
fn a_tree_highlights_a_range_and_forgets_it_after_an_edit() {
    let mut registry = LanguageRegistry::default();
    registry.register(ferrule_http_client::language()).unwrap();
    let language = registry.for_name("http").unwrap();
    let mut tree = SyntaxTree::new(language).unwrap();
    let mut rope = ferrule_buffer::Rope::from_str("GET http://x.test/\n");
    let all = tree.highlight(&rope, 0..rope.len_bytes());
    assert_eq!(all.len(), 2, "{all:?}");
    // Only the first line's second word.
    let part = tree.highlight(&rope, 6..10);
    assert_eq!(part.len(), 1);
    assert_eq!((part[0].start, part[0].end), (6, 10));

    // After an edit the spans are computed again, not served from the cache.
    let edit = ferrule_buffer::ByteEdit {
        start_byte: 0,
        old_end_byte: 3,
        new_end_byte: 4,
        start_point: Point { row: 0, column: 0 },
        old_end_point: Point { row: 0, column: 3 },
        new_end_point: Point { row: 0, column: 4 },
    };
    rope.remove(0..3);
    rope.insert(0, "POST");
    tree.edit(&[edit]);
    let again = tree.highlight(&rope, 0..rope.len_bytes());
    assert_eq!((again[0].start, again[0].end), (0, 4));
}
