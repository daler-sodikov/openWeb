//! Completion, go to definition and diagnostics of `.http` text.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use ferrule_http_client::{
    CompletionKind, Completions, Definition, EnvFileKind, EnvText, LangContext, Severity, complete,
    definition, diagnose, env_keys,
};

const SHARED: &str = r#"{
  "$shared": { "version": "v1" },
  "dev": { "host": "http://localhost:8080", "token": "dev-token" },
  "prod": { "host": "https://api.example.com" }
}
"#;

const PRIVATE: &str = r#"{
  "dev": { "token": "SECRET-DEV" }
}"#;

fn env_files() -> Vec<EnvText<'static>> {
    vec![
        EnvText {
            kind: EnvFileKind::Shared,
            text: SHARED,
        },
        EnvText {
            kind: EnvFileKind::Private,
            text: PRIVATE,
        },
    ]
}

/// Splits `text` at the `|` that marks the caret.
fn caret(marked: &str) -> (String, usize) {
    let offset = marked.find('|').expect("a caret marker");
    (marked.replacen('|', "", 1), offset)
}

fn labels(completions: &Completions) -> Vec<&str> {
    let mut labels: Vec<&str> = completions.items.iter().map(|i| i.label.as_str()).collect();
    labels.sort_unstable();
    labels
}

fn complete_at(marked: &str, context: &LangContext<'_>) -> Option<(Completions, String)> {
    let (text, offset) = caret(marked);
    complete(&text, offset, context).map(|c| (c, text))
}

// env_keys

#[test]
fn env_keys_lists_names_and_positions_without_values() {
    let keys = env_keys(SHARED, EnvFileKind::Shared);
    let found: Vec<(&str, &str, u32, u32)> = keys
        .iter()
        .map(|k| (k.environment.as_str(), k.name.as_str(), k.line, k.column))
        .collect();
    assert_eq!(
        found,
        [
            ("$shared", "version", 1, 16),
            ("dev", "host", 2, 12),
            ("dev", "token", 2, 45),
            ("prod", "host", 3, 13),
        ]
    );
}

#[test]
fn env_keys_reads_what_it_can_from_broken_json() {
    let keys = env_keys("{ \"dev\": { \"a\": \"1\", \"b\": ", EnvFileKind::Private);
    let names: Vec<&str> = keys.iter().map(|k| k.name.as_str()).collect();
    assert_eq!(names, ["a", "b"]);
    assert!(env_keys("", EnvFileKind::Shared).is_empty());
    assert!(env_keys("\"unterminated", EnvFileKind::Shared).is_empty());
    assert!(env_keys("[{\"a\": {\"b\": 1}}]", EnvFileKind::Shared).is_empty());
}

#[test]
fn env_keys_ignores_strings_that_only_look_like_keys() {
    let text = r#"{"dev": {"url": "http://x/a:b", "note": "\"quoted\": yes", "k": 1}}"#;
    let names: Vec<String> = env_keys(text, EnvFileKind::Shared)
        .into_iter()
        .map(|k| k.name)
        .collect();
    assert_eq!(names, ["url", "note", "k"]);
}

#[test]
fn env_key_columns_count_utf16_units() {
    let keys = env_keys("{\"dev\": {\"😀\": 1, \"b\": 2}}", EnvFileKind::Shared);
    // The emoji is two UTF-16 units wide (and four bytes): "b" is at 19, where
    // counting chars would say 18 and counting bytes 21.
    assert_eq!(keys[0].column, 10);
    assert_eq!(keys[1].column, 19);
}

// Completion

