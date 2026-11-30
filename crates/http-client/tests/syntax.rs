//! The syntax elements one by one, and what each kind of mistake reports.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use ferrule_http_client::{BodyPart, HttpFile, Request, Severity, parse};

/// A file with one request and nothing to complain about.
fn one(text: &str) -> Request {
    let file = parse(text);
    assert!(file.diagnostics.is_empty(), "{:?}", file.diagnostics);
    assert_eq!(file.requests.len(), 1, "{:?}", file.requests);
    file.requests.into_iter().next().unwrap()
}

/// `(line, message)` of every error.
fn errors(file: &HttpFile) -> Vec<(u32, String)> {
    file.errors().map(|d| (d.line, d.message.clone())).collect()
}

fn text(part: &BodyPart) -> (&str, u32) {
    match part {
        BodyPart::Text { text, line } => (text.as_str(), *line),
        BodyPart::File { .. } => panic!("expected text, found a file"),
    }
}

fn file_part(part: &BodyPart) -> (&str, bool, u32) {
    match part {
        BodyPart::File {
            path,
            substitute,
            line,
        } => (path.as_str(), *substitute, *line),
        BodyPart::Text { .. } => panic!("expected a file, found text"),
    }
}

// Separators and titles

#[test]
fn hashes_separate_requests_and_the_rest_of_the_line_is_the_title() {
    let file = parse(
        "### First\nGET https://x.test/1\n###   Second one  \nGET https://x.test/2\n####\nGET https://x.test/3\n",
    );
    assert!(file.diagnostics.is_empty());
    let titles: Vec<Option<&str>> = file.requests.iter().map(|r| r.title.as_deref()).collect();
    assert_eq!(titles, [Some("First"), Some("Second one"), None]);
    let urls: Vec<&str> = file.requests.iter().map(|r| r.url.as_str()).collect();
    assert_eq!(
        urls,
        ["https://x.test/1", "https://x.test/2", "https://x.test/3"]
    );
}

#[test]
fn a_file_without_any_separator_is_one_request() {
    let request = one("GET https://x.test/\nAccept: */*\n");
    assert_eq!(request.title, None);
    assert_eq!(request.first_line, 1);
}

#[test]
fn empty_and_comment_only_input_has_no_requests_and_no_complaints() {
    for text in [
        "",
        "\n\n",
        "# only a comment",
        "// and another\n",
        "###",
        "###\n###\n###\n",
    ] {
        let file = parse(text);
        assert!(file.requests.is_empty(), "{text:?}");
        assert!(
            file.diagnostics.is_empty(),
            "{text:?}: {:?}",
            file.diagnostics
        );
    }
}

// Comments

#[test]
fn hash_and_slash_comments_are_ignored_before_the_request_and_between_headers() {
    let request = one("# one\n// two\n\nGET https://x.test/\n# between\nA: 1\n// again\nB: 2\n");
    let headers: Vec<(&str, &str, u32)> = request
        .headers
        .iter()
        .map(|h| (h.name.as_str(), h.value.as_str(), h.line))
        .collect();
    assert_eq!(headers, [("A", "1", 6), ("B", "2", 8)]);
    assert_eq!(request.line, 4);
}

#[test]
fn comment_marks_in_a_body_are_text() {
    let request = one("POST https://x.test/\n\n# not a comment\n// nor this\n<html>\n");
    assert_eq!(request.body.len(), 1);
    assert_eq!(
        text(&request.body[0]),
        ("# not a comment\n// nor this\n<html>", 3)
    );
}

// The request line

#[test]
fn request_line_forms() {
    let cases = [
        ("GET https://a.test/x", "GET", "https://a.test/x", None),
        ("https://a.test/x", "GET", "https://a.test/x", None),
        ("/relative", "GET", "/relative", None),
        ("{{host}}/x", "GET", "{{host}}/x", None),
        (
            "DELETE /items/1 HTTP/1.1",
            "DELETE",
            "/items/1",
            Some("HTTP/1.1"),
        ),
        (
            "https://a.test/y HTTP/2",
            "GET",
            "https://a.test/y",
            Some("HTTP/2"),
        ),
        (
            "PROPFIND https://a.test/dav",
            "PROPFIND",
            "https://a.test/dav",
            None,
        ),
        (
            "  PATCH   https://a.test/p  ",
            "PATCH",
            "https://a.test/p",
            None,
        ),
    ];
    for (line, method, url, version) in cases {
        let request = one(line);
        assert_eq!(request.method, method, "{line}");
        assert_eq!(request.url, url, "{line}");
        assert_eq!(request.version.as_deref(), version, "{line}");
    }
}

