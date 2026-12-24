//! `.http` language support in the session: completion, go to definition and
//! diagnostics of `.http` / `.rest` documents (`ferrule-http-client` does the
//! analysis; this module reads the environment files next to the document and
//! turns the answers into IPC types).
//!
//! The completion list goes through the same sessions as the language
//! server's, so filtering, details and accepting need no special case.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use ferrule_http_client::{
    self as http, CompletionKind, Definition, ENV_FILE, EnvFileKind, EnvText, LangContext,
    PRIVATE_ENV_FILE,
};
use ferrule_ipc::{self as ipc, DocId, IpcError};
use ferrule_lsp_client::lsp_types::{CompletionItem, CompletionItemKind};

use crate::completion::{CompletionSession, rank};
use crate::convert::{buffer_error, to_u32, to_usize};
use crate::session::{DocHandle, DocState, Session, blocking, lock};

/// Environment files bigger than this are ignored (they are small by nature).
const MAX_ENV_FILE: u64 = 1 << 20;

/// Whether a document is an `.http` file (by extension, like the language).
pub(crate) fn is_http(handle: &DocHandle) -> bool {
    handle
        .path
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("http") || ext.eq_ignore_ascii_case("rest"))
}

/// The two environment files in `dir`; a missing or unreadable one is `None`.
fn read_env_files(dir: &Path) -> (Option<String>, Option<String>) {
    let read = |name: &str| {
        let path = dir.join(name);
        let small = std::fs::metadata(&path).is_ok_and(|meta| meta.len() <= MAX_ENV_FILE);
        small.then(|| std::fs::read_to_string(path).ok()).flatten()
    };
    (read(ENV_FILE), read(PRIVATE_ENV_FILE))
}

fn env_path(dir: &Path, file: EnvFileKind) -> PathBuf {
    dir.join(match file {
        EnvFileKind::Shared => ENV_FILE,
        EnvFileKind::Private => PRIVATE_ENV_FILE,
    })
}