#[test]
fn variables_come_from_the_file_the_environment_and_the_dynamic_ones() {
    let files = env_files();
    let context = LangContext {
        env_files: &files,
        active_environment: None,
    };
    let (found, _) = complete_at("@base = x\n\n### A\nGET {{|\n", &context).expect("completion");
    assert_eq!(
        labels(&found),
        ["$timestamp", "base", "host", "token", "version"]
    );
    let detail = |name: &str| {
        found
            .items
            .iter()
            .find(|i| i.label == name)
            .and_then(|i| i.detail.clone())
            .unwrap()
    };
    assert_eq!(detail("base"), "file variable");
    assert_eq!(detail("host"), "environment: dev, prod");
    assert_eq!(detail("version"), "environment: all environments");
    assert_eq!(detail("$timestamp"), "dynamic variable");
    assert!(
        found
            .items
            .iter()
            .all(|i| i.kind == CompletionKind::Variable)
    );
}

#[test]
fn only_the_active_environment_and_shared_apply() {
    let files = env_files();
    let context = LangContext {
        env_files: &files,
        active_environment: Some("prod"),
    };
    let (found, _) = complete_at("GET {{|", &context).unwrap();
    assert_eq!(labels(&found), ["$timestamp", "host", "version"]);
}

#[test]
fn a_variable_defined_after_the_request_is_not_offered() {
    let context = LangContext::default();
    let (found, _) = complete_at(
        "@a = 1\n### R\nGET {{|\n### Next\n@later = 2\nGET /\n",
        &context,
    )
    .unwrap();
    assert!(labels(&found).contains(&"a"));
    assert!(!labels(&found).contains(&"later"));
    // But the next request sees both.
    let (next, _) = complete_at(
        "@a = 1\n### R\nGET /\n### Next\n@b = 2\nGET {{|\n",
        &context,
    )
    .unwrap();
    assert!(labels(&next).contains(&"a"));
    assert!(labels(&next).contains(&"b"));
}

#[test]
fn the_replaced_prefix_starts_after_the_braces_and_spaces() {
    let context = LangContext::default();
    let (found, text) = complete_at("@host = x\nGET {{  ho|", &context).unwrap();
    assert_eq!(&text[found.from..], "ho");
    let (found, text) = complete_at("@host = x\nGET {{|", &context).unwrap();
    assert_eq!(&text[found.from..], "");
}

#[test]
fn the_closing_braces_are_added_only_when_missing() {
    let context = LangContext::default();
    let (open, _) = complete_at("@a = 1\nGET {{|", &context).unwrap();
    let a = open.items.iter().find(|i| i.label == "a").unwrap();
    assert_eq!(a.insert, "a}}");
    // The editor closes `{` pairs: the braces are already there.
    let (closed, _) = complete_at("@a = 1\nGET {{|}}", &context).unwrap();
    let a = closed.items.iter().find(|i| i.label == "a").unwrap();
    assert_eq!(a.insert, "a");
    let (spaced, _) = complete_at("@a = 1\nGET {{| }}", &context).unwrap();
    assert_eq!(
        spaced.items.iter().find(|i| i.label == "a").unwrap().insert,
        "a"
    );
    // Inside a reference that is already closed.
    let (inside, _) = complete_at("@a = 1\nGET {{|old}}", &context).unwrap();
    assert_eq!(
        inside.items.iter().find(|i| i.label == "a").unwrap().insert,
        "a"
    );
}

#[test]
fn variables_complete_in_headers_bodies_variable_values_and_file_paths() {
    let context = LangContext::default();
    for marked in [
        "@a = 1\nGET /\nX: Bearer {{|\n",
        "@a = 1\nPOST /\n\n{\"k\": \"{{|\n",
        "@a = 1\n@b = {{|\n",
        "@a = 1\nPOST /\n\n< {{|\n",
        "@a = 1\nGET /\n  ?q={{|\n",
    ] {
        let (found, _) = complete_at(marked, &context).unwrap_or_else(|| panic!("{marked:?}"));
        assert!(labels(&found).contains(&"a"), "{marked:?}");
    }
}

