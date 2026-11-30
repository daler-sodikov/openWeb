//! Sending a resolved request (HTTP-2).
//!
//! [`execute`] is the only place in this crate that touches the network, and
//! it only runs when a caller asks for it: nothing here starts on its own.
//! It follows redirects itself (so the chain and the limit are ours), applies
//! one deadline to the whole exchange, stops at once when the
//! [`CancellationToken`] is cancelled, and streams the body into memory until
//! it passes [`ExecOptions::memory_limit`], then into a temporary file.
//!
//! Secrets: header values, the URL's query and the body are never logged, and
//! no error shows them (errors name the host at most).

use std::error::Error as _;
use std::path::{Path, PathBuf};
use std::sync::Once;
use std::time::{Duration, Instant};

use futures_util::StreamExt;
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use reqwest::{Method, StatusCode, Url};
use tokio::io::AsyncWriteExt;
use tokio_util::sync::CancellationToken;

use crate::vars::{ResolvedBodyPart, ResolvedRequest, Scope, Unresolved};

/// How a request is sent.
#[derive(Debug, Clone)]
pub struct ExecOptions {
    /// Redirects followed before giving up (`0`: none are followed and the
    /// 3xx response is the result).
    pub max_redirects: usize,
    /// The whole exchange, redirects and body included.
    pub timeout: Duration,
    /// Connecting to one host.
    pub connect_timeout: Duration,
    /// A body bigger than this goes to a file in [`ExecOptions::spill_dir`].
    pub memory_limit: u64,
    /// A body bigger than this is an error (the transfer stops).
    pub max_body: u64,
    /// Where large bodies are written.
    pub spill_dir: PathBuf,
    /// What relative paths of `< file` bodies are relative to (the folder of
    /// the `.http` file).
    pub base_dir: PathBuf,
}

impl ExecOptions {
    /// The defaults: 10 redirects, 30 s, 10 s to connect, 1 MiB in memory,
    /// 1 GiB at most.
    pub fn new(base_dir: impl Into<PathBuf>, spill_dir: impl Into<PathBuf>) -> Self {
        Self {
            max_redirects: 10,
            timeout: Duration::from_secs(30),
            connect_timeout: Duration::from_secs(10),
            memory_limit: 1024 * 1024,
            max_body: 1024 * 1024 * 1024,
            spill_dir: spill_dir.into(),
            base_dir: base_dir.into(),
        }
    }
}

/// What the body looks like.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BodyKind {
    /// JSON (by content type, or text that parses and is in memory).
    Json,
    /// Text in UTF-8 (or a text content type).
    Text,
    /// Anything else.
    Binary,
}

/// Where the body is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResponseBody {
    /// All of it.
    Memory(Vec<u8>),
    /// Too big for memory: the file holds it. The caller owns the file and
    /// deletes it when it no longer needs the response.
    File(PathBuf),
}

/// One redirect that was followed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hop {
    /// The URL that answered with the redirect (query removed).
    pub from: String,
    /// The status of that answer.
    pub status: u16,
    /// Where it pointed (query removed).
    pub to: String,
}

/// How long the parts took.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Timings {
    /// Start to the headers of the final answer, redirects included.
    pub headers_ms: f64,
    /// The headers of the final answer to the last byte of the body.
    pub body_ms: f64,
    /// All of it.
    pub total_ms: f64,
}

/// An answer.
#[derive(Debug, Clone, PartialEq)]
pub struct Response {
    /// Status code.
    pub status: u16,
    /// The standard reason phrase, if there is one.
    pub reason: String,
    /// Header names and values in order (values that are not text are
    /// shown lossily).
    pub headers: Vec<(String, String)>,
    /// The body.
    pub body: ResponseBody,
    /// Its size in bytes.
    pub size: u64,
    /// What it looks like.
    pub kind: BodyKind,
    /// The redirects followed, in order.
    pub redirects: Vec<Hop>,
    /// The URL that gave this answer, query removed.
    pub final_url: String,
    /// Timings.
    pub timings: Timings,
}

