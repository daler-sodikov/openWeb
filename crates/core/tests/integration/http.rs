//! Sending `.http` requests through the session: environments, refusal of
//! requests that cannot be sent, results as events, cancel, large bodies and
//! closing the project.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ferrule_core::{EventSink, Session, SessionConfig, SessionEvent};
use ferrule_ipc::{DocId, HttpErrorKind, HttpRunFinished, HttpRunRequest, IpcErrorKind};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

const SECRET: &str = "S3CRET-T0KEN-VALUE";

#[derive(Default)]
struct Events(Mutex<Vec<SessionEvent>>);

impl EventSink for Events {
    fn emit(&self, event: SessionEvent) {
        self.0.lock().unwrap().push(event);
    }
}

impl Events {
    fn finished(&self, id: u32) -> Option<HttpRunFinished> {
        self.0.lock().unwrap().iter().find_map(|event| match event {
            SessionEvent::HttpFinished(done) if done.id == id => Some(done.clone()),
            _ => None,
        })
    }

    async fn wait(&self, id: u32) -> HttpRunFinished {
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            if let Some(done) = self.finished(id) {
                return done;
            }
            assert!(Instant::now() < deadline, "request {id} did not finish");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
}

/// `/echo` answers with what it got (the Authorization header here),
/// `/slow` never answers, `/big` sends 2 MiB.
struct Server {
    port: u16,
    seen: Arc<Mutex<Vec<String>>>,
    count: Arc<AtomicUsize>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn serve() -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let count = Arc::new(AtomicUsize::new(0));
    let (seen_in, count_in) = (seen.clone(), count.clone());
    let task = tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                return;
            };
            let (seen, count) = (seen_in.clone(), count_in.clone());
            tokio::spawn(async move {
                let mut buffer = vec![0u8; 8192];
                let mut length = 0;
                loop {
                    let Ok(read) = stream.read(&mut buffer[length..]).await else {
                        return;
                    };
                    if read == 0 {
                        return;
                    }
                    length += read;
                    if buffer[..length].windows(4).any(|w| w == b"\r\n\r\n") {
                        break;
                    }
                }
                count.fetch_add(1, Ordering::SeqCst);
                let head = String::from_utf8_lossy(&buffer[..length]).into_owned();
                let path = head.split(' ').nth(1).unwrap_or("").to_owned();
                let auth = head
                    .lines()
                    .find_map(|l| l.strip_prefix("authorization: "))
                    .unwrap_or("")
                    .to_owned();
                seen.lock().unwrap().push(auth.clone());
                match path.as_str() {
                    "/slow" => tokio::time::sleep(Duration::from_secs(60)).await,
                    "/huge" => {
                        let body = vec![b'a'; 5 * 1024 * 1024];
                        let head = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        );
                        let _ = stream.write_all(head.as_bytes()).await;
                        let _ = stream.write_all(&body).await;
                        let _ = stream.shutdown().await;
                    }
                    "/big" => {
                        let body = vec![b'a'; 2 * 1024 * 1024];
                        let head = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        );
                        let _ = stream.write_all(head.as_bytes()).await;
                        let _ = stream.write_all(&body).await;
                        let _ = stream.shutdown().await;
                    }
                    _ => {
                        let body = format!(r#"{{"auth":"{auth}"}}"#);
                        let head = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                            body.len()
                        );
                        let _ = stream.write_all(head.as_bytes()).await;
                        let _ = stream.shutdown().await;
                    }
                }
            });
        }
    });
    Server {
        port,
        seen,
        count,
        task,
    }
}

/// A project with `api.http` (using `{{host}}`, `{{token}}`) and an env
/// file pair, opened, and the document opened.
async fn open(dir: &Path, http_text: &str) -> (Arc<Session>, Arc<Events>, DocId) {
    let root = dir.join("p");
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("api.http"), http_text).unwrap();
    fs::write(
        root.join("http-client.env.json"),
        r#"{"dev": {"host": "http://127.0.0.1"}, "prod": {"host": "http://127.0.0.1"}}"#,
    )
    .unwrap();
    fs::write(
        root.join("http-client.private.env.json"),
        format!(r#"{{"dev": {{"token": "{SECRET}"}}, "staging": {{"token": "{SECRET}"}}}}"#),
    )
    .unwrap();
    let events = Arc::new(Events::default());
    let session =
        Session::with_config(SessionConfig::new(dir.join("data")), events.clone()).unwrap();
    session
        .open_project(root.to_string_lossy().into_owned())
        .await
        .unwrap();
    let doc = session
        .open_document("api.http".into())
        .await
        .unwrap()
        .doc_id;
    (session, events, doc)
}

