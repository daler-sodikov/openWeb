//! Golden tests: the fixtures in `fixtures/http/` against their `.golden` dumps.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::PathBuf;

use ferrule_http_client::{dump, parse};

fn fixture(name: &str) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/http")
        .join(name);
    std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()))
}

/// Compares line by line so a failure names the first line that differs.
fn assert_golden(actual: &str, name: &str) {
    let expected = fixture(name);
    for (index, (got, want)) in actual.lines().zip(expected.lines()).enumerate() {
        assert_eq!(got, want, "{name}, line {}", index + 1);
    }
    assert_eq!(
        actual.lines().count(),
        expected.lines().count(),
        "{name}: line count"
    );
    assert_eq!(actual, expected, "{name}");
}

#[test]
fn basic_http_parses_to_its_golden_dump() {
    let file = parse(&fixture("basic.http"));
    assert!(file.diagnostics.is_empty(), "{:?}", file.diagnostics);
    assert_golden(&dump(&file), "basic.golden");
}

#[test]
fn malformed_http_reports_each_problem_on_its_line_and_keeps_the_good_requests() {
    let file = parse(&fixture("malformed.http"));
    assert!(file.has_errors());
    assert_golden(&dump(&file), "malformed.golden");
}

#[test]
fn a_file_with_crlf_line_endings_parses_the_same() {
    let lf = fixture("basic.http");
    let crlf = lf.replace('\n', "\r\n");
    assert_eq!(dump(&parse(&crlf)), dump(&parse(&lf)));
}

#[test]
fn a_byte_order_mark_at_the_start_is_ignored() {
    let text = format!("\u{feff}{}", fixture("basic.http"));
    assert_eq!(dump(&parse(&text)), fixture("basic.golden"));
}