/// Why a request did not produce a response.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ExecError {
    /// Variables were not defined; nothing was sent.
    #[error("{} variable(s) not defined: {}", .0.len(), names(.0))]
    Unresolved(Vec<Unresolved>),
    /// The URL is not an absolute `http` or `https` URL.
    #[error("not a valid http(s) URL")]
    InvalidUrl,
    /// The method is not a valid token.
    #[error("invalid method {0:?}")]
    InvalidMethod(String),
    /// A header name or value cannot be sent.
    #[error("invalid header {0:?}")]
    InvalidHeader(String),
    /// A body file could not be read.
    #[error("cannot read body file {path}: {message}")]
    BodyFile {
        /// The path as resolved.
        path: String,
        /// The reason.
        message: String,
    },
    /// The deadline passed.
    #[error("timed out after {0} ms")]
    Timeout(u64),
    /// The caller cancelled.
    #[error("cancelled")]
    Cancelled,
    /// More redirects than allowed.
    #[error("more than {limit} redirects")]
    TooManyRedirects {
        /// The limit.
        limit: usize,
        /// The ones followed.
        chain: Vec<Hop>,
    },
    /// A redirect without a usable `Location`.
    #[error("redirect without a usable Location")]
    BadRedirect,
    /// The TLS handshake or the certificate failed.
    #[error("TLS error: {0}")]
    Tls(String),
    /// Could not connect (DNS, refused, unreachable).
    #[error("cannot connect: {0}")]
    Connect(String),
    /// The body is bigger than [`ExecOptions::max_body`].
    #[error("response body is larger than {0} bytes")]
    TooLarge(u64),
    /// A file could not be written for a large body.
    #[error("cannot write the response to a file: {0}")]
    Spill(String),
    /// Any other failure while talking to the server.
    #[error("request failed: {0}")]
    Network(String),
}

fn names(unresolved: &[Unresolved]) -> String {
    let mut names: Vec<&str> = unresolved.iter().map(|u| u.name.as_str()).collect();
    names.dedup();
    names.join(", ")
}

static PROVIDER: Once = Once::new();

/// The process-wide TLS crypto provider (ring); installed once.
fn install_provider() {
    PROVIDER.call_once(|| {
        // Err means another provider is already installed: that one is used.
        let _ = rustls::crypto::ring::default_provider().install_default();
    });
}

/// `url` without query and fragment, for chains and logs: a token in a query
/// string must not travel further than the request.
fn display_url(url: &Url) -> String {
    let mut url = url.clone();
    url.set_query(None);
    url.set_fragment(None);
    let _ = url.set_password(None);
    let _ = url.set_username("");
    url.to_string()
}

/// Sends `request` and returns the answer.
///
/// `scope` is only used to replace variables in `<@` body files. Nothing is
/// sent when `request.unresolved` is not empty.
pub async fn execute(
    request: &ResolvedRequest,
    scope: &Scope,
    options: &ExecOptions,
    cancel: &CancellationToken,
) -> Result<Response, ExecError> {
    if !request.unresolved.is_empty() {
        return Err(ExecError::Unresolved(request.unresolved.clone()));
    }
    install_provider();
    let started = Instant::now();
    let run = run(request, scope, options, cancel, started);
    tokio::select! {
        biased;
        () = cancel.cancelled() => Err(ExecError::Cancelled),
        result = tokio::time::timeout(options.timeout, run) => match result {
            Ok(result) => result,
            Err(_) => Err(ExecError::Timeout(
                u64::try_from(options.timeout.as_millis()).unwrap_or(u64::MAX),
            )),
        },
    }
}

/// The request as it goes on the wire, kept to resend on a redirect.
struct Wire {
    method: Method,
    url: Url,
    headers: HeaderMap,
    body: Option<Vec<u8>>,
}

