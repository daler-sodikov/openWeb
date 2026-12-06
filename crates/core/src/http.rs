//! Sending the requests of `.http` files (`ferrule-http-client`): which
//! request, which environment, one task per request, cancel, and the finished
//! event. A request is only ever sent by `http_run`, which the user triggers.
//!
//! Values from the private environment file never leave this module: the
//! frontend gets environment names, and responses and errors carry no query
//! strings (see `ferrule_http_client::execute`).

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ferrule_http_client::{
    self as http, BodyKind, ENV_FILE, EnvFile, Environments, ExecError, ExecOptions,
    PRIVATE_ENV_FILE, ResponseBody, Scope,
};
use ferrule_ipc::{self as ipc, DocId, IpcError, IpcErrorKind};
use tokio_util::sync::CancellationToken;

use crate::events::{EventSink, SessionEvent};
use crate::session::{Session, blocking, lock};

/// Default deadline of a request.
const DEFAULT_TIMEOUT_MS: u32 = 30_000;
/// Default number of redirects followed.
const DEFAULT_REDIRECTS: u32 = 10;
/// Response bodies kept in memory for `http_body` and `http_save_body`.
const KEPT_BODIES: usize = 32;
/// The most of a spilled body `http_body` reads.
const SHOWN_BYTES: u64 = 4 * 1024 * 1024;
/// Bodies up to this size are pretty-printed.
const PRETTY_BYTES: usize = 4 * 1024 * 1024;
/// How long closing the project waits for requests to stop.
const STOP_WAIT: Duration = Duration::from_secs(2);

#[derive(Default)]
struct State {
    next_id: u32,
    /// Requests in flight.
    active: HashMap<u32, CancellationToken>,
    /// Bodies that went to a file, by request.
    files: HashMap<u32, PathBuf>,
    /// Bodies kept in memory, by request: the latest [`KEPT_BODIES`].
    bodies: BTreeMap<u32, KeptBody>,
}

/// A response body the frontend may ask for as text.
struct KeptBody {
    json: bool,
    bytes: Vec<u8>,
}

/// The project's requests in flight and the files of large bodies.
pub(crate) struct Http {
    state: Mutex<State>,
    sink: Arc<dyn EventSink>,
    spill: PathBuf,
    cancel: CancellationToken,
}

impl Http {
    /// `cancel` is cancelled when the project closes; `spill` is where large
    /// bodies go (removed when the project closes).
    pub fn new(sink: Arc<dyn EventSink>, spill: PathBuf, cancel: CancellationToken) -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(State::default()),
            sink,
            spill,
            cancel,
        })
    }

    /// Cancels everything in flight, waits briefly for it to stop and deletes
    /// the files of large bodies. Returns whether all requests stopped.
    pub async fn shut_down(&self) -> bool {
        self.cancel.cancel();
        let deadline = tokio::time::Instant::now() + STOP_WAIT;
        let stopped = loop {
            let empty = self.state.lock().map_or(true, |s| s.active.is_empty());
            if empty {
                break true;
            }
            if tokio::time::Instant::now() >= deadline {
                break false;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        };
        let spill = self.spill.clone();
        let _ = tokio::task::spawn_blocking(move || std::fs::remove_dir_all(spill)).await;
        stopped
    }

    fn start(self: &Arc<Self>) -> Result<(u32, CancellationToken), IpcError> {
        let mut state = lock(&self.state)?;
        state.next_id += 1;
        let id = state.next_id;
        let token = self.cancel.child_token();
        state.active.insert(id, token.clone());
        Ok((id, token))
    }

    fn finish(&self, id: u32, outcome: Result<http::Response, ExecError>) {
        let event = match outcome {
            Ok(response) => {
                let info = response_info(&response);
                if let ResponseBody::Memory(bytes) = &response.body
                    && let Ok(mut state) = self.state.lock()
                {
                    state.bodies.insert(
                        id,
                        KeptBody {
                            json: response.kind == BodyKind::Json,
                            bytes: bytes.clone(),
                        },
                    );
                    while state.bodies.len() > KEPT_BODIES {
                        state.bodies.pop_first();
                    }
                }
                if let Some(path) = &info.body_file
                    && let Ok(mut state) = self.state.lock()
                {
                    state.files.insert(id, PathBuf::from(path));
                }
                ipc::HttpRunFinished {
                    id,
                    response: Some(info),
                    error: None,
                }
            }
            Err(error) => ipc::HttpRunFinished {
                id,
                response: None,
                error: Some(run_error(&error)),
            },
        };
        // Last: a caller that sees the event can rely on the request being
        // gone from `active`.
        if let Ok(mut state) = self.state.lock() {
            state.active.remove(&id);
        }
        self.sink.emit(SessionEvent::HttpFinished(event));
    }
}

