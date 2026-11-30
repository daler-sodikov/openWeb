//! Sending requests against an in-process server (no network beyond the
//! loopback interface).
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod server;

use std::path::Path;
use std::time::{Duration, Instant};

use ferrule_http_client::{
    BodyKind, ExecError, ExecOptions, ResolvedBodyPart, ResolvedRequest, ResponseBody, Scope,
    execute,
};
use server::Server;
use tokio_util::sync::CancellationToken;

fn request(method: &str, url: &str) -> ResolvedRequest {
    ResolvedRequest {
        method: method.to_owned(),
        url: url.to_owned(),
        version: None,
        headers: Vec::new(),
        body: Vec::new(),
        unresolved: Vec::new(),
    }
}

fn options(dir: &Path) -> ExecOptions {
    let mut options = ExecOptions::new(dir, dir.join("spill"));
    options.timeout = Duration::from_secs(10);
    options
}

async fn send(
    request: &ResolvedRequest,
    options: &ExecOptions,
) -> Result<ferrule_http_client::Response, ExecError> {
    execute(request, &Scope::new(), options, &CancellationToken::new()).await
}

fn memory(response: &ferrule_http_client::Response) -> &[u8] {
    match &response.body {
        ResponseBody::Memory(bytes) => bytes,
        ResponseBody::File(path) => panic!("body is in a file: {}", path.display()),
    }
}

fn echo(response: &ferrule_http_client::Response) -> serde_json::Value {
    serde_json::from_slice(memory(response)).unwrap()
}

fn spill_files(dir: &Path) -> usize {
    std::fs::read_dir(dir.join("spill")).map_or(0, |entries| entries.count())
}

#[tokio::test]
async fn get_returns_status_headers_and_json() {
    let server = Server::start().await;
    let dir = tempfile::tempdir().unwrap();
    let response = send(
        &request("GET", &server.url("/echo?a=1")),
        &options(dir.path()),
    )
    .await
    .unwrap();
    assert_eq!(response.status, 200);
    assert_eq!(response.reason, "OK");
    assert_eq!(response.kind, BodyKind::Json);
    assert_eq!(response.size, memory(&response).len() as u64);
    assert!(
        response
            .headers
            .iter()
            .any(|(name, value)| name == "content-type" && value == "application/json")
    );
    let body = echo(&response);
    assert_eq!(body["method"], "GET");
    assert_eq!(body["path"], "/echo?a=1");
    assert!(
        body["headers"]["user-agent"]
            .as_str()
            .unwrap()
            .starts_with("ferrule/")
    );
    // The query is not part of what is reported back.
    assert_eq!(response.final_url, server.url("/echo"));
    assert!(response.timings.total_ms >= response.timings.headers_ms);
    assert!(response.redirects.is_empty());
}

#[tokio::test]
async fn post_sends_headers_and_a_json_body() {
    let server = Server::start().await;
    let dir = tempfile::tempdir().unwrap();
    let mut post = request("POST", &server.url("/echo"));
    post.headers = vec![
        ("Content-Type".to_owned(), "application/json".to_owned()),
        ("X-Test".to_owned(), "one".to_owned()),
        ("X-Test".to_owned(), "two".to_owned()),
    ];
    post.body = vec![
        ResolvedBodyPart::Text("{\"name\":".to_owned()),
        ResolvedBodyPart::Text("\"Ada\"}".to_owned()),
    ];
    let response = send(&post, &options(dir.path())).await.unwrap();
    let body = echo(&response);
    assert_eq!(body["method"], "POST");
    assert_eq!(body["headers"]["content-type"], "application/json");
    assert_eq!(body["headers"]["x-test"], "one, two");
    assert_eq!(body["body"], "{\"name\":\"Ada\"}");
}