fn file_for(port: u16) -> String {
    format!(
        "@port = {port}\n\n### Who\nGET {{{{host}}}}:{{{{port}}}}/echo\nAuthorization: Bearer {{{{token}}}}\n\n### Slow\nGET {{{{host}}}}:{{{{port}}}}/slow\n\n### Big\nGET {{{{host}}}}:{{{{port}}}}/big\n\n### Huge\nGET {{{{host}}}}:{{{{port}}}}/huge\n"
    )
}

fn run(doc_id: DocId, line: u32, environment: Option<&str>) -> HttpRunRequest {
    HttpRunRequest {
        doc_id,
        line,
        environment: environment.map(str::to_owned),
        timeout_ms: Some(10_000),
        max_redirects: None,
    }
}

#[tokio::test]
async fn environments_are_listed_by_name_without_values() {
    let dir = tempfile::tempdir().unwrap();
    let (session, _, doc) = open(dir.path(), "GET http://x\n").await;
    let environments = session.http_environments(doc).await.unwrap();
    assert_eq!(environments.names, vec!["dev", "prod", "staging"]);
    assert_eq!(environments.error, None);
    assert!(!format!("{environments:?}").contains(SECRET));

    // A broken file is reported, not hidden.
    fs::write(dir.path().join("p/http-client.env.json"), "{ nope").unwrap();
    let environments = session.http_environments(doc).await.unwrap();
    assert!(environments.names.is_empty());
    assert!(
        environments
            .error
            .unwrap()
            .starts_with("http-client.env.json: not valid JSON")
    );
}

#[tokio::test]
async fn a_request_runs_with_the_environment_and_the_event_has_the_answer() {
    let dir = tempfile::tempdir().unwrap();
    let server = serve().await;
    let (session, events, doc) = open(dir.path(), &file_for(server.port)).await;
    let started = session.http_run(run(doc, 4, Some("dev"))).await.unwrap();
    let done = events.wait(started.id).await;
    let response = done.response.expect("a response");
    assert_eq!(done.error, None);
    assert_eq!(response.status, 200);
    assert_eq!(response.kind, ferrule_ipc::HttpBodyKind::Json);
    assert!(
        response.body_text.unwrap().contains(SECRET),
        "the server echoes what it got"
    );
    assert_eq!(
        server.seen.lock().unwrap().as_slice(),
        [format!("Bearer {SECRET}")]
    );
    // The line may be anywhere in the request's block (here its title).
    let again = session.http_run(run(doc, 3, Some("dev"))).await.unwrap();
    assert_eq!(events.wait(again.id).await.response.unwrap().status, 200);
}

