//! Code insight commands backed by the language server: hover, navigation,
//! diagnostics, problems and server status (`docs/ARCHITECTURE.md`, 4.7).
//!
//! Each request locks the document briefly (sync, position, send), then
//! waits for the server without any lock held.

use std::path::PathBuf;
use std::sync::Arc;

use ferrule_buffer::{LinePos, Rope};
use ferrule_ipc::{self as ipc, DocId, IpcError};
use ferrule_lsp_client::lsp_types::request::{
    GotoDefinition, GotoImplementation, GotoTypeDefinition, HoverRequest, Request,
};
use ferrule_lsp_client::lsp_types::{
    GotoDefinitionParams, GotoDefinitionResponse, HoverContents, HoverParams,
    HoverProviderCapability, ImplementationProviderCapability, MarkedString, MarkupKind,
    PartialResultParams, Position, Range, ServerCapabilities, TextDocumentIdentifier,
    TextDocumentPositionParams, TypeDefinitionProviderCapability, Uri, WorkDoneProgressParams,
};
use ferrule_lsp_client::{PendingRequest, Supervisor, uri_to_path};

use crate::convert::{buffer_error, to_u32, to_usize};
use crate::hover_html::{plain_text_html, render_markdown};
use crate::lsp::{diagnostic_spans, is_script, lsp_error};
use crate::lsp_servers::{LspServers, offered, wait_all};
use crate::session::{DocHandle, DocState, Session, blocking};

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

fn position(state: &DocState, offset: u32) -> Position {
    let pos = state.doc.line_pos(to_usize(offset));
    Position::new(to_u32(pos.line), to_u32(pos.character))
}

fn text_position(uri: &Uri, position: Position) -> TextDocumentPositionParams {
    TextDocumentPositionParams {
        text_document: TextDocumentIdentifier { uri: uri.clone() },
        position,
    }
}

/// Markdown of a hover, or `None` for plain text.
fn hover_markdown(contents: HoverContents) -> Result<String, String> {
    let marked = |m: MarkedString| match m {
        MarkedString::String(text) => text,
        MarkedString::LanguageString(code) => {
            format!("```{}\n{}\n```", code.language, code.value)
        }
    };
    match contents {
        HoverContents::Scalar(m) => Ok(marked(m)),
        HoverContents::Array(items) => Ok(items
            .into_iter()
            .map(marked)
            .collect::<Vec<_>>()
            .join("\n\n")),
        HoverContents::Markup(markup) => match markup.kind {
            MarkupKind::Markdown => Ok(markup.value),
            MarkupKind::PlainText => Err(markup.value),
        },
    }
}

fn targets(response: Option<GotoDefinitionResponse>) -> Vec<(Uri, Range)> {
    match response {
        None => Vec::new(),
        Some(GotoDefinitionResponse::Scalar(location)) => vec![(location.uri, location.range)],
        Some(GotoDefinitionResponse::Array(locations)) => locations
            .into_iter()
            .map(|location| (location.uri, location.range))
            .collect(),
        Some(GotoDefinitionResponse::Link(links)) => links
            .into_iter()
            .map(|link| (link.target_uri, link.target_selection_range))
            .collect(),
    }
}

fn start_navigation<R>(
    supervisor: &Supervisor,
    params: GotoDefinitionParams,
) -> Result<PendingRequest<Option<GotoDefinitionResponse>>, IpcError>
where
    R: Request<Params = GotoDefinitionParams, Result = Option<GotoDefinitionResponse>>,
{
    supervisor.start_request::<R>(params).map_err(lsp_error)
}

fn offers_hover(caps: &ServerCapabilities) -> bool {
    !matches!(
        caps.hover_provider,
        None | Some(HoverProviderCapability::Simple(false))
    )
}

fn offers_navigation(kind: ipc::NavKind) -> fn(&ServerCapabilities) -> bool {
    match kind {
        ipc::NavKind::Definition => {
            |caps: &ServerCapabilities| offered(caps.definition_provider.as_ref())
        }
        ipc::NavKind::TypeDefinition => |caps: &ServerCapabilities| {
            !matches!(
                caps.type_definition_provider,
                None | Some(TypeDefinitionProviderCapability::Simple(false))
            )
        },
        ipc::NavKind::Implementation => |caps: &ServerCapabilities| {
            !matches!(
                caps.implementation_provider,
                None | Some(ImplementationProviderCapability::Simple(false))
            )
        },
    }
}