#[test]
fn a_request_line_that_is_wrong_is_reported_on_its_line_and_the_request_is_dropped() {
    let cases = [
        (
            "get https://a.test",
            "unknown method 'get' (a method is upper case, like GET)",
        ),
        ("FETCH https://a.test", "unknown method 'FETCH'"),
        (
            "GET https://a.test HTTP/x",
            "expected an HTTP version like HTTP/1.1, found 'HTTP/x'",
        ),
        (
            "GET https://a.test/a b",
            "expected an HTTP version like HTTP/1.1, found 'b'",
        ),
        (
            "GET https://a.test HTTP/1.1 extra",
            "a request line has at most three parts: METHOD URL HTTP/version (no spaces in the URL)",
        ),
        ("GET", "expected a request line ('METHOD URL'), found 'GET'"),
        (
            "hello",
            "expected a request line ('METHOD URL'), found 'hello'",
        ),
    ];
    for (line, message) in cases {
        // Two comment lines first: the error is on line 3.
        let file = parse(&format!("# a\n\n{line}\nAccept: x\n"));
        assert_eq!(errors(&file), [(3, message.to_owned())], "{line}");
        assert!(file.requests.is_empty(), "{line}");
    }
}

#[test]
fn a_bad_request_does_not_stop_the_next_one() {
    let file = parse("get https://a.test\nA: 1\n\nbody\n###\nGET https://a.test/ok\n");
    assert_eq!(errors(&file).len(), 1);
    assert_eq!(file.requests.len(), 1);
    assert_eq!(file.requests[0].url, "https://a.test/ok");
}

#[test]
fn query_lines_that_start_with_white_space_continue_the_url() {
    let request = one("GET https://a.test/search\n  ?q=rust\n\t&page=2\nAccept: */*\n");
    assert_eq!(request.url, "https://a.test/search?q=rust&page=2");
    assert_eq!(request.headers.len(), 1);
}

// Headers

#[test]
fn header_names_and_values() {
    let request = one("GET https://a.test\nHost: a.test:8080\nX-Empty:\nAccept:   text/html  \n");
    let headers: Vec<(&str, &str, u32)> = request
        .headers
        .iter()
        .map(|h| (h.name.as_str(), h.value.as_str(), h.line))
        .collect();
    assert_eq!(
        headers,
        [
            ("Host", "a.test:8080", 2),
            ("X-Empty", "", 3),
            ("Accept", "text/html", 4)
        ]
    );
}

#[test]
fn a_bad_header_is_reported_and_drops_its_request() {
    for bad in ["not a header line", "Bad Name: x", ": no name", "@a = 1"] {
        let file = parse(&format!("GET https://a.test\nA: 1\n{bad}\n"));
        let found = errors(&file);
        assert_eq!(found.len(), 1, "{bad}");
        assert_eq!(found[0].0, 3, "{bad}");
        assert!(
            found[0].1.starts_with("invalid header"),
            "{bad}: {}",
            found[0].1
        );
        assert!(file.requests.is_empty(), "{bad}");
    }
}

// Bodies

#[test]
fn a_body_keeps_inner_blank_lines_and_drops_the_outer_ones() {
    let request =
        one("POST https://a.test\nContent-Type: text/plain\n\n\n\nline one\n\n\nline four\n\n\n");
    assert_eq!(request.body.len(), 1);
    // Blank lines before the text and after it are not part of the body.
    assert_eq!(text(&request.body[0]), ("line one\n\n\nline four", 6));
}