#[tokio::test]
async fn a_request_that_cannot_be_sent_is_refused_and_nothing_goes_out() {
    let dir = tempfile::tempdir().unwrap();
    let server = serve().await;
    let (session, _, doc) = open(dir.path(), &file_for(server.port)).await;

    // `token` only exists in dev and staging, not in prod.
    let error = session
        .http_run(run(doc, 4, Some("prod")))
        .await
        .unwrap_err();
    assert_eq!(error.kind, IpcErrorKind::InvalidArgument);
    assert!(error.message.contains("token"), "{}", error.message);
    assert!(!error.message.contains(SECRET));
    // No environment at all.
    let error = session.http_run(run(doc, 4, None)).await.unwrap_err();
    assert!(error.message.contains("host"), "{}", error.message);
    // An environment that does not exist.
    let error = session
        .http_run(run(doc, 4, Some("nope")))
        .await
        .unwrap_err();
    assert_eq!(error.kind, IpcErrorKind::InvalidArgument);
    // A line outside any request.
    let error = session
        .http_run(run(doc, 1, Some("dev")))
        .await
        .unwrap_err();
    assert_eq!(error.kind, IpcErrorKind::InvalidArgument);

    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(server.count.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn a_request_in_flight_can_be_cancelled() {
    let dir = tempfile::tempdir().unwrap();
    let server = serve().await;
    let (session, events, doc) = open(dir.path(), &file_for(server.port)).await;
    let started = session.http_run(run(doc, 7, Some("dev"))).await.unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(events.finished(started.id).is_none());
    session.http_cancel(started.id).await.unwrap();
    let done = events.wait(started.id).await;
    assert_eq!(done.response, None);
    assert_eq!(done.error.unwrap().kind, HttpErrorKind::Cancelled);
    // It is gone now.
    assert_eq!(
        session.http_cancel(started.id).await.unwrap_err().kind,
        IpcErrorKind::NotFound
    );
}

#[tokio::test]
async fn the_deadline_is_an_error_event() {
    let dir = tempfile::tempdir().unwrap();
    let server = serve().await;
    let (session, events, doc) = open(dir.path(), &file_for(server.port)).await;
    let mut request = run(doc, 7, Some("dev"));
    request.timeout_ms = Some(200);
    let started = session.http_run(request).await.unwrap();
    let error = events.wait(started.id).await.error.unwrap();
    assert_eq!(error.kind, HttpErrorKind::Timeout);
}

#[tokio::test]
async fn a_large_body_is_a_file_until_it_is_discarded() {
    let dir = tempfile::tempdir().unwrap();
    let server = serve().await;
    let (session, events, doc) = open(dir.path(), &file_for(server.port)).await;
    let started = session.http_run(run(doc, 10, Some("dev"))).await.unwrap();
    let response = events.wait(started.id).await.response.unwrap();
    assert_eq!(response.size, 2.0 * 1024.0 * 1024.0);
    assert_eq!(response.body_text, None);
    let file = std::path::PathBuf::from(response.body_file.unwrap());
    assert_eq!(fs::metadata(&file).unwrap().len(), 2 * 1024 * 1024);
    assert!(file.starts_with(dir.path().join("data")));
    session.http_discard(started.id).await.unwrap();
    assert!(!file.exists());
    // Again, and for an id that never had a file: nothing happens.
    session.http_discard(started.id).await.unwrap();
}

#[tokio::test]
async fn closing_the_project_cancels_requests_and_removes_body_files() {
    let dir = tempfile::tempdir().unwrap();
    let server = serve().await;
    let (session, events, doc) = open(dir.path(), &file_for(server.port)).await;
    let big = session.http_run(run(doc, 10, Some("dev"))).await.unwrap();
    let file = std::path::PathBuf::from(
        events
            .wait(big.id)
            .await
            .response
            .unwrap()
            .body_file
            .unwrap(),
    );
    assert!(file.exists());
    let slow = session.http_run(run(doc, 7, Some("dev"))).await.unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;

    let report = session.close_project().await.unwrap();
    assert!(
        report.still_running.is_empty(),
        "{:?}",
        report.still_running
    );
    assert_eq!(
        events.wait(slow.id).await.error.unwrap().kind,
        HttpErrorKind::Cancelled
    );
    assert!(!file.exists());
}

#[tokio::test]
async fn the_requests_of_a_document_are_listed_for_the_gutter() {
    let dir = tempfile::tempdir().unwrap();
    let text = "@a = 1\n\n### One\nGET http://x/1\n\n### Two\nPOST http://x/2\n\n### Broken\nGET\n";
    let (session, _events, doc) = open(dir.path(), text).await;
    let marks = session.http_requests(doc).unwrap();
    let simple: Vec<_> = marks
        .iter()
        .map(|m| (m.line, m.method.as_str(), m.title.as_deref(), m.has_error))
        .collect();
    assert_eq!(simple[0], (4, "GET", Some("One"), false));
    assert_eq!(simple[1], (7, "POST", Some("Two"), false));
    assert!(
        simple.len() == 2 || simple[2].3,
        "a dropped block is flagged"
    );
    assert!(marks.windows(2).all(|w| w[0].line <= w[1].line));
}

#[tokio::test]
async fn a_json_body_is_pretty_printed_on_request_and_other_text_is_not() {
    let dir = tempfile::tempdir().unwrap();
    let server = serve().await;
    let (session, events, doc) = open(dir.path(), &file_for(server.port)).await;
    let started = session.http_run(run(doc, 4, Some("dev"))).await.unwrap();
    events.wait(started.id).await;
    let raw = session.http_body(started.id, false).await.unwrap();
    assert!(!raw.pretty && !raw.text.contains('\n'));
    let pretty = session.http_body(started.id, true).await.unwrap();
    assert!(pretty.pretty && pretty.text.contains("\n  \"auth\""));
    // A body that went to a file but fits the limit is shown whole.
    let big = session.http_run(run(doc, 10, Some("dev"))).await.unwrap();
    events.wait(big.id).await;
    let whole = session.http_body(big.id, true).await.unwrap();
    assert!(!whole.pretty && !whole.truncated);
    assert_eq!(whole.text.len(), 2 * 1024 * 1024);
    // One bigger than the limit (5 MiB) is cut at 4 MiB and never pretty.
    let huge = session.http_run(run(doc, 13, Some("dev"))).await.unwrap();
    events.wait(huge.id).await;
    let shown = session.http_body(huge.id, true).await.unwrap();
    assert!(!shown.pretty && shown.truncated);
    assert_eq!(shown.text.len(), 4 * 1024 * 1024);
    let missing = session.http_body(9999, true).await.unwrap_err();
    assert_eq!(missing.kind, IpcErrorKind::NotFound);
}

#[tokio::test]
async fn a_body_is_saved_to_a_new_file_and_never_over_an_existing_one() {
    let dir = tempfile::tempdir().unwrap();
    let server = serve().await;
    let (session, events, doc) = open(dir.path(), &file_for(server.port)).await;
    let started = session.http_run(run(doc, 4, Some("dev"))).await.unwrap();
    events.wait(started.id).await;
    session
        .http_save_body(started.id, "out.json".into())
        .await
        .unwrap();
    let saved = fs::read_to_string(dir.path().join("p").join("out.json")).unwrap();
    assert!(saved.contains(SECRET));
    let again = session
        .http_save_body(started.id, "out.json".into())
        .await
        .unwrap_err();
    assert_eq!(again.kind, IpcErrorKind::Conflict);
    // A spilled body is copied whole, to an absolute path.
    let big = session.http_run(run(doc, 10, Some("dev"))).await.unwrap();
    events.wait(big.id).await;
    let target = dir.path().join("big.bin");
    session
        .http_save_body(big.id, target.to_string_lossy().into_owned())
        .await
        .unwrap();
    assert_eq!(fs::metadata(&target).unwrap().len(), 2 * 1024 * 1024);
    let none = session
        .http_save_body(9999, "x.txt".into())
        .await
        .unwrap_err();
    assert_eq!(none.kind, IpcErrorKind::NotFound);
    assert!(!dir.path().join("p").join("x.txt").exists());
}

#[tokio::test]
async fn a_document_that_is_not_an_http_file_lists_no_requests() {
    let dir = tempfile::tempdir().unwrap();
    let (session, _events, _doc) = open(dir.path(), "GET http://x/1\n").await;
    fs::write(dir.path().join("p").join("notes.txt"), "GET http://x/1\n").unwrap();
    let notes = session
        .open_document("notes.txt".into())
        .await
        .unwrap()
        .doc_id;
    assert!(session.http_requests(notes).unwrap().is_empty());
}

#[tokio::test]
async fn the_chosen_environment_does_not_outlive_the_project() {
    let dir = tempfile::tempdir().unwrap();
    let (session, _events, _doc) = open(dir.path(), "GET http://x/1\n").await;
    session.set_http_environment(Some("dev".into())).unwrap();
    assert_eq!(session.http_environment().unwrap().as_deref(), Some("dev"));
    session.close_project().await.unwrap();
    assert_eq!(session.http_environment().unwrap(), None);
}

#[tokio::test]
async fn opening_another_project_forgets_the_chosen_environment() {
    let dir = tempfile::tempdir().unwrap();
    let (session, _events, _doc) = open(dir.path(), "GET http://x/1\n").await;
    session.set_http_environment(Some("dev".into())).unwrap();
    let other = dir.path().join("other");
    fs::create_dir_all(&other).unwrap();
    session
        .open_project(other.to_string_lossy().into_owned())
        .await
        .unwrap();
    assert_eq!(session.http_environment().unwrap(), None);
}