#[test]
fn nothing_completes_in_comments_titles_or_outside_braces() {
    let context = LangContext::default();
    for marked in [
        "# note {{|\n",
        "// note {{|\n",
        "### title {{|\n",
        "GET /a {{x}}|\nAccept: x\n",
        "GET /|\n",
        "GET http://x.test/path |\n",
        "GET /\nAccept: json|\n",
        "GET /\nAccept: a b|\n",
    ] {
        assert!(complete_at(marked, &context).is_none(), "{marked:?}");
    }
}

#[test]
fn methods_complete_on_an_empty_line_and_the_first_word() {
    let context = LangContext::default();
    for marked in [
        "|",
        "|\n",
        "\n\n|",
        "### A\n|\n",
        "@a = 1\n\nPO|",
        "### A\n# c\n  GE|",
    ] {
        let (found, text) = complete_at(marked, &context).unwrap_or_else(|| panic!("{marked:?}"));
        assert!(labels(&found).contains(&"GET"), "{marked:?}");
        assert!(labels(&found).contains(&"POST"), "{marked:?}");
        assert!(
            found.items.iter().all(|i| i.kind == CompletionKind::Method),
            "{marked:?}"
        );
        assert!(text.is_char_boundary(found.from));
    }
    let (found, text) = complete_at("GET /\n\n### B\nPO|", &context).unwrap();
    assert_eq!(&text[found.from..], "PO");
    let post = found.items.iter().find(|i| i.label == "POST").unwrap();
    assert_eq!(post.insert, "POST ");
}

#[test]
fn methods_are_not_offered_after_the_method_or_in_a_body() {
    let context = LangContext::default();
    assert!(complete_at("GET |", &context).is_none());
    assert!(complete_at("GET /\n\n|\n", &context).is_none());
    assert!(complete_at("POST /\n\n{\"a\": 1}\nGE|", &context).is_none());
}

#[test]
fn header_names_complete_after_the_request_line() {
    let context = LangContext::default();
    for marked in [
        "GET /\n|",
        "GET /\nAcc|",
        "GET /\nAccept: a\nCon|\n",
        "GET /\n|\n",
    ] {
        let (found, text) = complete_at(marked, &context).unwrap_or_else(|| panic!("{marked:?}"));
        assert!(labels(&found).contains(&"Content-Type"), "{marked:?}");
        assert!(
            found
                .items
                .iter()
                .all(|i| i.kind == CompletionKind::Property),
            "{marked:?}"
        );
        assert!(text.is_char_boundary(found.from));
    }
    let (found, text) = complete_at("GET /\nAcc|", &context).unwrap();
    assert_eq!(&text[found.from..], "Acc");
    let content_type = found
        .items
        .iter()
        .find(|i| i.label == "Content-Type")
        .unwrap();
    assert_eq!(content_type.insert, "Content-Type: ");
}

#[test]
fn header_names_are_not_offered_in_values_or_after_the_headers() {
    let context = LangContext::default();
    assert!(complete_at("GET /\nAccept: |", &context).is_none());
    assert!(complete_at("GET /\nAccept: x\n\nCon|", &context).is_none());
    assert!(complete_at("GET /\nAccept: x\n\n\n|", &context).is_none());
}

#[test]
fn a_caret_in_the_middle_of_a_multibyte_line_does_not_panic() {
    let context = LangContext::default();
    let text = "@ä = 1\nGET /é{{ä}}\n";
    for offset in 0..=text.len() + 3 {
        let _ = complete(text, offset, &context);
        let _ = definition(text, offset, &context);
    }
}

// Go to definition

#[test]
fn a_reference_goes_to_its_file_variable() {
    let context = LangContext::default();
    let (text, offset) = caret("# c\n  @base = x\n\n### R\nGET {{ba|se}}/a\n");
    let found = definition(&text, offset, &context);
    // The name starts after the indent and the `@`.
    assert_eq!(found, [Definition::File { line: 1, column: 3 }]);
}