#[tokio::test]
async fn file_bodies_are_read_and_substituted_on_request() {
    let server = Server::start().await;
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("plain.txt"), "hi {{who}}").unwrap();
    let mut scope = Scope::new();
    scope.set("who", "Ada");
    let mut post = request("POST", &server.url("/echo"));
    post.body = vec![
        ResolvedBodyPart::File {
            path: "plain.txt".to_owned(),
            substitute: false,
        },
        ResolvedBodyPart::Text("|".to_owned()),
        ResolvedBodyPart::File {
            path: "plain.txt".to_owned(),
            substitute: true,
        },
    ];
    let response = execute(
        &post,
        &scope,
        &options(dir.path()),
        &CancellationToken::new(),
    )
    .await
    .unwrap();
    assert_eq!(echo(&response)["body"], "hi {{who}}|hi Ada");

    post.body = vec![ResolvedBodyPart::File {
        path: "missing.txt".to_owned(),
        substitute: false,
    }];
    let error = send(&post, &options(dir.path())).await.unwrap_err();
    assert!(matches!(error, ExecError::BodyFile { ref path, .. } if path == "missing.txt"));
}

#[tokio::test]
async fn a_redirect_chain_is_followed_and_recorded() {
    let server = Server::start().await;
    let dir = tempfile::tempdir().unwrap();
    let response = send(
        &request("GET", &server.url("/redirect/3?token=abc")),
        &options(dir.path()),
    )
    .await
    .unwrap();
    assert_eq!(response.status, 200);
    assert_eq!(response.final_url, server.url("/redirect/0"));
    let hops: Vec<(u16, String)> = response
        .redirects
        .iter()
        .map(|hop| (hop.status, hop.to.clone()))
        .collect();
    assert_eq!(
        hops,
        vec![
            (302, server.url("/redirect/2")),
            (302, server.url("/redirect/1")),
            (302, server.url("/redirect/0")),
        ]
    );
    // A token in the first URL's query does not appear in the chain.
    assert!(!format!("{:?}", response.redirects).contains("abc"));
}

#[tokio::test]
async fn the_redirect_limit_is_enforced_and_zero_follows_nothing() {
    let server = Server::start().await;
    let dir = tempfile::tempdir().unwrap();
    let mut limited = options(dir.path());
    limited.max_redirects = 2;
    let error = send(&request("GET", &server.url("/redirect/5")), &limited)
        .await
        .unwrap_err();
    match error {
        ExecError::TooManyRedirects { limit, chain } => {
            assert_eq!(limit, 2);
            assert_eq!(chain.len(), 2);
        }
        other => panic!("{other:?}"),
    }
    // Exactly at the limit still works.
    limited.max_redirects = 5;
    let response = send(&request("GET", &server.url("/redirect/5")), &limited)
        .await
        .unwrap();
    assert_eq!(response.status, 200);

    limited.max_redirects = 0;
    let response = send(&request("GET", &server.url("/redirect/1")), &limited)
        .await
        .unwrap();
    assert_eq!(response.status, 302);
    assert!(response.redirects.is_empty());
}

#[tokio::test]
async fn see_other_turns_a_post_into_a_get_and_drops_the_body() {
    let server = Server::start().await;
    let dir = tempfile::tempdir().unwrap();
    let mut post = request("POST", &server.url("/see-other"));
    post.headers = vec![("Content-Type".to_owned(), "text/plain".to_owned())];
    post.body = vec![ResolvedBodyPart::Text("payload".to_owned())];
    let response = send(&post, &options(dir.path())).await.unwrap();
    let body = echo(&response);
    assert_eq!(body["method"], "GET");
    assert_eq!(body["body"], "");
    assert!(body["headers"].get("content-type").is_none());
}

#[tokio::test]
async fn credentials_do_not_follow_a_redirect_to_another_server() {
    let origin = Server::start().await;
    let other = Server::start().await;
    let dir = tempfile::tempdir().unwrap();
    let mut get = request(
        "GET",
        &origin.url(&format!("/jump?to={}", other.url("/echo"))),
    );
    get.headers = vec![
        ("Authorization".to_owned(), "Bearer s3cret".to_owned()),
        ("X-Keep".to_owned(), "yes".to_owned()),
    ];
    let response = send(&get, &options(dir.path())).await.unwrap();
    let body = echo(&response);
    assert!(body["headers"].get("authorization").is_none());
    assert_eq!(body["headers"]["x-keep"], "yes");
    assert_eq!(response.redirects.len(), 1);

    // On the same server it is kept.
    let mut get = request(
        "GET",
        &origin.url(&format!("/jump?to={}", origin.url("/echo"))),
    );
    get.headers = vec![("Authorization".to_owned(), "Bearer s3cret".to_owned())];
    let response = send(&get, &options(dir.path())).await.unwrap();
    assert_eq!(echo(&response)["headers"]["authorization"], "Bearer s3cret");
}

