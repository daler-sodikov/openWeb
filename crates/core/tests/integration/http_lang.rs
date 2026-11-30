//! `.http` language support in the session: highlighting, completion,
//! go to definition and diagnostics, against real files in a temp project.
//! Secrets in the private environment file must not appear in any answer.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::path::Path;
use std::sync::Arc;

use ferrule_core::{NoEvents, Session};
use ferrule_ipc::{DocId, IpcErrorKind, NavKind, NavTarget, Severity, TokenClass};

const SECRET: &str = "SECRET-TOKEN-VALUE";

const API: &str = "\
@base = https://api.example.com

### List
GET {{base}}/{{version}}/items
Authorization: Bearer {{token}}

### Missing
GET {{base}}/{{nothing}}
";

fn utf16(text: &str) -> u32 {
    text.encode_utf16().count() as u32
}

/// The UTF-16 offset of the first `needle` in `text`, plus `delta`.
fn at(text: &str, needle: &str, delta: u32) -> u32 {
    utf16(&text[..text.find(needle).unwrap()]) + delta
}

fn project(extra: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("demo");
    fs::create_dir_all(root.join("api")).unwrap();
    fs::write(root.join("api/list.http"), API).unwrap();
    fs::write(
        root.join("api/http-client.env.json"),
        "{\n  \"$shared\": { \"version\": \"v1\" },\n  \"dev\": { \"host\": \"http://localhost\" },\n  \"prod\": { \"host\": \"https://x.test\" }\n}\n",
    )
    .unwrap();
    fs::write(
        root.join("api/http-client.private.env.json"),
        format!("{{\n  \"dev\": {{ \"token\": \"{SECRET}\" }}\n}}\n"),
    )
    .unwrap();
    for (rel, text) in extra {
        let path = root.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    dir
}

async fn session(dir: &Path) -> Arc<Session> {
    let session = Session::new(dir.join("data"), Arc::new(NoEvents)).unwrap();
    session
        .open_project(dir.join("demo").to_string_lossy().into_owned())
        .await
        .unwrap();
    session
}

async fn open(session: &Session, path: &str) -> (DocId, u32, String) {
    let doc = session.open_document(path.into()).await.unwrap();
    (doc.doc_id, doc.version, doc.text)
}

fn nav_summary(targets: &[NavTarget]) -> Vec<(String, u32, u32)> {
    targets
        .iter()
        .map(|t| (t.path.clone(), t.line, t.column))
        .collect()
}

#[tokio::test]
async fn an_http_document_is_highlighted_as_http() {
    let dir = project(&[]);
    let session = session(dir.path()).await;
    let doc = session.open_document("api/list.http".into()).await.unwrap();
    assert_eq!(doc.language.as_deref(), Some("HTTP"));
    let highlights = session
        .highlights(doc.doc_id, 0, utf16(&doc.text))
        .await
        .unwrap();
    let text_of = |from: u32, to: u32| {
        let units: Vec<u16> = doc.text.encode_utf16().collect();
        String::from_utf16(&units[from as usize..to as usize]).unwrap()
    };
    let found: Vec<(TokenClass, String)> = highlights
        .spans
        .iter()
        .map(|s| (s.class, text_of(s.from, s.to)))
        .collect();
    for expected in [
        (TokenClass::Variable, "@base"),
        (TokenClass::Keyword, "GET"),
        (TokenClass::Variable, "version"),
        (TokenClass::Property, "Authorization"),
        (TokenClass::Heading, "Missing"),
    ] {
        assert!(
            found.contains(&(expected.0, expected.1.to_owned())),
            "{expected:?} in {found:?}"
        );
    }
    // A range request is clipped to the range.
    let part = session.highlights(doc.doc_id, 0, 3).await.unwrap();
    assert!(part.spans.iter().all(|s| s.to <= 3), "{:?}", part.spans);
}

#[tokio::test]
async fn variables_complete_from_the_file_and_the_environments_and_are_accepted() {
    let dir = project(&[]);
    let session = session(dir.path()).await;
    let (id, version, text) = open(&session, "api/list.http").await;
    // After the `{{` of `{{version}}`: ask with the text before it.
    let caret = at(&text, "{{version", 2);
    let list = session
        .completion(id, version, caret, None)
        .await
        .unwrap()
        .expect("a list");
    let labels: Vec<&str> = list.items.iter().map(|i| i.label.as_str()).collect();
    for expected in ["base", "version", "host", "token", "$timestamp"] {
        assert!(labels.contains(&expected), "{expected} in {labels:?}");
    }
    assert_eq!(list.from, caret);

    // Typing narrows the list without a new request.
    let narrowed = session
        .filter_completion(list.session, "ho".into())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(narrowed.items[0].label, "host");

    // Details come without a language server, and say where it is from.
    let host = narrowed.items[0].index;
    let details = session
        .completion_details(list.session, host)
        .await
        .unwrap();
    assert_eq!(details.detail.as_deref(), Some("environment: dev, prod"));

    // Accepting replaces the typed prefix; the braces after the caret are
    // not doubled, so the name goes in without `}}`.
    let edit = session
        .accept_completion(id, version, list.session, host, caret)
        .await
        .unwrap();
    assert_eq!(edit.edits.len(), 1);
    assert_eq!(edit.edits[0].from, caret);
    assert_eq!(edit.edits[0].insert, "host");
}

#[tokio::test]
async fn an_unclosed_reference_gets_its_braces_on_accept() {
    let dir = project(&[("api/open.http", "@a = 1\nGET /{{")]);
    let session = session(dir.path()).await;
    let (id, version, text) = open(&session, "api/open.http").await;
    let caret = utf16(&text);
    let list = session
        .completion(id, version, caret, Some("{".into()))
        .await
        .unwrap()
        .expect("opened by the second brace");
    let a = list.items.iter().find(|i| i.label == "a").unwrap();
    let edit = session
        .accept_completion(id, version, list.session, a.index, caret)
        .await
        .unwrap();
    assert_eq!(edit.edits[0].insert, "a}}");
}

#[tokio::test]
async fn methods_and_header_names_complete() {
    let dir = project(&[("api/new.http", "PO"), ("api/h.http", "GET /\nCon")]);
    let session = session(dir.path()).await;
    let (id, version, _) = open(&session, "api/new.http").await;
    let methods = session
        .completion(id, version, 2, None)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(methods.from, 0);
    assert!(methods.items.iter().any(|i| i.label == "POST"));
    assert_eq!(methods.items[0].kind, "method");

    let (id, version, text) = open(&session, "api/h.http").await;
    let headers = session
        .completion(id, version, utf16(&text), None)
        .await
        .unwrap()
        .unwrap();
    let content_type = headers
        .items
        .iter()
        .find(|i| i.label == "Content-Type")
        .expect("Content-Type matches Con");
    assert_eq!(content_type.kind, "property");
    let edit = session
        .accept_completion(
            id,
            version,
            headers.session,
            content_type.index,
            utf16(&text),
        )
        .await
        .unwrap();
    assert_eq!(edit.edits[0].insert, "Content-Type: ");
}

#[tokio::test]
async fn a_typed_character_other_than_the_second_brace_asks_nothing() {
    let dir = project(&[]);
    let session = session(dir.path()).await;
    let (id, version, text) = open(&session, "api/list.http").await;
    let caret = at(&text, "{{version", 2);
    for typed in [";", ".", ":", "{"] {
        // `{` right after `{{` opens it; the others never do. (For `{` the
        // caret here is after two braces, so it does.)
        let got = session
            .completion(id, version, caret, Some(typed.into()))
            .await
            .unwrap();
        assert_eq!(got.is_some(), typed == "{", "{typed:?}");
    }
    // A single `{` is not enough.
    let one = at(&text, "{{base}}/", 1);
    assert!(
        session
            .completion(id, version, one, Some("{".into()))
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn a_stale_version_is_refused() {
    let dir = project(&[]);
    let session = session(dir.path()).await;
    let (id, version, text) = open(&session, "api/list.http").await;
    let caret = at(&text, "{{version", 2);
    let err = session
        .completion(id, version + 5, caret, None)
        .await
        .unwrap_err();
    assert_eq!(err.kind, IpcErrorKind::Conflict, "{err:?}");
}

#[tokio::test]
async fn definition_goes_to_the_file_variable_and_to_environment_entries() {
    let dir = project(&[]);
    let session = session(dir.path()).await;
    let (id, version, text) = open(&session, "api/list.http").await;

    let base = session
        .goto_definition(id, version, at(&text, "{{base}}", 3), NavKind::Definition)
        .await
        .unwrap();
    assert_eq!(nav_summary(&base), [("api/list.http".to_owned(), 0, 1)]);
    assert!(base[0].in_project);
    assert_eq!(base[0].preview, "@base = https://api.example.com");

    // `version` is in `$shared` of the shared file (any environment).
    let version_target = session
        .goto_definition(id, version, at(&text, "{{version", 4), NavKind::Definition)
        .await
        .unwrap();
    assert_eq!(
        nav_summary(&version_target),
        [("api/http-client.env.json".to_owned(), 1, 16)]
    );
    assert_eq!(version_target[0].preview, "$shared: version");

    // `token` lives only in the private file, and the preview does not show it.
    let token = session
        .goto_definition(id, version, at(&text, "{{token", 4), NavKind::Definition)
        .await
        .unwrap();
    assert_eq!(
        nav_summary(&token),
        [("api/http-client.private.env.json".to_owned(), 1, 12)]
    );
    assert_eq!(token[0].preview, "dev: token");
    assert!(!format!("{token:?}").contains(SECRET));

    // Not a reference, an undefined one, and the other navigation kinds.
    assert!(
        session
            .goto_definition(id, version, 1, NavKind::Definition)
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        session
            .goto_definition(id, version, at(&text, "{{nothing", 4), NavKind::Definition)
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        session
            .goto_definition(
                id,
                version,
                at(&text, "{{base}}", 3),
                NavKind::Implementation
            )
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn the_active_environment_decides_which_entry_is_the_definition() {
    let dir = project(&[]);
    let session = session(dir.path()).await;
    let (id, version, text) = open(&session, "api/list.http").await;
    // `host` is not in the fixture's `list.http`; use a document that has it.
    drop(text);
    let host = project_host_doc(&session, dir.path()).await;
    let all = session
        .goto_definition(host.0, host.1, host.2, NavKind::Definition)
        .await
        .unwrap();
    assert_eq!(all.len(), 2, "{all:?}");
    session.set_http_environment(Some("prod".into())).unwrap();
    assert_eq!(session.http_environment().unwrap().as_deref(), Some("prod"));
    let prod = session
        .goto_definition(host.0, host.1, host.2, NavKind::Definition)
        .await
        .unwrap();
    assert_eq!(
        nav_summary(&prod),
        [("api/http-client.env.json".to_owned(), 3, 13)]
    );
    assert_eq!(prod[0].preview, "prod: host");
    let _ = (id, version);
}

/// Opens a document that refers to `host`; returns its id, version and the
/// offset inside the reference.
async fn project_host_doc(session: &Session, dir: &Path) -> (DocId, u32, u32) {
    let root = dir.join("demo");
    fs::write(root.join("api/host.http"), "GET {{host}}/ping\n").unwrap();
    let (id, version, text) = open(session, "api/host.http").await;
    (id, version, at(&text, "host", 1))
}

#[tokio::test]
async fn diagnostics_report_undefined_variables_and_follow_the_environment() {
    let dir = project(&[]);
    let session = session(dir.path()).await;
    let (id, version, text) = open(&session, "api/list.http").await;
    let found = session.doc_diagnostics(id).await.unwrap();
    assert_eq!(found.version, version);
    let shown: Vec<(&str, Severity, &str)> = found
        .items
        .iter()
        .map(|d| {
            let units: Vec<u16> = text.encode_utf16().collect();
            let name = String::from_utf16(&units[d.from as usize..d.to as usize]).unwrap();
            (
                Box::leak(name.into_boxed_str()) as &str,
                d.severity,
                d.message.as_str(),
            )
        })
        .collect();
    assert_eq!(
        shown,
        [("nothing", Severity::Warning, "Undefined variable 'nothing'")]
    );
    assert_eq!(found.items[0].source.as_deref(), Some("http"));

    // In `prod` the private `token` of `dev` is not defined, and the message
    // names where it is (never its value).
    session.set_http_environment(Some("prod".into())).unwrap();
    let in_prod = session.doc_diagnostics(id).await.unwrap();
    let messages: Vec<&str> = in_prod.items.iter().map(|d| d.message.as_str()).collect();
    assert!(
        messages.contains(
            &"Variable 'token' is not defined in the environment 'prod' (defined in: dev)"
        ),
        "{messages:?}"
    );
    assert!(!format!("{in_prod:?}").contains(SECRET));
}

#[tokio::test]
async fn diagnostics_include_parser_errors_and_stay_in_utf16() {
    let dir = project(&[("api/bad.http", "# 😀 note\nFETCH /x\n\n###\nGET /{{é}}\n")]);
    let session = session(dir.path()).await;
    let (id, _, text) = open(&session, "api/bad.http").await;
    let found = session.doc_diagnostics(id).await.unwrap();
    let units: Vec<u16> = text.encode_utf16().collect();
    let shown: Vec<(String, Severity)> = found
        .items
        .iter()
        .map(|d| {
            (
                String::from_utf16(&units[d.from as usize..d.to as usize]).unwrap(),
                d.severity,
            )
        })
        .collect();
    assert_eq!(
        shown,
        [
            ("FETCH /x".to_owned(), Severity::Error),
            ("é".to_owned(), Severity::Warning)
        ]
    );
}

#[tokio::test]
async fn nothing_the_session_returns_contains_a_secret() {
    let dir = project(&[]);
    let session = session(dir.path()).await;
    let (id, version, text) = open(&session, "api/list.http").await;
    let list = session
        .completion(id, version, at(&text, "{{token", 2), None)
        .await
        .unwrap()
        .unwrap();
    let mut seen = format!("{list:?}");
    for item in &list.items {
        let details = session
            .completion_details(list.session, item.index)
            .await
            .unwrap();
        seen.push_str(&format!("{details:?}"));
    }
    seen.push_str(&format!("{:?}", session.doc_diagnostics(id).await.unwrap()));
    assert!(!seen.contains(SECRET), "{seen}");
}

#[tokio::test]
async fn a_rest_file_works_like_an_http_file_and_other_files_are_untouched() {
    let dir = project(&[
        ("api/x.REST", "GET /{{missing}}\n"),
        ("api/note.txt", "{{x}}\n"),
    ]);
    let session = session(dir.path()).await;
    let rest = session.open_document("api/x.REST".into()).await.unwrap();
    assert_eq!(rest.language.as_deref(), Some("HTTP"));
    let found = session.doc_diagnostics(rest.doc_id).await.unwrap();
    assert_eq!(found.items.len(), 1);
    let txt = session.open_document("api/note.txt".into()).await.unwrap();
    assert!(txt.language.is_none());
    assert!(
        session
            .doc_diagnostics(txt.doc_id)
            .await
            .unwrap()
            .items
            .is_empty()
    );
}