#[test]
fn a_body_may_follow_the_request_line_directly() {
    let request = one("POST https://a.test\n\nplain");
    assert_eq!(text(&request.body[0]), ("plain", 3));
    assert!(request.headers.is_empty());
}

#[test]
fn a_request_without_a_blank_line_has_no_body() {
    let request = one("GET https://a.test\nAccept: x");
    assert!(request.body.is_empty());
}

#[test]
fn the_next_separator_ends_the_body() {
    let file = parse("POST https://a.test\n\nbody\n### Next\nGET https://a.test/2\n");
    assert_eq!(file.requests.len(), 2);
    assert_eq!(text(&file.requests[0].body[0]), ("body", 3));
    assert_eq!(file.requests[1].title.as_deref(), Some("Next"));
}

#[test]
fn file_references_in_a_body() {
    let request = one("POST https://a.test\n\n< ./a.json\n<@ ./b.json\n<@utf-8 ./c.json\n");
    let parts: Vec<(&str, bool, u32)> = request.body.iter().map(file_part).collect();
    assert_eq!(
        parts,
        [
            ("./a.json", false, 3),
            ("./b.json", true, 4),
            ("./c.json", true, 5)
        ]
    );
}

#[test]
fn text_and_files_can_alternate() {
    let request = one("POST https://a.test\n\n--x\ncontent\n< ./f.bin\n--x--\n");
    assert_eq!(request.body.len(), 3);
    assert_eq!(text(&request.body[0]), ("--x\ncontent", 3));
    assert_eq!(file_part(&request.body[1]), ("./f.bin", false, 5));
    assert_eq!(text(&request.body[2]), ("--x--", 6));
}

#[test]
fn a_file_reference_without_a_path_is_an_error() {
    for line in ["<  ", "<@", "<@ "] {
        let file = parse(&format!("POST https://a.test\n\n{line}\n"));
        let found = errors(&file);
        assert_eq!(found.len(), 1, "{line:?}");
        assert_eq!(found[0].0, 3, "{line:?}");
        assert!(found[0].1.contains("needs a path"), "{line:?}");
        assert!(file.requests.is_empty(), "{line:?}");
    }
}

#[test]
fn response_handlers_are_ignored_with_a_warning() {
    let file = parse(
        "GET https://a.test\n\n> {% client.global.set('a', 1); %}\n###\nGET https://a.test/2\n\n>> out.txt\n",
    );
    assert!(!file.has_errors());
    assert_eq!(file.requests.len(), 2);
    assert!(file.requests.iter().all(|r| r.body.is_empty()));
    let warnings: Vec<u32> = file
        .diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Warning)
        .map(|d| d.line)
        .collect();
    assert_eq!(warnings, [3, 7]);
}

// Variables

#[test]
fn variables_are_defined_with_at_name_equals_value() {
    let file = parse("@a = 1\n@b=2\n@c = x = y\n@d =\nGET {{a}}\n");
    assert!(file.diagnostics.is_empty());
    let variables: Vec<(&str, &str, u32)> = file
        .variables
        .iter()
        .map(|v| (v.name.as_str(), v.value.as_str(), v.line))
        .collect();
    assert_eq!(
        variables,
        [
            ("a", "1", 1),
            ("b", "2", 2),
            ("c", "x = y", 3),
            ("d", "", 4)
        ]
    );
    assert_eq!(file.requests[0].url, "{{a}}");
}

#[test]
fn a_request_sees_only_the_variables_defined_before_it() {
    let file = parse("@a = 1\nGET https://x.test/1\n\n###\n@b = 2\nGET https://x.test/2\n");
    let first = file.variables_for(&file.requests[0]);
    let second = file.variables_for(&file.requests[1]);
    assert_eq!(
        first.iter().map(|v| v.name.as_str()).collect::<Vec<_>>(),
        ["a"]
    );
    assert_eq!(
        second.iter().map(|v| v.name.as_str()).collect::<Vec<_>>(),
        ["a", "b"]
    );
}