#[test]
fn the_latest_definition_before_the_request_wins_and_later_ones_do_not_count() {
    let context = LangContext::default();
    let (text, offset) = caret("@a = 1\n@a = 2\n### R\nGET {|{a}}\n@a = 3\n");
    let found = definition(&text, offset, &context);
    assert_eq!(found, [Definition::File { line: 1, column: 1 }]);
}

#[test]
fn the_braces_and_the_name_both_count_as_the_reference() {
    let context = LangContext::default();
    for marked in [
        "@a = 1\nGET |{{a}}",
        "@a = 1\nGET {{a|}}",
        "@a = 1\nGET {{a}}|",
        "@a = 1\nGET /\nX: {{ a |}}",
    ] {
        let (text, offset) = caret(marked);
        assert_eq!(definition(&text, offset, &context).len(), 1, "{marked:?}");
    }
    let (text, offset) = caret("@a = 1\nGET {{a}} |x");
    assert!(definition(&text, offset, &context).is_empty());
}

#[test]
fn an_environment_variable_goes_to_the_environment_file() {
    let files = env_files();
    let context = LangContext {
        env_files: &files,
        active_environment: Some("prod"),
    };
    let (text, offset) = caret("GET {{ho|st}}\n");
    let found = definition(&text, offset, &context);
    assert_eq!(
        found,
        [Definition::Environment {
            file: EnvFileKind::Shared,
            environment: "prod".into(),
            line: 3,
            column: 13,
        }]
    );
}

#[test]
fn the_private_file_beats_the_shared_one_and_shared_beats_dollar_shared() {
    let files = env_files();
    let dev = LangContext {
        env_files: &files,
        active_environment: Some("dev"),
    };
    let (text, offset) = caret("GET {{to|ken}}\n");
    let found = definition(&text, offset, &dev);
    assert_eq!(found.len(), 1);
    assert!(matches!(
        &found[0],
        Definition::Environment { file: EnvFileKind::Private, environment, .. } if environment == "dev"
    ));
    let (text, offset) = caret("GET {{ver|sion}}\n");
    let found = definition(&text, offset, &dev);
    assert!(matches!(
        &found[0],
        Definition::Environment { file: EnvFileKind::Shared, environment, .. } if environment == "$shared"
    ));
}

#[test]
fn without_an_active_environment_every_definition_is_offered() {
    let files = env_files();
    let context = LangContext {
        env_files: &files,
        active_environment: None,
    };
    let (text, offset) = caret("GET {{ho|st}}\n");
    let found = definition(&text, offset, &context);
    let environments: Vec<&str> = found
        .iter()
        .map(|d| match d {
            Definition::Environment { environment, .. } => environment.as_str(),
            Definition::File { .. } => "file",
        })
        .collect();
    assert_eq!(environments, ["dev", "prod"]);
}

#[test]
fn a_file_variable_hides_the_environment_one() {
    let files = env_files();
    let context = LangContext {
        env_files: &files,
        active_environment: Some("dev"),
    };
    let (text, offset) = caret("@host = x\nGET {{ho|st}}\n");
    assert!(matches!(
        definition(&text, offset, &context).as_slice(),
        [Definition::File { line: 0, .. }]
    ));
}

#[test]
fn an_undefined_or_dynamic_variable_has_no_definition() {
    let context = LangContext::default();
    for marked in ["GET {{mi|ssing}}", "GET {{$time|stamp}}", "GET /a|b"] {
        let (text, offset) = caret(marked);
        assert!(definition(&text, offset, &context).is_empty(), "{marked:?}");
    }
}

// Diagnostics

fn messages(text: &str, context: &LangContext<'_>) -> Vec<(String, Severity, String)> {
    diagnose(text, context)
        .into_iter()
        .map(|d| (text[d.start..d.end].to_owned(), d.severity, d.message))
        .collect()
}