#[tokio::test]
async fn the_deadline_covers_the_whole_exchange() {
    let server = Server::start().await;
    let dir = tempfile::tempdir().unwrap();
    let mut short = options(dir.path());
    short.timeout = Duration::from_millis(300);
    let started = Instant::now();
    let error = send(&request("GET", &server.url("/slow")), &short)
        .await
        .unwrap_err();
    assert_eq!(error, ExecError::Timeout(300));
    assert!(started.elapsed() < Duration::from_secs(3));

    // Also when the headers came but the body stalls.
    let error = send(&request("GET", &server.url("/stall")), &short)
        .await
        .unwrap_err();
    assert_eq!(error, ExecError::Timeout(300));
}

#[tokio::test]
async fn cancelling_in_the_middle_of_a_response_stops_at_once_and_leaves_no_file() {
    let server = Server::start().await;
    let dir = tempfile::tempdir().unwrap();
    let mut spilling = options(dir.path());
    // Everything goes to a file, so there is one to clean up.
    spilling.memory_limit = 0;
    let cancel = CancellationToken::new();
    let trigger = cancel.clone();
    let delay = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(300)).await;
        trigger.cancel();
    });
    let started = Instant::now();
    let error = execute(
        &request("GET", &server.url("/stall")),
        &Scope::new(),
        &spilling,
        &cancel,
    )
    .await
    .unwrap_err();
    delay.await.unwrap();
    assert_eq!(error, ExecError::Cancelled);
    assert!(
        started.elapsed() < Duration::from_secs(3),
        "{:?}",
        started.elapsed()
    );
    assert_eq!(spill_files(dir.path()), 0);
}

#[tokio::test]
async fn a_token_cancelled_before_the_start_sends_nothing() {
    let server = Server::start().await;
    let dir = tempfile::tempdir().unwrap();
    let cancel = CancellationToken::new();
    cancel.cancel();
    let error = execute(
        &request("GET", &server.url("/echo")),
        &Scope::new(),
        &options(dir.path()),
        &cancel,
    )
    .await
    .unwrap_err();
    assert_eq!(error, ExecError::Cancelled);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(server.requests(), 0);
}

#[tokio::test]
async fn a_large_body_goes_to_a_file_and_a_small_one_stays_in_memory() {
    let server = Server::start().await;
    let dir = tempfile::tempdir().unwrap();
    let mut spilling = options(dir.path());
    spilling.memory_limit = 64 * 1024;

    let response = send(&request("GET", &server.url("/big?n=3000000")), &spilling)
        .await
        .unwrap();
    assert_eq!(response.size, 3_000_000);
    assert_eq!(response.kind, BodyKind::Text);
    let ResponseBody::File(path) = &response.body else {
        panic!("expected a file");
    };
    assert!(path.starts_with(dir.path().join("spill")));
    let content = std::fs::read(path).unwrap();
    assert_eq!(content.len(), 3_000_000);
    assert!(content.iter().all(|byte| *byte == b'a'));
    assert_eq!(spill_files(dir.path()), 1);

    let small = send(&request("GET", &server.url("/big?n=1000")), &spilling)
        .await
        .unwrap();
    assert_eq!(small.size, 1000);
    assert!(matches!(small.body, ResponseBody::Memory(_)));
    assert_eq!(spill_files(dir.path()), 1);
}

#[tokio::test]
async fn a_body_over_the_hard_limit_is_an_error_and_leaves_no_file() {
    let server = Server::start().await;
    let dir = tempfile::tempdir().unwrap();
    let mut limited = options(dir.path());
    limited.memory_limit = 1000;
    limited.max_body = 100_000;
    let error = send(&request("GET", &server.url("/big?n=3000000")), &limited)
        .await
        .unwrap_err();
    assert_eq!(error, ExecError::TooLarge(100_000));
    assert_eq!(spill_files(dir.path()), 0);
}

