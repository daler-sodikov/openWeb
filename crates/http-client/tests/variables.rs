//! `{{variable}}` substitution, scopes and environment files.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::PathBuf;

use ferrule_http_client::{
    ENV_FILE, EnvError, Environments, PRIVATE_ENV_FILE, ResolvedBodyPart, SHARED_ENVIRONMENT,
    Scope, expand, is_private_env_file, parse, parse_env_file,
};

fn lookup_from<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
    move |name| {
        pairs
            .iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| (*value).to_owned())
    }
}

// expand

#[test]
fn expand_replaces_every_reference() {
    let lookup = lookup_from(&[("x", "1"), ("y", "2")]);
    let done = expand("a {{x}} b {{ y }} c {{x}}{{y}}", &lookup);
    assert_eq!(done.text, "a 1 b 2 c 12");
    assert!(done.unresolved.is_empty());
}

#[test]
fn expand_leaves_what_it_cannot_resolve_and_says_so() {
    let lookup = lookup_from(&[("x", "1")]);
    let done = expand("{{x}} {{missing}} {{ other }} {{missing}}", &lookup);
    assert_eq!(done.text, "1 {{missing}} {{ other }} {{missing}}");
    assert_eq!(done.unresolved, ["missing", "other", "missing"]);
}

#[test]
fn expand_ignores_an_unclosed_reference_and_keeps_other_text() {
    let lookup = lookup_from(&[("x", "1")]);
    assert_eq!(expand("{{x", &lookup).text, "{{x");
    assert_eq!(expand("a {{x}} {{y", &lookup).text, "a 1 {{y");
    assert_eq!(expand("}} {{", &lookup).text, "}} {{");
    assert_eq!(expand("é{{x}}日本", &lookup).text, "é1日本");
    assert_eq!(expand("", &lookup).text, "");
}

#[test]
fn expand_does_not_expand_what_a_value_contains() {
    // One pass: a value that looks like a reference is text.
    let lookup = lookup_from(&[("x", "{{y}}"), ("y", "2")]);
    assert_eq!(expand("{{x}}", &lookup).text, "{{y}}");
}

// Scope

#[test]
fn a_variable_may_use_other_variables() {
    let mut scope = Scope::new();
    scope.set("base", "https://a.test");
    scope.set("api", "{{base}}/v1");
    scope.set("users", "{{api}}/users");
    assert_eq!(
        scope.get("users").as_deref(),
        Some("https://a.test/v1/users")
    );
    assert_eq!(
        scope.expand("GET {{users}}").text,
        "GET https://a.test/v1/users"
    );
}

#[test]
fn a_cycle_and_a_reference_to_nothing_are_unresolved() {
    let mut scope = Scope::new();
    scope.set("a", "{{b}}");
    scope.set("b", "{{a}}");
    scope.set("self", "x{{self}}");
    scope.set("dangling", "{{nothing}}");
    for name in ["a", "b", "self", "dangling", "undefined"] {
        assert_eq!(scope.get(name), None, "{name}");
    }
    let done = scope.expand("{{a}}");
    assert_eq!(done.text, "{{a}}");
    assert_eq!(done.unresolved, ["a"]);
}

#[test]
fn dynamic_variables_come_from_the_caller() {
    let scope =
        Scope::new().with_dynamic(Box::new(|name| (name == "$uuid").then(|| "u-1".to_owned())));
    assert_eq!(scope.expand("id={{$uuid}}").text, "id=u-1");
    let done = scope.expand("{{$random}}");
    assert_eq!(done.unresolved, ["$random"]);
    // Without a source, a dynamic variable is unresolved, not an empty string.
    let bare = Scope::new();
    assert_eq!(bare.expand("{{$uuid}}").unresolved, ["$uuid"]);
}