/// Escapes text for HTML.
fn escape_html(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

impl Session {
    /// The open document and the project's language servers.
    fn insight(&self, doc_id: DocId) -> Result<(Arc<DocHandle>, Arc<LspServers>), IpcError> {
        let runtime = self.runtime()?;
        let handle = self.doc(doc_id)?;
        Ok((handle, runtime.lsp.clone()))
    }

    /// Hover / Quick Documentation at a UTF-16 offset of `version`, from
    /// every server of the document that offers it (the main server's
    /// first, the others under their names). `None` when there is nothing
    /// to show or no server is running; a newer hover for the same document
    /// cancels this one (`Cancelled`).
    pub async fn hover(
        &self,
        doc_id: DocId,
        version: u32,
        offset: u32,
    ) -> Result<Option<ipc::HoverResult>, IpcError> {
        let (handle, servers) = self.insight(doc_id)?;
        let Some(uri) = handle.uri.clone().filter(|_| handle.lsp_language.is_some()) else {
            return Ok(None);
        };
        let token = servers.hover_token(doc_id);
        let h = handle.clone();
        let s = servers.clone();
        let pending = blocking(move || {
            let mut state = h.lock()?;
            check_version(&state, version)?;
            let params = HoverParams {
                text_document_position_params: text_position(&uri, position(&state, offset)),
                work_done_progress_params: WorkDoneProgressParams::default(),
            };
            let mut pending = Vec::new();
            for target in s.targets(&h, &mut state, offers_hover, true) {
                match target
                    .supervisor
                    .start_request::<HoverRequest>(params.clone())
                {
                    Ok(request) => pending.push((target.service, request)),
                    Err(err) => {
                        tracing::debug!(server = target.service.name(), %err, "hover not sent")
                    }
                }
            }
            Ok::<_, IpcError>(pending)
        })
        .await?;
        if pending.is_empty() {
            return Ok(None);
        }
        let answers = wait_all(pending, &token).await?;
        let hovers: Vec<_> = answers
            .into_iter()
            .filter_map(|(service, hover)| Some((servers.label(&handle, &service), hover?)))
            .collect();
        if hovers.is_empty() {
            return Ok(None);
        }
        let registry = self.registry.clone();
        blocking(move || {
            let mut sections: Vec<String> = Vec::new();
            let mut range = None;
            for (label, hover) in hovers {
                let html = match hover_markdown(hover.contents) {
                    Ok(markdown) => render_markdown(&markdown, &registry),
                    Err(plain) => plain_text_html(&plain),
                };
                if html.trim().is_empty() || sections.iter().any(|s| s.ends_with(&html)) {
                    continue;
                }
                range = range.or(hover.range);
                sections.push(match label {
                    Some(name) if !sections.is_empty() => {
                        format!("<p><em>{}</em></p>{html}", escape_html(name))
                    }
                    _ => html,
                });
            }
            if sections.is_empty() {
                return Ok(None);
            }
            let html = sections.join("<hr>");
            let state = handle.lock()?;
            let doc = &state.doc;
            let offset_of = |p: Position| {
                to_u32(doc.offset_of(LinePos::new(p.line as usize, p.character as usize)))
            };
            let (from, to) = match range {
                Some(range) => (offset_of(range.start), offset_of(range.end)),
                None => (offset, offset),
            };
            Ok(Some(ipc::HoverResult {
                version: doc.version(),
                from,
                to,
                html,
            }))
        })
        .await
    }

    /// Go to Declaration / Type Declaration / Implementation at a UTF-16
    /// offset of `version`, answered by the first server of the document
    /// that offers it. A newer navigation cancels this one.
    pub async fn goto_definition(
        &self,
        doc_id: DocId,
        version: u32,
        offset: u32,
        kind: ipc::NavKind,
    ) -> Result<Vec<ipc::NavTarget>, IpcError> {
        let handle = self.doc(doc_id)?;
        if crate::http_lang::is_http(&handle) {
            return match kind {
                ipc::NavKind::Definition => self.http_definition(handle, version, offset).await,
                ipc::NavKind::TypeDefinition | ipc::NavKind::Implementation => Ok(Vec::new()),
            };
        }
        let (handle, servers) = self.insight(doc_id)?;
        let Some(uri) = handle.uri.clone().filter(|_| handle.lsp_language.is_some()) else {
            return Ok(Vec::new());
        };
        let token = servers.nav_token();
        let h = handle.clone();
        let pending = blocking(move || {
            let mut state = h.lock()?;
            check_version(&state, version)?;
            let Some(target) = servers
                .targets(&h, &mut state, offers_navigation(kind), false)
                .into_iter()
                .next()
            else {
                return Err(servers.unavailable(&h, "this navigation"));
            };
            let supervisor = target.supervisor;
            let params = GotoDefinitionParams {
                text_document_position_params: text_position(&uri, position(&state, offset)),
                work_done_progress_params: WorkDoneProgressParams::default(),
                partial_result_params: PartialResultParams::default(),
            };
            match kind {
                ipc::NavKind::Definition => start_navigation::<GotoDefinition>(&supervisor, params),
                ipc::NavKind::TypeDefinition => {
                    start_navigation::<GotoTypeDefinition>(&supervisor, params)
                }
                ipc::NavKind::Implementation => {
                    start_navigation::<GotoImplementation>(&supervisor, params)
                }
            }
        })
        .await?;
        let response = pending.wait(&token).await.map_err(lsp_error)?;
        let found = targets(response);
        let runtime = self.runtime()?;
        let open: Vec<(PathBuf, Arc<DocHandle>)> = self
            .open_docs()
            .into_iter()
            .map(|d| (d.path.clone(), d))
            .collect();
        blocking(move || {
            let mut result: Vec<ipc::NavTarget> = Vec::new();
            for (uri, range) in found {
                let Some(path) = uri_to_path(&uri) else {
                    continue;
                };
                let line = range.start.line;
                let preview = match open.iter().find(|(p, _)| *p == path) {
                    Some((_, doc)) => doc
                        .lock()
                        .ok()
                        .map(|state| line_text(state.doc.rope(), line))
                        .unwrap_or_default(),
                    None => ferrule_vfs::read_text(&path)
                        .map(|file| line_text(&Rope::from_str(&file.text), line))
                        .unwrap_or_default(),
                };
                let relative = runtime.project.relativize(&path);
                let target = ipc::NavTarget {
                    in_project: relative.is_some(),
                    path: relative.unwrap_or_else(|| path.to_string_lossy().into_owned()),
                    line,
                    column: range.start.character,
                    preview,
                };
                if !result.contains(&target) {
                    result.push(target);
                }
            }
            Ok(result)
        })
        .await
    }

    /// Diagnostics of an open document as offsets in its current text.
    pub async fn doc_diagnostics(&self, doc_id: DocId) -> Result<ipc::DocDiagnostics, IpcError> {
        let handle = self.doc(doc_id)?;
        if crate::http_lang::is_http(&handle) {
            return self.http_diagnostics(handle).await;
        }
        let (handle, servers) = self.insight(doc_id)?;
        blocking(move || {
            let diagnostics = servers.diagnostics_for(&handle.rel_path);
            let state = handle.lock()?;
            let mut items = diagnostic_spans(&state.doc, &diagnostics);
            if is_script(&handle.path) && !handle.read_only {
                items.extend(unused_import_spans(&state.doc, &handle.path, &items));
                items.sort_by_key(|d| (d.from, d.to));
            }
            Ok(ipc::DocDiagnostics {
                version: state.doc.version(),
                items,
            })
        })
        .await
    }

    /// Problems of every file, as last published by the servers (merged).
    pub async fn problems(&self) -> Result<Vec<ipc::FileProblems>, IpcError> {
        Ok(self.runtime()?.lsp.problems())
    }

    /// Status of the project's language servers.
    pub async fn language_servers(&self) -> Result<Vec<ipc::ServerStatus>, IpcError> {
        Ok(match self.runtime() {
            Ok(runtime) => runtime.lsp.statuses(),
            Err(_) => Vec::new(),
        })
    }

    /// Restarts the project's language servers (also after one gave up),
    /// checking again which ones the project needs.
    pub async fn restart_language_server(&self) -> Result<(), IpcError> {
        let servers = self.runtime()?.lsp.clone();
        servers.restart().await;
        Ok(())
    }
}

/// One line of text, trimmed, for previews.
fn line_text(rope: &Rope, line: u32) -> String {
    let line = line as usize;
    if line >= rope.len_lines() {
        return String::new();
    }
    let text: String = rope.line(line).chars().take(300).collect();
    text.trim().to_owned()
}

/// Unused imports found in-process with oxc (`docs/ARCHITECTURE.md`, 4.8),
/// shown faded right after an edit without waiting for the server. Imports
/// the server already marks as unnecessary are not repeated.
fn unused_import_spans(
    doc: &ferrule_buffer::Document,
    path: &std::path::Path,
    server: &[ipc::DiagnosticSpan],
) -> Vec<ipc::DiagnosticSpan> {
    ferrule_lang_js::unused_imports(&doc.text(), path)
        .into_iter()
        .filter_map(|unused| {
            let from = to_u32(doc.byte_to_utf16(unused.start));
            let to = to_u32(doc.byte_to_utf16(unused.end));
            let known = server
                .iter()
                .any(|d| d.unnecessary && d.from < to && from < d.to);
            if known {
                return None;
            }
            let message = match unused.names.as_slice() {
                [name] => format!("Unused import '{name}'"),
                names => format!("Unused imports: {}", names.join(", ")),
            };
            Some(ipc::DiagnosticSpan {
                from,
                to,
                severity: ipc::Severity::Hint,
                message,
                source: Some("oxc".into()),
                code: None,
                unnecessary: true,
                deprecated: false,
            })
        })
        .collect()
}