async fn run(
    request: &ResolvedRequest,
    scope: &Scope,
    options: &ExecOptions,
    cancel: &CancellationToken,
    started: Instant,
) -> Result<Response, ExecError> {
    let mut wire = prepare(request, scope, options).await?;
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(options.connect_timeout)
        .user_agent(concat!("ferrule/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|error| ExecError::Network(describe(&error)))?;

    let mut hops: Vec<Hop> = Vec::new();
    loop {
        tracing::debug!(
            method = %wire.method,
            host = wire.url.host_str().unwrap_or(""),
            "http request"
        );
        let mut builder = client
            .request(wire.method.clone(), wire.url.clone())
            .headers(wire.headers.clone());
        if let Some(body) = &wire.body {
            builder = builder.body(body.clone());
        }
        let response = builder.send().await.map_err(|error| classify(&error))?;
        let headers_at = started.elapsed();
        let status = response.status();
        if status.is_redirection()
            && status != StatusCode::NOT_MODIFIED
            && options.max_redirects > 0
            && let Some(location) = response.headers().get(reqwest::header::LOCATION)
        {
            if hops.len() >= options.max_redirects {
                return Err(ExecError::TooManyRedirects {
                    limit: options.max_redirects,
                    chain: hops,
                });
            }
            let next = location
                .to_str()
                .ok()
                .and_then(|location| wire.url.join(location).ok())
                .filter(|url| matches!(url.scheme(), "http" | "https"))
                .ok_or(ExecError::BadRedirect)?;
            hops.push(Hop {
                from: display_url(&wire.url),
                status: status.as_u16(),
                to: display_url(&next),
            });
            follow(&mut wire, status, next);
            continue;
        }
        return finish(response, hops, options, cancel, started, headers_at).await;
    }
}

/// Changes `wire` for the redirect to `next`.
fn follow(wire: &mut Wire, status: StatusCode, next: Url) {
    let same_origin = wire.url.origin() == next.origin();
    let to_get = match status {
        StatusCode::SEE_OTHER => wire.method != Method::HEAD,
        StatusCode::MOVED_PERMANENTLY | StatusCode::FOUND => wire.method == Method::POST,
        _ => false,
    };
    if to_get {
        wire.method = Method::GET;
        wire.body = None;
        wire.headers.remove(reqwest::header::CONTENT_TYPE);
        wire.headers.remove(reqwest::header::CONTENT_LENGTH);
    }
    if !same_origin {
        // Credentials stay with the server they were meant for.
        wire.headers.remove(reqwest::header::AUTHORIZATION);
        wire.headers.remove(reqwest::header::COOKIE);
        wire.headers.remove(reqwest::header::PROXY_AUTHORIZATION);
    }
    wire.url = next;
}

async fn prepare(
    request: &ResolvedRequest,
    scope: &Scope,
    options: &ExecOptions,
) -> Result<Wire, ExecError> {
    let url = Url::parse(&request.url)
        .ok()
        .filter(|url| matches!(url.scheme(), "http" | "https") && url.host_str().is_some())
        .ok_or(ExecError::InvalidUrl)?;
    let method = Method::from_bytes(request.method.as_bytes())
        .map_err(|_| ExecError::InvalidMethod(request.method.clone()))?;
    let mut headers = HeaderMap::new();
    for (name, value) in &request.headers {
        let header_name = HeaderName::from_bytes(name.as_bytes())
            .map_err(|_| ExecError::InvalidHeader(name.clone()))?;
        let header_value =
            HeaderValue::from_str(value).map_err(|_| ExecError::InvalidHeader(name.clone()))?;
        headers.append(header_name, header_value);
    }
    let mut body = Vec::new();
    let mut has_body = false;
    for part in &request.body {
        has_body = true;
        match part {
            ResolvedBodyPart::Text(text) => body.extend_from_slice(text.as_bytes()),
            ResolvedBodyPart::File { path, substitute } => {
                let bytes = read_body_file(path, *substitute, scope, &options.base_dir).await?;
                body.extend_from_slice(&bytes);
            }
        }
    }
    Ok(Wire {
        method,
        url,
        headers,
        body: has_body.then_some(body),
    })
}

async fn read_body_file(
    path: &str,
    substitute: bool,
    scope: &Scope,
    base_dir: &Path,
) -> Result<Vec<u8>, ExecError> {
    let resolved = base_dir.join(path);
    let fail = |message: String| ExecError::BodyFile {
        path: path.to_owned(),
        message,
    };
    let bytes = tokio::fs::read(&resolved)
        .await
        .map_err(|error| fail(error.kind().to_string()))?;
    if !substitute {
        return Ok(bytes);
    }
    let text = String::from_utf8(bytes).map_err(|_| fail("not UTF-8".to_owned()))?;
    let expanded = scope.expand(&text);
    if !expanded.unresolved.is_empty() {
        return Err(ExecError::Unresolved(
            expanded
                .unresolved
                .into_iter()
                .map(|name| Unresolved { name, line: 0 })
                .collect(),
        ));
    }
    Ok(expanded.text.into_bytes())
}

async fn finish(
    response: reqwest::Response,
    redirects: Vec<Hop>,
    options: &ExecOptions,
    cancel: &CancellationToken,
    started: Instant,
    headers_at: Duration,
) -> Result<Response, ExecError> {
    let status = response.status();
    let final_url = display_url(response.url());
    let headers: Vec<(String, String)> = response
        .headers()
        .iter()
        .map(|(name, value)| {
            (
                name.as_str().to_owned(),
                String::from_utf8_lossy(value.as_bytes()).into_owned(),
            )
        })
        .collect();
    let content_type = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);

    let mut sink = Sink::new(options);
    let mut stream = response.bytes_stream();
    loop {
        let chunk = tokio::select! {
            biased;
            () = cancel.cancelled() => return Err(ExecError::Cancelled),
            chunk = stream.next() => chunk,
        };
        match chunk {
            None => break,
            Some(Err(error)) => return Err(classify(&error)),
            Some(Ok(chunk)) => sink.push(&chunk).await?,
        }
    }
    let done = started.elapsed();
    let (body, size, head) = sink.finish().await?;
    tracing::debug!(status = status.as_u16(), size, "http response");
    let kind = detect(content_type.as_deref(), &head, &body);
    Ok(Response {
        status: status.as_u16(),
        reason: status.canonical_reason().unwrap_or("").to_owned(),
        headers,
        body,
        size,
        kind,
        redirects,
        final_url,
        timings: Timings {
            headers_ms: ms(headers_at),
            body_ms: ms(done.saturating_sub(headers_at)),
            total_ms: ms(done),
        },
    })
}

fn ms(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}

/// Collects a body: memory first, a file once it is too big. A file that is
/// not finished (error, cancel) is deleted when the sink is dropped.
struct Sink {
    memory: Vec<u8>,
    file: Option<(tokio::fs::File, tempfile::TempPath)>,
    size: u64,
    head: Vec<u8>,
    memory_limit: u64,
    max_body: u64,
    spill_dir: PathBuf,
}

const HEAD_LEN: usize = 8 * 1024;

impl Sink {
    fn new(options: &ExecOptions) -> Self {
        Self {
            memory: Vec::new(),
            file: None,
            size: 0,
            head: Vec::new(),
            memory_limit: options.memory_limit,
            max_body: options.max_body,
            spill_dir: options.spill_dir.clone(),
        }
    }

    async fn push(&mut self, chunk: &[u8]) -> Result<(), ExecError> {
        self.size += chunk.len() as u64;
        if self.size > self.max_body {
            return Err(ExecError::TooLarge(self.max_body));
        }
        if self.head.len() < HEAD_LEN {
            let room = HEAD_LEN - self.head.len();
            self.head.extend_from_slice(&chunk[..chunk.len().min(room)]);
        }
        if self.file.is_none() && self.size > self.memory_limit {
            let spill = |error: std::io::Error| ExecError::Spill(error.kind().to_string());
            tokio::fs::create_dir_all(&self.spill_dir)
                .await
                .map_err(spill)?;
            let (std_file, path) = tempfile::Builder::new()
                .prefix("response-")
                .tempfile_in(&self.spill_dir)
                .map_err(spill)?
                .into_parts();
            let mut file = tokio::fs::File::from_std(std_file);
            file.write_all(&self.memory).await.map_err(spill)?;
            self.memory = Vec::new();
            self.file = Some((file, path));
        }
        match &mut self.file {
            Some((file, _)) => file
                .write_all(chunk)
                .await
                .map_err(|error| ExecError::Spill(error.kind().to_string()))?,
            None => self.memory.extend_from_slice(chunk),
        }
        Ok(())
    }

    async fn finish(self) -> Result<(ResponseBody, u64, Vec<u8>), ExecError> {
        let Self {
            memory,
            file,
            size,
            head,
            ..
        } = self;
        let body = match file {
            None => ResponseBody::Memory(memory),
            Some((mut file, path)) => {
                file.flush()
                    .await
                    .map_err(|error| ExecError::Spill(error.kind().to_string()))?;
                let path = path
                    .keep()
                    .map_err(|error| ExecError::Spill(error.error.kind().to_string()))?;
                ResponseBody::File(path)
            }
        };
        Ok((body, size, head))
    }
}

/// Content type first, then what the first bytes look like.
fn detect(content_type: Option<&str>, head: &[u8], body: &ResponseBody) -> BodyKind {
    let media = content_type
        .and_then(|value| value.split(';').next())
        .map(|media| media.trim().to_ascii_lowercase())
        .unwrap_or_default();
    if media == "application/json" || media.ends_with("+json") {
        return BodyKind::Json;
    }
    let text_type = media.starts_with("text/")
        || media.ends_with("+xml")
        || matches!(
            media.as_str(),
            "application/xml"
                | "application/javascript"
                | "application/x-www-form-urlencoded"
                | "application/yaml"
        );
    let binary_type = media.starts_with("image/")
        || media.starts_with("audio/")
        || media.starts_with("video/")
        || matches!(
            media.as_str(),
            "application/octet-stream" | "application/pdf" | "application/zip"
        );
    if binary_type {
        return BodyKind::Binary;
    }
    // A prefix can end inside a character; only that case is forgiven.
    let looks_text = match std::str::from_utf8(head) {
        Ok(_) => !head.contains(&0),
        Err(error) => error.error_len().is_none() && !head.contains(&0),
    };
    if !looks_text {
        return BodyKind::Binary;
    }
    if text_type {
        return BodyKind::Text;
    }
    if let ResponseBody::Memory(bytes) = body
        && matches!(bytes.first(), Some(b'{' | b'['))
        && serde_json::from_slice::<serde::de::IgnoredAny>(bytes).is_ok()
    {
        return BodyKind::Json;
    }
    BodyKind::Text
}

/// Turns a transport error into ours. Messages never carry the URL.
fn classify(error: &reqwest::Error) -> ExecError {
    if error.is_timeout() {
        return ExecError::Connect("connection timed out".to_owned());
    }
    let text = describe(error);
    if is_tls(error) {
        return ExecError::Tls(text);
    }
    if error.is_connect() {
        return ExecError::Connect(text);
    }
    ExecError::Network(text)
}

fn is_tls(error: &reqwest::Error) -> bool {
    let mut source: Option<&(dyn std::error::Error + 'static)> = Some(error);
    while let Some(current) = source {
        if current.is::<rustls::Error>() {
            return true;
        }
        if let Some(io) = current.downcast_ref::<std::io::Error>()
            && io_holds_rustls(io)
        {
            return true;
        }
        let message = current.to_string().to_ascii_lowercase();
        if message.contains("certificate") || message.contains("tls handshake") {
            return true;
        }
        source = current.source();
    }
    false
}

/// An `io::Error` that wraps (maybe through more `io::Error`s) a TLS error;
/// `io::Error::source` skips the error it wraps, so the chain misses it.
fn io_holds_rustls(error: &std::io::Error) -> bool {
    match error.get_ref() {
        Some(inner) if inner.is::<rustls::Error>() => true,
        Some(inner) => inner
            .downcast_ref::<std::io::Error>()
            .is_some_and(io_holds_rustls),
        None => false,
    }
}

/// The chain of causes, without the URL reqwest puts in the first message.
fn describe(error: &reqwest::Error) -> String {
    let mut parts: Vec<String> = Vec::new();
    let mut source: Option<&(dyn std::error::Error + 'static)> = error.source();
    while let Some(current) = source {
        parts.push(current.to_string());
        source = current.source();
    }
    if parts.is_empty() {
        // `without_url` keeps the kind ("error sending request") only.
        let mut bare = error.to_string();
        if let Some(url) = error.url() {
            bare = bare.replace(url.as_str(), "");
        }
        return bare.trim().to_owned();
    }
    parts.join(": ")
}