/// Runs `f` with the context for the document in `dir`.
fn with_context<T>(dir: &Path, active: Option<&str>, f: impl FnOnce(&LangContext<'_>) -> T) -> T {
    let (shared, private) = read_env_files(dir);
    let mut files = Vec::new();
    if let Some(text) = &shared {
        files.push(EnvText {
            kind: EnvFileKind::Shared,
            text,
        });
    }
    if let Some(text) = &private {
        files.push(EnvText {
            kind: EnvFileKind::Private,
            text,
        });
    }
    f(&LangContext {
        env_files: &files,
        active_environment: active,
    })
}

fn doc_dir(handle: &DocHandle) -> PathBuf {
    handle
        .path
        .parent()
        .map_or_else(PathBuf::new, Path::to_path_buf)
}

fn severity(severity: http::Severity) -> ipc::Severity {
    match severity {
        http::Severity::Error => ipc::Severity::Error,
        http::Severity::Warning => ipc::Severity::Warning,
    }
}

fn item_kind(kind: CompletionKind) -> CompletionItemKind {
    match kind {
        CompletionKind::Variable => CompletionItemKind::VARIABLE,
        CompletionKind::Method => CompletionItemKind::METHOD,
        CompletionKind::Property => CompletionItemKind::PROPERTY,
    }
}

/// Fails when the document changed since the view asked.
fn check_version(state: &DocState, version: u32) -> Result<(), IpcError> {
    if state.doc.version() == version {
        Ok(())
    } else {
        Err(buffer_error(ferrule_buffer::BufferError::VersionMismatch {
            expected: version,
            actual: state.doc.version(),
        }))
    }
}

impl Session {
    /// Chooses the environment (`http-client.env.json`) that `.http`
    /// completion, navigation and diagnostics assume; `None` for "any". The
    /// HTTP client's environment picker sets it.
    pub fn set_http_environment(&self, name: Option<String>) -> Result<(), IpcError> {
        lock(&self.state)?.http_environment = name;
        Ok(())
    }

    /// The environment `.http` analysis assumes.
    pub fn http_environment(&self) -> Result<Option<String>, IpcError> {
        Ok(lock(&self.state)?.http_environment.clone())
    }

    /// Completion for an `.http` document at a UTF-16 offset of `version`.
    pub(crate) async fn http_completion(
        &self,
        handle: Arc<DocHandle>,
        doc_id: DocId,
        version: u32,
        offset: u32,
        trigger: Option<String>,
    ) -> Result<Option<ipc::CompletionList>, IpcError> {
        let service = self.runtime()?.lsp.clone();
        let active = self.http_environment()?;
        let id = service.next_id();
        let session = blocking(move || {
            let state = handle.lock()?;
            check_version(&state, version)?;
            let text = state.doc.text();
            let caret = state.doc.utf16_to_byte_clamped(to_usize(offset));
            // A typed character opens the list only as the second `{` of `{{`.
            if let Some(typed) = &trigger
                && !(typed == "{" && text.get(..caret).is_some_and(|b| b.ends_with("{{")))
            {
                return Ok(None);
            }
            let found = with_context(&doc_dir(&handle), active.as_deref(), |context| {
                http::complete(&text, caret, context)
            });
            let Some(found) = found else {
                return Ok(None);
            };
            let prefix = text.get(found.from..caret).unwrap_or("").to_owned();
            let items: Vec<CompletionItem> = found
                .items
                .into_iter()
                .map(|entry| CompletionItem {
                    label: entry.label,
                    kind: Some(item_kind(entry.kind)),
                    detail: entry.detail,
                    insert_text: Some(entry.insert),
                    ..CompletionItem::default()
                })
                .collect();
            Ok(Some((
                CompletionSession {
                    id,
                    doc: doc_id,
                    from: state.doc.byte_to_utf16(found.from),
                    resolved: vec![false; items.len()],
                    // Analysed in-process: nothing to resolve on a server.
                    origins: vec![None; items.len()],
                    labels: vec![None; items.len()],
                    items,
                },
                prefix,
            )))
        })
        .await?;
        let Some((session, prefix)) = session else {
            return Ok(None);
        };
        let (views, total) = rank(&session.items, &prefix);
        let from = to_u32(session.from);
        service.store_completion(session);
        Ok(Some(ipc::CompletionList {
            session: id,
            from,
            items: views,
            total,
        }))
    }

    /// Go to Declaration for an `.http` document: from a `{{variable}}` to its
    /// `@name = ...` line or its entry in an environment file.
    pub(crate) async fn http_definition(
        &self,
        handle: Arc<DocHandle>,
        version: u32,
        offset: u32,
    ) -> Result<Vec<ipc::NavTarget>, IpcError> {
        let runtime = self.runtime()?;
        let active = self.http_environment()?;
        blocking(move || {
            let state = handle.lock()?;
            check_version(&state, version)?;
            let text = state.doc.text();
            let caret = state.doc.utf16_to_byte_clamped(to_usize(offset));
            let dir = doc_dir(&handle);
            let found = with_context(&dir, active.as_deref(), |context| {
                http::definition(&text, caret, context)
            });
            let mut targets = Vec::new();
            for definition in found {
                let target = match definition {
                    Definition::File { line, column } => ipc::NavTarget {
                        in_project: true,
                        path: handle.rel_path.clone(),
                        line,
                        column,
                        preview: text
                            .lines()
                            .nth(to_usize(line))
                            .unwrap_or("")
                            .trim()
                            .chars()
                            .take(300)
                            .collect(),
                    },
                    Definition::Environment {
                        file,
                        environment,
                        line,
                        column,
                    } => {
                        let path = env_path(&dir, file);
                        let relative = runtime.project.relativize(&path);
                        // Never the line itself: the private file holds secrets.
                        let name = reference_name(&text, caret);
                        ipc::NavTarget {
                            in_project: relative.is_some(),
                            path: relative.unwrap_or_else(|| path.to_string_lossy().into_owned()),
                            line,
                            column,
                            preview: format!("{environment}: {name}"),
                        }
                    }
                };
                if !targets.contains(&target) {
                    targets.push(target);
                }
            }
            Ok(targets)
        })
        .await
    }

    /// Diagnostics of an `.http` document: parser errors and warnings and
    /// variables nothing defines.
    pub(crate) async fn http_diagnostics(
        &self,
        handle: Arc<DocHandle>,
    ) -> Result<ipc::DocDiagnostics, IpcError> {
        let active = self.http_environment()?;
        blocking(move || {
            let state = handle.lock()?;
            let text = state.doc.text();
            let found = with_context(&doc_dir(&handle), active.as_deref(), |context| {
                http::diagnose(&text, context)
            });
            let items = found
                .into_iter()
                .map(|d| ipc::DiagnosticSpan {
                    from: to_u32(state.doc.byte_to_utf16(d.start)),
                    to: to_u32(state.doc.byte_to_utf16(d.end)),
                    severity: severity(d.severity),
                    message: d.message,
                    source: Some("http".into()),
                    code: None,
                    unnecessary: false,
                    deprecated: false,
                })
                .collect();
            Ok(ipc::DocDiagnostics {
                version: state.doc.version(),
                items,
            })
        })
        .await
    }
}

/// The name inside the `{{reference}}` on the caret's line, for a preview that
/// says which variable it is without showing its value.
fn reference_name(text: &str, offset: usize) -> String {
    let offset = offset.min(text.len());
    let line_start = text[..offset].rfind('\n').map_or(0, |i| i + 1);
    let line_end = text[offset..].find('\n').map_or(text.len(), |i| offset + i);
    let line = &text[line_start..line_end];
    let at = (offset - line_start).min(line.len());
    let open = line
        .get(..at)
        .and_then(|before| before.rfind("{{"))
        .or_else(|| {
            line.get(at..)
                .and_then(|rest| rest.find("{{"))
                .map(|i| at + i)
        });
    open.and_then(|open| {
        let inner = line.get(open + 2..)?;
        let close = inner.find("}}")?;
        Some(inner[..close].trim().to_owned())
    })
    .unwrap_or_default()
}