impl Session {
    /// The environments next to an `.http` document.
    pub async fn http_environments(
        &self,
        doc_id: DocId,
    ) -> Result<ipc::HttpEnvironments, IpcError> {
        let (_, _, rel) = self.doc_text(doc_id)?;
        let dir = self.http_dir(&rel)?;
        Ok(match read_environments(&dir).await {
            Ok(environments) => ipc::HttpEnvironments {
                names: environments
                    .names()
                    .into_iter()
                    .map(str::to_owned)
                    .collect(),
                error: None,
            },
            Err(message) => ipc::HttpEnvironments {
                names: Vec::new(),
                error: Some(message),
            },
        })
    }

    /// Sends the request at a line of an `.http` document. Returns at once;
    /// the answer comes as `SessionEvent::HttpFinished`. A request that
    /// cannot be sent (syntax error, undefined variable, unknown
    /// environment) is refused here and nothing leaves the machine.
    pub async fn http_run(
        &self,
        request: ipc::HttpRunRequest,
    ) -> Result<ipc::HttpRunStarted, IpcError> {
        let (text, _, rel) = self.doc_text(request.doc_id)?;
        let runtime = self.runtime()?;
        let dir = self.http_dir(&rel)?;

        let file = http::parse(&text);
        let Some(found) = file.request_at_line(request.line) else {
            let reason = file
                .errors()
                .find(|d| d.line == request.line)
                .or_else(|| file.errors().next())
                .map_or_else(
                    || format!("no request at line {}", request.line),
                    ToString::to_string,
                );
            return Err(invalid(reason));
        };

        let environments = read_environments(&dir)
            .await
            .map_err(|message| IpcError::new(IpcErrorKind::InvalidArgument, message))?;
        let environment = match &request.environment {
            None => None,
            Some(name) => Some(environments.environment(name).ok_or_else(|| {
                invalid(format!("no environment named '{name}' next to this file"))
            })?),
        };
        let scope = Scope::for_request(&file, found, environment.as_ref())
            .with_dynamic(Box::new(dynamic_variable));
        let resolved = found.resolve(&scope);
        if !resolved.unresolved.is_empty() {
            return Err(invalid(
                ExecError::Unresolved(resolved.unresolved).to_string(),
            ));
        }

        let mut options = ExecOptions::new(dir, runtime.http.spill.clone());
        options.timeout = Duration::from_millis(u64::from(
            request.timeout_ms.unwrap_or(DEFAULT_TIMEOUT_MS).max(1),
        ));
        options.max_redirects = request.max_redirects.unwrap_or(DEFAULT_REDIRECTS) as usize;

        let http = runtime.http.clone();
        let (id, token) = http.start()?;
        tracing::info!(id, method = %resolved.method, "http request started");
        tokio::spawn(async move {
            let outcome = http::execute(&resolved, &scope, &options, &token).await;
            http.finish(id, outcome);
        });
        Ok(ipc::HttpRunStarted { id })
    }

    /// The requests of an `.http` document, from the same parser that runs
    /// them, for the gutter run icons. Blocks with a syntax error are listed
    /// with `has_error` (and cannot be sent).
    pub fn http_requests(&self, doc_id: DocId) -> Result<Vec<ipc::HttpRequestMark>, IpcError> {
        // Only `.http` and `.rest` documents have requests; the frontend does
        // not decide that.
        let doc = self.doc(doc_id)?;
        if !crate::http_lang::is_http(&doc) {
            return Ok(Vec::new());
        }
        let (text, _, _) = self.doc_text(doc_id)?;
        Ok(request_marks(&http::parse(&text)))
    }

    /// A response body as text. With `pretty`, valid JSON is reformatted
    /// (everything else comes back as received). A body that went to a file
    /// is read up to a limit.
    pub async fn http_body(&self, id: u32, pretty: bool) -> Result<ipc::HttpBody, IpcError> {
        let runtime = self.runtime()?;
        let (kept, file) = {
            let state = lock(&runtime.http.state)?;
            (
                state.bodies.get(&id).map(|b| (b.json, b.bytes.clone())),
                state.files.get(&id).cloned(),
            )
        };
        if let Some((json, bytes)) = kept {
            return Ok(body_text(&bytes, json, pretty, false));
        }
        let Some(path) = file else {
            return Err(IpcError::new(
                IpcErrorKind::NotFound,
                format!("no response body for request {id}"),
            ));
        };
        blocking(move || {
            use std::io::Read;
            let file = std::fs::File::open(&path).map_err(io_error)?;
            let mut bytes = Vec::new();
            file.take(SHOWN_BYTES + 1)
                .read_to_end(&mut bytes)
                .map_err(io_error)?;
            let truncated = bytes.len() as u64 > SHOWN_BYTES;
            bytes.truncate(SHOWN_BYTES as usize);
            Ok(body_text(&bytes, false, false, truncated))
        })
        .await
    }