#[test]
fn file_variables_override_the_environment_and_a_later_definition_overrides_an_earlier() {
    let environments = Environments::new(
        Some(parse_env_file(r#"{"dev": {"host": "http://env", "token": "t"}}"#).unwrap()),
        None,
    );
    let dev = environments.environment("dev").unwrap();
    let file = parse("@host = https://file\n@host = https://later\nGET {{host}}/x\nX: {{token}}\n");
    let request = &file.requests[0];
    let scope = Scope::for_request(&file, request, Some(&dev));
    assert_eq!(scope.get("host").as_deref(), Some("https://later"));
    assert_eq!(scope.get("token").as_deref(), Some("t"));
    // Without the environment the file still resolves its own.
    let alone = Scope::for_request(&file, request, None);
    assert_eq!(alone.get("host").as_deref(), Some("https://later"));
    assert_eq!(alone.get("token"), None);
}

#[test]
fn a_variable_defined_after_a_request_is_not_visible_to_it() {
    let file = parse("GET {{late}}\n\n###\n@late = 1\nGET {{late}}\n");
    let first = Scope::for_request(&file, &file.requests[0], None);
    let second = Scope::for_request(&file, &file.requests[1], None);
    assert_eq!(first.get("late"), None);
    assert_eq!(second.get("late").as_deref(), Some("1"));
}

// Request::resolve

#[test]
fn resolve_replaces_the_url_headers_and_body_and_lists_what_is_missing() {
    let file = parse(
        "@host = https://h.test\n@v = 2\nPOST {{host}}/x?v={{v}}\nX-T: {{token}}\n\n{\"a\":\"{{a}}\"}\n< {{dir}}/f.json\n",
    );
    assert!(file.diagnostics.is_empty(), "{:?}", file.diagnostics);
    let mut scope = Scope::for_request(&file, &file.requests[0], None);
    scope.set("token", "tok");
    let resolved = file.requests[0].resolve(&scope);
    assert_eq!(resolved.method, "POST");
    assert_eq!(resolved.url, "https://h.test/x?v=2");
    assert_eq!(resolved.headers, [("X-T".to_owned(), "tok".to_owned())]);
    assert_eq!(
        resolved.body,
        [
            ResolvedBodyPart::Text("{\"a\":\"{{a}}\"}".to_owned()),
            ResolvedBodyPart::File {
                path: "{{dir}}/f.json".to_owned(),
                substitute: false
            },
        ]
    );
    let missing: Vec<(&str, u32)> = resolved
        .unresolved
        .iter()
        .map(|u| (u.name.as_str(), u.line))
        .collect();
    assert_eq!(missing, [("a", 6), ("dir", 7)]);
}

#[test]
fn resolve_with_everything_defined_has_nothing_unresolved() {
    let file = parse("GET {{h}}/{{p}}\nA: {{p}}\n");
    let mut scope = Scope::new();
    scope.set("h", "https://x.test");
    scope.set("p", "path");
    let resolved = file.requests[0].resolve(&scope);
    assert_eq!(resolved.url, "https://x.test/path");
    assert!(resolved.unresolved.is_empty());
    assert_eq!(resolved.version, None);
}

// Environment files

#[test]
fn environments_are_listed_and_merged_with_the_shared_one() {
    let shared = parse_env_file(
        r#"{ "$shared": {"version": "v1"},
             "dev": {"host": "http://localhost", "port": 8080, "debug": true},
             "prod": {"host": "https://a.test"} }"#,
    )
    .unwrap();
    let environments = Environments::new(Some(shared), None);
    assert_eq!(environments.names(), ["dev", "prod"]);
    let dev = environments.environment("dev").unwrap();
    assert_eq!(dev.name(), "dev");
    assert_eq!(dev.get("host"), Some("http://localhost"));
    assert_eq!(dev.get("port"), Some("8080"));
    assert_eq!(dev.get("debug"), Some("true"));
    assert_eq!(dev.get("version"), Some("v1"));
    assert_eq!(environments.environment("prod").unwrap().get("port"), None);
    assert!(environments.environment("staging").is_none());
    assert!(environments.environment(SHARED_ENVIRONMENT).is_none());
}

#[test]
fn the_private_file_wins_over_the_shared_one() {
    let shared =
        parse_env_file(r#"{"$shared": {"a": "1", "b": "1"}, "dev": {"b": "2", "c": "2"}}"#)
            .unwrap();
    let private =
        parse_env_file(r#"{"$shared": {"b": "3"}, "dev": {"c": "4", "secret": "s"}}"#).unwrap();
    let environments = Environments::new(Some(shared), Some(private));
    let dev = environments.environment("dev").unwrap();
    // $shared (shared), $shared (private), dev (shared), dev (private).
    assert_eq!(dev.get("a"), Some("1"));
    assert_eq!(dev.get("b"), Some("2"));
    assert_eq!(dev.get("c"), Some("4"));
    assert_eq!(dev.get("secret"), Some("s"));
}

#[test]
fn an_environment_that_only_the_private_file_has_can_be_chosen() {
    let private = parse_env_file(r#"{"mine": {"token": "t"}}"#).unwrap();
    let environments = Environments::new(None, Some(private));
    assert_eq!(environments.names(), ["mine"]);
    assert_eq!(
        environments.environment("mine").unwrap().get("token"),
        Some("t")
    );
    assert!(Environments::new(None, None).names().is_empty());
}

#[test]
fn a_broken_environment_file_says_what_and_where() {
    assert!(matches!(
        parse_env_file("{ \"dev\": }"),
        Err(EnvError::Json { line: 1, .. })
    ));
    assert!(matches!(
        parse_env_file("{\n\n\"dev\": {,}\n}"),
        Err(EnvError::Json { line: 3, .. })
    ));
    assert_eq!(parse_env_file("[]").unwrap_err(), EnvError::NotAnObject);
    assert_eq!(parse_env_file("3").unwrap_err(), EnvError::NotAnObject);
    assert_eq!(
        parse_env_file(r#"{"dev": 1}"#).unwrap_err(),
        EnvError::EnvironmentNotAnObject("dev".to_owned())
    );
    for value in ["null", "[1]", r#"{"x": 1}"#] {
        assert_eq!(
            parse_env_file(&format!(r#"{{"dev": {{"key": {value}}}}}"#)).unwrap_err(),
            EnvError::UnsupportedValue {
                environment: "dev".to_owned(),
                key: "key".to_owned()
            },
            "{value}"
        );
    }
    let message = parse_env_file(r#"{"dev": 1}"#).unwrap_err().to_string();
    assert_eq!(message, "environment 'dev' is not an object of variables");
}

#[test]
fn an_empty_object_and_a_byte_order_mark_are_fine() {
    let file = parse_env_file("{}").unwrap();
    assert!(Environments::new(Some(file), None).names().is_empty());
    let file = parse_env_file("\u{feff}{\"a\": {\"k\": \"v\"}}").unwrap();
    assert_eq!(Environments::new(Some(file), None).names(), ["a"]);
}

#[test]
fn only_the_private_file_name_is_private() {
    assert!(is_private_env_file(PRIVATE_ENV_FILE));
    assert!(!is_private_env_file(ENV_FILE));
    assert!(!is_private_env_file("notes.json"));
    assert_eq!(ENV_FILE, "http-client.env.json");
    assert_eq!(PRIVATE_ENV_FILE, "http-client.private.env.json");
}

#[test]
fn debug_output_never_shows_a_value() {
    let file = parse_env_file(r#"{"dev": {"token": "super-secret-value"}}"#).unwrap();
    let environments = Environments::new(Some(file.clone()), None);
    let dev = environments.environment("dev").unwrap();
    let mut scope = Scope::new();
    scope.add_environment(&dev);
    for shown in [
        format!("{file:?}"),
        format!("{environments:?}"),
        format!("{dev:?}"),
        format!("{scope:?}"),
    ] {
        assert!(!shown.contains("super-secret-value"), "{shown}");
    }
    assert!(format!("{dev:?}").contains("token"));
}

#[test]
fn the_fixture_environment_file_works_with_the_fixture_request_file() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/http");
    let env_text = std::fs::read_to_string(dir.join(ENV_FILE)).unwrap();
    let http_text = std::fs::read_to_string(dir.join("basic.http")).unwrap();
    let environments = Environments::new(Some(parse_env_file(&env_text).unwrap()), None);
    assert_eq!(environments.names(), ["dev", "prod"]);
    let dev = environments.environment("dev").unwrap();
    assert_eq!(dev.get("version"), Some("v1"));

    let file = parse(&http_text);
    let request = file.request_named("listUsers").unwrap();
    let scope = Scope::for_request(&file, request, Some(&dev));
    let resolved = request.resolve(&scope);
    // @host is the file's, the token is the environment's.
    assert_eq!(
        resolved.url,
        "https://api.example.com/v1/users?page=1&per_page=20"
    );
    assert_eq!(
        resolved.headers,
        [
            ("Accept".to_owned(), "application/json".to_owned()),
            ("Authorization".to_owned(), "Bearer dev-token".to_owned()),
        ]
    );
    assert!(resolved.unresolved.is_empty());
}
