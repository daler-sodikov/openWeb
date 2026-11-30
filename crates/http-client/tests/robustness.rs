//! Malformed input never panics: the parser reports and goes on.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use ferrule_http_client::{dump, parse};

/// Every prefix and every suffix of a nasty file, cut on character borders.
#[test]
fn every_cut_of_a_hostile_file_parses_without_panicking() {
    let text = "@a = {{b}}\n@b={{a}}\n###\n# @name\n// @name x\nGET\n\n< \n<@ \n###\n\
                POST http://x HTTP/9\r\n  ?q=1\nBad header\n\n{{\n}}\n{{unclosed\n> {%\n>> \n\
                ### é日本\n@ = \n@=x\nFOO bar baz qux\n\u{feff}\u{0}\n";
    for (index, _) in text.char_indices() {
        let _ = dump(&parse(&text[..index]));
        let _ = dump(&parse(&text[index..]));
    }
}

#[test]
fn odd_inputs_parse_without_panicking() {
    for input in [
        "",
        "\n",
        "\r\n\r\n",
        "###",
        "###\n###\n###",
        "@",
        "@x",
        "{{",
        "}}",
        "GET",
        "GET \n",
        "\u{0}\u{1}\u{2}",
        &"#".repeat(10_000),
        &"GET http://x\n".repeat(1_000),
        &"{{a}}".repeat(5_000),
    ] {
        let file = parse(input);
        let _ = dump(&file);
    }
}

#[test]
fn every_error_has_a_line_inside_the_file() {
    let text = "GET\n###\nPOST\nBad: \n\n@x\n###\nfoo bar baz qux\n";
    let file = parse(text);
    let lines = u32::try_from(text.lines().count()).unwrap();
    assert!(file.errors().count() > 0);
    for diagnostic in file.errors() {
        assert!(
            (1..=lines).contains(&diagnostic.line),
            "line {} outside 1..={lines}: {}",
            diagnostic.line,
            diagnostic.message
        );
    }
}