    /// Writes a response body to `path` (absolute, or relative to the project
    /// root). Refuses to replace an existing file.
    pub async fn http_save_body(&self, id: u32, path: String) -> Result<(), IpcError> {
        let runtime = self.runtime()?;
        let target = {
            let given = PathBuf::from(&path);
            if path.trim().is_empty() {
                return Err(invalid("choose a file name".to_owned()));
            }
            if given.is_absolute() {
                given
            } else {
                runtime.project.root().join(given)
            }
        };
        let (kept, file) = {
            let state = lock(&runtime.http.state)?;
            (
                state.bodies.get(&id).map(|b| b.bytes.clone()),
                state.files.get(&id).cloned(),
            )
        };
        blocking(move || {
            use std::io::Write;
            let mut out = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&target)
                .map_err(|error| {
                    if error.kind() == std::io::ErrorKind::AlreadyExists {
                        IpcError::new(IpcErrorKind::Conflict, "that file already exists")
                    } else {
                        io_error(error)
                    }
                })?;
            let result = match (kept, file) {
                (Some(bytes), _) => out.write_all(&bytes),
                (None, Some(source)) => std::fs::File::open(source)
                    .and_then(|mut input| std::io::copy(&mut input, &mut out).map(|_| ())),
                (None, None) => {
                    drop(out);
                    let _ = std::fs::remove_file(&target);
                    return Err(IpcError::new(
                        IpcErrorKind::NotFound,
                        format!("no response body for request {id}"),
                    ));
                }
            };
            if let Err(error) = result {
                drop(out);
                let _ = std::fs::remove_file(&target);
                return Err(io_error(error));
            }
            Ok(())
        })
        .await
    }

    /// Cancels a request in flight.
    pub async fn http_cancel(&self, id: u32) -> Result<(), IpcError> {
        let runtime = self.runtime()?;
        let token = lock(&runtime.http.state)?.active.get(&id).cloned();
        match token {
            Some(token) => {
                token.cancel();
                Ok(())
            }
            None => Err(IpcError::new(
                IpcErrorKind::NotFound,
                format!("no request {id} in flight"),
            )),
        }
    }

    /// Deletes the file of a response body that was too big for memory.
    /// Does nothing for a request without one.
    pub async fn http_discard(&self, id: u32) -> Result<(), IpcError> {
        let runtime = self.runtime()?;
        let path = lock(&runtime.http.state)?.files.remove(&id);
        if let Some(path) = path {
            let _ = tokio::fs::remove_file(path).await;
        }
        Ok(())
    }

    /// The folder of an `.http` document (its relative paths and its
    /// environment files live there).
    fn http_dir(&self, rel: &str) -> Result<PathBuf, IpcError> {
        let root = self.runtime()?.project.root().to_path_buf();
        Ok(root
            .join(rel)
            .parent()
            .map_or(root.clone(), Path::to_path_buf))
    }
}

fn io_error(error: std::io::Error) -> IpcError {
    IpcError::new(IpcErrorKind::Io, format!("{}", error.kind()))
}

/// The gutter entries of a parsed file, in line order.
fn request_marks(file: &http::HttpFile) -> Vec<ipc::HttpRequestMark> {
    let mut marks: Vec<ipc::HttpRequestMark> = file
        .requests
        .iter()
        .map(|request| ipc::HttpRequestMark {
            line: request.line,
            method: request.method.clone(),
            title: request.title.clone(),
            has_error: false,
        })
        .collect();
    // An error outside every request that parsed belongs to a block that was
    // dropped; one entry per such block (its first error).
    let mut last_error_block_line = 0;
    for error in file.errors() {
        if file
            .requests
            .iter()
            .any(|r| r.first_line <= error.line && error.line <= r.last_line)
        {
            continue;
        }
        if error.line <= last_error_block_line + 1 && last_error_block_line != 0 {
            last_error_block_line = error.line;
            continue;
        }
        last_error_block_line = error.line;
        marks.push(ipc::HttpRequestMark {
            line: error.line,
            method: String::new(),
            title: None,
            has_error: true,
        });
    }
    marks.sort_by_key(|mark| mark.line);
    marks
}