#[tokio::test]
async fn bodies_are_told_apart() {
    let server = Server::start().await;
    let dir = tempfile::tempdir().unwrap();
    let o = options(dir.path());
    let kind = |path: &'static str| {
        let url = server.url(path);
        let o = o.clone();
        async move { send(&request("GET", &url), &o).await.unwrap().kind }
    };
    assert_eq!(kind("/echo").await, BodyKind::Json);
    assert_eq!(kind("/text").await, BodyKind::Text);
    assert_eq!(kind("/binary").await, BodyKind::Binary);
    // No content type: the first bytes decide.
    assert_eq!(kind("/untyped-json").await, BodyKind::Json);
    assert_eq!(kind("/untyped-text").await, BodyKind::Text);
    assert_eq!(kind("/untyped-binary").await, BodyKind::Binary);
    // A wrong claim of JSON is still what the server said.
    assert_eq!(kind("/claims-json").await, BodyKind::Json);
}

#[tokio::test]
async fn nothing_is_sent_for_a_request_with_unresolved_variables() {
    let server = Server::start().await;
    let dir = tempfile::tempdir().unwrap();
    let mut get = request("GET", &server.url("/echo"));
    get.unresolved = vec![ferrule_http_client::Unresolved {
        name: "token".to_owned(),
        line: 3,
    }];
    let error = send(&get, &options(dir.path())).await.unwrap_err();
    assert_eq!(error.to_string(), "1 variable(s) not defined: token");
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(server.requests(), 0);
}

#[tokio::test]
async fn bad_input_is_reported_before_anything_is_sent() {
    let server = Server::start().await;
    let dir = tempfile::tempdir().unwrap();
    let o = options(dir.path());
    assert_eq!(
        send(&request("GET", "not a url"), &o).await.unwrap_err(),
        ExecError::InvalidUrl
    );
    assert_eq!(
        send(&request("GET", "ftp://example.com/x"), &o)
            .await
            .unwrap_err(),
        ExecError::InvalidUrl
    );
    assert!(matches!(
        send(&request("BAD METHOD", &server.url("/")), &o)
            .await
            .unwrap_err(),
        ExecError::InvalidMethod(_)
    ));
    let mut get = request("GET", &server.url("/"));
    get.headers = vec![("Bad Name".to_owned(), "x".to_owned())];
    assert_eq!(
        send(&get, &o).await.unwrap_err(),
        ExecError::InvalidHeader("Bad Name".to_owned())
    );
    assert_eq!(server.requests(), 0);
}

#[tokio::test]
async fn a_refused_connection_is_a_connect_error_without_the_url() {
    let dir = tempfile::tempdir().unwrap();
    let port = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap().port()
    };
    let error = send(
        &request("GET", &format!("http://127.0.0.1:{port}/x?token=hunter2")),
        &options(dir.path()),
    )
    .await
    .unwrap_err();
    assert!(matches!(error, ExecError::Connect(_)), "{error:?}");
    let shown = format!("{error} {error:?}");
    assert!(!shown.contains("hunter2"), "{shown}");
}

#[tokio::test]
async fn a_server_that_does_not_speak_tls_is_a_tls_error() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    // Answers the TLS hello with plain HTTP text and hangs up.
    let task = tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let mut hello = [0u8; 512];
            let _ = stream.read(&mut hello).await;
            let _ = stream.write_all(b"HTTP/1.1 400 Bad Request\r\n\r\n").await;
            let _ = stream.shutdown().await;
        }
    });
    let dir = tempfile::tempdir().unwrap();
    let error = send(
        &request(
            "GET",
            &format!("https://127.0.0.1:{port}/echo?token=hunter2"),
        ),
        &options(dir.path()),
    )
    .await
    .unwrap_err();
    task.abort();
    assert!(matches!(error, ExecError::Tls(_)), "{error:?}");
    let shown = format!("{error} {error:?}");
    assert!(!shown.contains("hunter2"), "{shown}");
}

#[tokio::test]
async fn a_certificate_nobody_trusts_is_a_tls_error() {
    let server = Server::start_tls().await;
    let dir = tempfile::tempdir().unwrap();
    let error = send(&request("GET", &server.url("/echo")), &options(dir.path()))
        .await
        .unwrap_err();
    assert!(matches!(error, ExecError::Tls(_)), "{error:?}");
}