#[test]
fn undefined_variables_are_warnings_on_the_name() {
    let context = LangContext::default();
    let found = messages(
        "@a = 1\nGET {{a}}/{{b}}\nX: {{ c }}\n\n{\"k\": \"{{d}}\"}\n",
        &context,
    );
    assert_eq!(
        found,
        [
            (
                "b".into(),
                Severity::Warning,
                "Undefined variable 'b'".into()
            ),
            (
                "c".into(),
                Severity::Warning,
                "Undefined variable 'c'".into()
            ),
            (
                "d".into(),
                Severity::Warning,
                "Undefined variable 'd'".into()
            ),
        ]
    );
}

#[test]
fn variables_of_the_environment_and_the_dynamic_ones_are_defined() {
    let files = env_files();
    let context = LangContext {
        env_files: &files,
        active_environment: None,
    };
    let found = messages(
        "GET {{host}}/{{version}}\nX: {{$timestamp}} {{token}}\n",
        &context,
    );
    assert!(found.is_empty(), "{found:?}");
}

#[test]
fn a_variable_missing_from_the_active_environment_names_where_it_is_defined() {
    let files = env_files();
    let context = LangContext {
        env_files: &files,
        active_environment: Some("prod"),
    };
    let found = messages("GET {{token}}\n", &context);
    assert_eq!(found.len(), 1);
    assert_eq!(
        found[0].2,
        "Variable 'token' is not defined in the environment 'prod' (defined in: dev)"
    );
    assert_eq!(found[0].0, "token");
}

#[test]
fn a_file_variable_is_not_defined_for_requests_before_it() {
    let context = LangContext::default();
    let found = messages("### A\nGET {{a}}\n### B\n@a = 1\nGET {{a}}\n", &context);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].2, "Undefined variable 'a'");
}

#[test]
fn empty_and_unsupported_references_are_reported() {
    let context = LangContext::default();
    let found = messages("GET /{{}}\nX: {{$nope}}\n", &context);
    assert_eq!(found.len(), 2, "{found:?}");
    assert_eq!(found[0].0, "{{}}");
    assert_eq!(found[0].2, "Empty variable reference");
    assert_eq!(found[1].0, "$nope");
    assert!(
        found[1]
            .2
            .starts_with("Unsupported dynamic variable '$nope'")
    );
}

#[test]
fn comments_and_titles_do_not_count_as_references() {
    let context = LangContext::default();
    let found = messages("# {{x}}\n### {{y}}\nGET /\n", &context);
    assert!(found.is_empty(), "{found:?}");
}

#[test]
fn parser_errors_and_warnings_are_reported_on_their_line() {
    let context = LangContext::default();
    let text = "GET /ok\n\n###\nFETCH /x\n\n###\nPOST /y\n\n> {% client.log(1) %}\n";
    let found = diagnose(text, &context);
    let shown: Vec<(&str, Severity)> = found
        .iter()
        .map(|d| (&text[d.start..d.end], d.severity))
        .collect();
    assert_eq!(shown[0], ("FETCH /x", Severity::Error));
    assert_eq!(shown[1].1, Severity::Warning);
    assert!(shown[1].0.starts_with("> {%"));
    assert!(found[0].message.contains("unknown method"));
}

#[test]
fn the_fixture_reports_exactly_the_undefined_names() {
    let text = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/http/intel.http"),
    )
    .unwrap();
    let files = env_files();
    let context = LangContext {
        env_files: &files,
        active_environment: Some("dev"),
    };
    let names: Vec<String> = messages(&text, &context).into_iter().map(|m| m.0).collect();
    assert_eq!(names, ["missing", "$nope"]);
}

#[test]
fn nothing_panics_on_odd_input() {
    let context = LangContext::default();
    for text in [
        "",
        "\u{feff}",
        "{{",
        "}}{{",
        "{{}}",
        "\r\n\r\n",
        "###",
        "@",
        "@=",
        "\u{feff}GET /{{a}}\r\n",
    ] {
        let _ = diagnose(text, &context);
        for offset in 0..=text.len() {
            let _ = complete(text, offset, &context);
            let _ = definition(text, offset, &context);
        }
    }
}