/// Bytes as text; valid JSON reformatted when `pretty`.
fn body_text(bytes: &[u8], json: bool, pretty: bool, truncated: bool) -> ipc::HttpBody {
    if pretty
        && json
        && !truncated
        && bytes.len() <= PRETTY_BYTES
        && let Ok(value) = serde_json::from_slice::<serde_json::Value>(bytes)
        && let Ok(text) = serde_json::to_string_pretty(&value)
    {
        return ipc::HttpBody {
            text,
            pretty: true,
            truncated,
        };
    }
    ipc::HttpBody {
        text: String::from_utf8_lossy(bytes).into_owned(),
        pretty: false,
        truncated,
    }
}

fn invalid(message: String) -> IpcError {
    IpcError::new(IpcErrorKind::InvalidArgument, message)
}

/// `{{$timestamp}}`: Unix seconds. The other dynamic variables of other
/// tools are not supported yet and stay unresolved.
fn dynamic_variable(name: &str) -> Option<String> {
    match name {
        "$timestamp" => {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .ok()?;
            Some(now.as_secs().to_string())
        }
        _ => None,
    }
}

async fn read_env_file(dir: &Path, name: &str) -> Result<Option<EnvFile>, String> {
    let text = match tokio::fs::read_to_string(dir.join(name)).await {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("cannot read {name}: {}", error.kind())),
    };
    http::parse_env_file(&text)
        .map(Some)
        .map_err(|error| format!("{name}: {error}"))
}

async fn read_environments(dir: &Path) -> Result<Environments, String> {
    let shared = read_env_file(dir, ENV_FILE).await?;
    let private = read_env_file(dir, PRIVATE_ENV_FILE).await?;
    Ok(Environments::new(shared, private))
}

fn hop(hop: &http::Hop) -> ipc::HttpHop {
    ipc::HttpHop {
        from: hop.from.clone(),
        status: hop.status,
        to: hop.to.clone(),
    }
}

fn response_info(response: &http::Response) -> ipc::HttpResponseInfo {
    let (body_text, body_file) = match &response.body {
        ResponseBody::Memory(bytes) if response.kind != BodyKind::Binary => {
            (Some(String::from_utf8_lossy(bytes).into_owned()), None)
        }
        ResponseBody::Memory(_) => (None, None),
        ResponseBody::File(path) => (None, Some(path.to_string_lossy().into_owned())),
    };
    ipc::HttpResponseInfo {
        status: response.status,
        reason: response.reason.clone(),
        headers: response
            .headers
            .iter()
            .map(|(name, value)| ipc::HttpHeader {
                name: name.clone(),
                value: value.clone(),
            })
            .collect(),
        // A body is at most `max_body` (1 GiB) bytes, exact in an f64.
        size: response.size as f64,
        kind: match response.kind {
            BodyKind::Json => ipc::HttpBodyKind::Json,
            BodyKind::Text => ipc::HttpBodyKind::Text,
            BodyKind::Binary => ipc::HttpBodyKind::Binary,
        },
        body_text,
        body_file,
        redirects: response.redirects.iter().map(hop).collect(),
        final_url: response.final_url.clone(),
        timings: ipc::HttpTimings {
            headers_ms: response.timings.headers_ms,
            body_ms: response.timings.body_ms,
            total_ms: response.timings.total_ms,
        },
    }
}

fn run_error(error: &ExecError) -> ipc::HttpRunError {
    use ipc::HttpErrorKind as Kind;
    let (kind, redirects) = match error {
        ExecError::Cancelled => (Kind::Cancelled, Vec::new()),
        ExecError::Timeout(_) => (Kind::Timeout, Vec::new()),
        ExecError::TooManyRedirects { chain, .. } => {
            (Kind::TooManyRedirects, chain.iter().map(hop).collect())
        }
        ExecError::Tls(_) => (Kind::Tls, Vec::new()),
        ExecError::Connect(_) => (Kind::Connect, Vec::new()),
        ExecError::TooLarge(_) => (Kind::TooLarge, Vec::new()),
        ExecError::Unresolved(_)
        | ExecError::InvalidUrl
        | ExecError::InvalidMethod(_)
        | ExecError::InvalidHeader(_)
        | ExecError::BodyFile { .. }
        | ExecError::BadRedirect => (Kind::InvalidRequest, Vec::new()),
        ExecError::Spill(_) | ExecError::Network(_) => (Kind::Other, Vec::new()),
    };
    ipc::HttpRunError {
        kind,
        message: error.to_string(),
        redirects,
    }
}
