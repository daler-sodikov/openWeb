//! Values from the private environment file are never logged or shown in an
//! error, however the request ends.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod server;

use std::io::Write;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ferrule_http_client::{
    Environments, ExecError, ExecOptions, Scope, execute, parse, parse_env_file,
};
use server::Server;
use tokio_util::sync::CancellationToken;

const SECRET: &str = "S3CRET-T0KEN-VALUE";

#[derive(Clone, Default)]
struct Capture(Arc<Mutex<Vec<u8>>>);

impl Write for Capture {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for Capture {
    type Writer = Capture;
    fn make_writer(&'a self) -> Self::Writer {
        self.clone()
    }
}

/// Runs `url` with the secret in the URL query, a header and the body, and
/// returns everything printed about it (log lines, errors, debug output).
async fn run_with_secret(url_template: &str, timeout: Duration) -> (String, String) {
    let shared = parse_env_file(r#"{"dev": {"host": "ignored"}}"#).unwrap();
    let private = parse_env_file(&format!(r#"{{"dev": {{"token": "{SECRET}"}}}}"#)).unwrap();
    let environments = Environments::new(Some(shared), Some(private));
    let environment = environments.environment("dev").unwrap();

    let text = format!(
        "POST {url_template}\nAuthorization: Bearer {{{{token}}}}\nContent-Type: application/json\n\n{{\"t\": \"{{{{token}}}}\"}}\n"
    );
    let file = parse(&text);
    assert!(!file.has_errors(), "{:?}", file.diagnostics);
    let request = &file.requests[0];
    let scope = Scope::for_request(&file, request, Some(&environment));
    let resolved = request.resolve(&scope);
    assert!(resolved.unresolved.is_empty());
    assert!(resolved.url.contains(SECRET) || !url_template.contains("{{token}}"));

    let dir = tempfile::tempdir().unwrap();
    let mut options = ExecOptions::new(dir.path(), dir.path().join("spill"));
    options.timeout = timeout;
    let logs = Capture::default();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_writer(logs.clone())
        .with_ansi(false)
        .finish();
    let result = {
        let _guard = tracing::subscriber::set_default(subscriber);
        execute(&resolved, &scope, &options, &CancellationToken::new()).await
    };
    let shown = format!(
        "{:?} {:?} {:?} {}",
        scope,
        resolved,
        environment,
        match &result {
            Ok(_) => String::new(),
            Err(error) => format!("{error} {error:?}"),
        }
    );
    let logged = String::from_utf8(logs.0.lock().unwrap().clone()).unwrap();
    (logged, shown)
}

fn assert_clean(logged: &str, shown: &str) {
    assert!(!logged.contains(SECRET), "secret in the logs:\n{logged}");
    assert!(!shown.contains(SECRET), "secret in debug output: {shown}");
}

#[tokio::test]
async fn a_successful_request_logs_no_secret() {
    let server = Server::start().await;
    let (logged, shown) = run_with_secret(
        &format!("{}?key={{{{token}}}}", server.url("/echo")),
        Duration::from_secs(10),
    )
    .await;
    assert!(
        logged.contains("http request"),
        "nothing was logged: {logged:?}"
    );
    assert!(logged.contains("http response"), "{logged:?}");
    assert_clean(&logged, &shown);
}

#[tokio::test]
async fn a_redirect_with_the_secret_in_its_query_logs_no_secret() {
    let server = Server::start().await;
    let target = format!("{}?key={SECRET}", server.url("/echo"));
    let (logged, shown) = run_with_secret(
        &format!("{}?to={target}", server.url("/jump")),
        Duration::from_secs(10),
    )
    .await;
    assert!(logged.contains("http request"));
    assert_clean(&logged, &shown);
}

#[tokio::test]
async fn failures_show_no_secret() {
    // Refused connection.
    let port = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap().port()
    };
    let (logged, shown) = run_with_secret(
        &format!("http://127.0.0.1:{port}/x?key={{{{token}}}}"),
        Duration::from_secs(10),
    )
    .await;
    assert!(shown.contains("cannot connect"), "{shown}");
    assert_clean(&logged, &shown);

    // TLS to a server that does not speak it.
    let server = Server::start().await;
    let url = server.url("/echo").replacen("http://", "https://", 1);
    let (logged, shown) =
        run_with_secret(&format!("{url}?key={{{{token}}}}"), Duration::from_secs(3)).await;
    assert!(!shown.is_empty());
    assert_clean(&logged, &shown);

    // A deadline.
    let (logged, shown) = run_with_secret(
        &format!("{}?key={{{{token}}}}", server.url("/slow")),
        Duration::from_millis(200),
    )
    .await;
    assert!(shown.contains("timed out"), "{shown}");
    assert_clean(&logged, &shown);
}

#[test]
fn an_error_for_an_unresolved_secret_names_the_variable_only() {
    let error = ExecError::Unresolved(vec![ferrule_http_client::Unresolved {
        name: "token".to_owned(),
        line: 2,
    }]);
    assert_eq!(error.to_string(), "1 variable(s) not defined: token");
}