#[test]
fn a_bad_variable_is_reported_but_the_request_stays() {
    let file = parse("@oops\n@bad name = 1\n@ = 2\nGET https://a.test\n");
    let found = errors(&file);
    assert_eq!(found.len(), 3);
    assert_eq!(found[0].0, 1);
    assert!(found[0].1.contains("'@name = value'"));
    assert_eq!(found[1].0, 2);
    assert!(found[1].1.contains("is not a variable name"));
    assert_eq!(found[2].0, 3);
    assert_eq!(file.requests.len(), 1);
    assert!(file.variables.is_empty());
}

// Names, titles and directives

#[test]
fn a_request_is_named_with_at_name_in_either_comment_style() {
    assert_eq!(
        one("# @name login\nGET https://x.test").name.as_deref(),
        Some("login")
    );
    assert_eq!(
        one("// @name  spaced \nGET https://x.test").name.as_deref(),
        Some("spaced")
    );
    assert_eq!(
        one("#@name tight\nGET https://x.test").name.as_deref(),
        Some("tight")
    );
}

#[test]
fn a_name_must_be_a_word() {
    for bad in ["# @name", "# @name has space", "# @name semi;colon"] {
        let file = parse(&format!("{bad}\nGET https://x.test\n"));
        let found = errors(&file);
        assert_eq!(found.len(), 1, "{bad}");
        assert_eq!(found[0].0, 1, "{bad}");
        assert!(found[0].1.starts_with("@name needs a name"), "{bad}");
        assert_eq!(file.requests.len(), 1, "{bad}");
        assert_eq!(file.requests[0].name, None, "{bad}");
    }
}

#[test]
fn two_names_on_one_request_and_a_name_without_a_request_are_errors() {
    let file = parse("# @name a\n# @name b\nGET https://x.test\n");
    assert_eq!(
        errors(&file),
        [(2, "@name is given twice for one request".to_owned())]
    );
    assert_eq!(file.requests[0].name.as_deref(), Some("a"));

    let file = parse("# @name lonely\n");
    assert_eq!(
        errors(&file),
        [(1, "@name 'lonely' is not followed by a request".to_owned())]
    );
}

#[test]
fn a_name_used_twice_in_a_file_drops_the_second_request() {
    let file = parse("# @name a\nGET https://x.test/1\n###\n# @name a\nGET https://x.test/2\n");
    assert_eq!(
        errors(&file),
        [(
            4,
            "the request name 'a' is already used on line 1".to_owned()
        )]
    );
    assert_eq!(file.requests.len(), 1);
    assert_eq!(file.request_named("a").unwrap().url, "https://x.test/1");
    assert!(file.request_named("b").is_none());
}

#[test]
fn other_at_comments_are_directives() {
    let request =
        one("# @no-redirect\n# @timeout 30\n// @note   a longer value \nGET https://x.test\n");
    let directives: Vec<(&str, Option<&str>, u32)> = request
        .directives
        .iter()
        .map(|d| (d.name.as_str(), d.value.as_deref(), d.line))
        .collect();
    assert_eq!(
        directives,
        [
            ("no-redirect", None, 1),
            ("timeout", Some("30"), 2),
            ("note", Some("a longer value"), 3)
        ]
    );
}

// Lines of a block

#[test]
fn a_line_belongs_to_the_request_whose_block_contains_it() {
    let file = parse("### A\nGET https://x.test/1\nH: 1\n\n### B\nGET https://x.test/2\n");
    let name_at = |line: u32| file.request_at_line(line).map(|r| r.title.clone().unwrap());
    assert_eq!(name_at(1).as_deref(), Some("A"));
    assert_eq!(name_at(3).as_deref(), Some("A"));
    assert_eq!(name_at(4), None, "the blank line between the blocks");
    assert_eq!(name_at(5).as_deref(), Some("B"));
    assert_eq!(name_at(6).as_deref(), Some("B"));
    assert_eq!(name_at(7), None);
}

#[test]
fn diagnostics_read_as_a_sentence_with_the_line() {
    let file = parse("\n\nget https://a.test\n");
    assert_eq!(
        file.diagnostics[0].to_string(),
        "line 3: error: unknown method 'get' (a method is upper case, like GET)"
    );
}
