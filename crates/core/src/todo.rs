//! The TODO view's data: markers in comments, from the project index (the
//! whole project) or from the open documents' current text. Patterns, case
//! sensitivity and the default scope come from the settings (`todo.*`, user
//! or project file).

use std::path::Path;
use std::sync::Arc;

use ferrule_indexer::{TodoConfig, TodoItem, TodoMatcher, find_todos};
use ferrule_ipc::{self as ipc, IpcError, IpcErrorKind};
use ferrule_settings::TodoScope;

use crate::events::SessionEvent;
use crate::session::{Session, blocking};

/// Files per page when the request does not say.
const DEFAULT_PAGE: u32 = 50;

/// The matcher for the settings, and the scope they ask for. A settings
/// file that cannot be read gives the defaults.
pub(crate) fn matcher_from_settings(
    settings_file: &Path,
    project_root: Option<&Path>,
) -> (Arc<TodoMatcher>, TodoScope) {
    let resolved = crate::settings::read_settings(settings_file, project_root);
    crate::settings::warn_file_problems(&resolved, "the TODO view");
    let settings = resolved.todo();
    let defaults = TodoConfig::default();
    let config = TodoConfig {
        patterns: settings.patterns.unwrap_or(defaults.patterns),
        case_sensitive: settings.case_sensitive,
    };
    (Arc::new(TodoMatcher::new(&config)), settings.scope)
}

fn item_to_ipc(item: &TodoItem) -> ipc::TodoItem {
    ipc::TodoItem {
        line: item.line,
        column: item.column,
        tag: item.tag.clone(),
        text: item.text.clone(),
        pattern: item.pattern,
    }
}

fn scope_to_ipc(scope: TodoScope) -> ipc::TodoScope {
    match scope {
        TodoScope::Project => ipc::TodoScope::Project,
        TodoScope::OpenFiles => ipc::TodoScope::OpenFiles,
        TodoScope::CurrentFile => ipc::TodoScope::CurrentFile,
    }
}

fn scope_from_ipc(scope: ipc::TodoScope) -> TodoScope {
    match scope {
        ipc::TodoScope::Project => TodoScope::Project,
        ipc::TodoScope::OpenFiles => TodoScope::OpenFiles,
        ipc::TodoScope::CurrentFile => TodoScope::CurrentFile,
    }
}

/// One page of `files` (path, items), counting whole files.
fn page(
    scope: TodoScope,
    files: impl Iterator<Item = (String, Vec<ipc::TodoItem>)>,
    query: &ipc::TodoQuery,
    invalid_patterns: Vec<String>,
    indexing: bool,
) -> ipc::TodoPage {
    let limit = if query.limit == 0 {
        DEFAULT_PAGE
    } else {
        query.limit
    } as usize;
    let offset = query.offset as usize;
    let mut total_files = 0usize;
    let mut total_items = 0usize;
    let mut out = Vec::new();
    for (path, items) in files {
        total_items += items.len();
        if total_files >= offset && out.len() < limit {
            out.push(ipc::TodoFile { path, items });
        }
        total_files += 1;
    }
    let end = offset + out.len();
    ipc::TodoPage {
        scope: scope_to_ipc(scope),
        next_offset: (end < total_files).then(|| u32::try_from(end).unwrap_or(u32::MAX)),
        files: out,
        total_files: u32::try_from(total_files).unwrap_or(u32::MAX),
        total_items: u32::try_from(total_items).unwrap_or(u32::MAX),
        invalid_patterns,
        indexing,
    }
}

impl Session {
    /// The markers of the project, the open documents or the current
    /// document, grouped by file in path order, one page at a time. The
    /// project scope reads the index (disk); the other two read the open
    /// documents' text, so unsaved comments count.
    pub async fn todo_list(&self, query: ipc::TodoQuery) -> Result<ipc::TodoPage, IpcError> {
        let runtime = self.runtime()?;
        let registry = self.registry.clone();
        let (matcher, default_scope) =
            matcher_from_settings(&self.settings_file, Some(runtime.project.root()));
        let scope = query.scope.map_or(default_scope, scope_from_ipc);
        let invalid = matcher.invalid().to_vec();

        match scope {
            TodoScope::Project => {
                let sink = self.sink.clone();
                blocking(move || {
                    // Patterns changed since the index was built: find the
                    // markers again (the index is not readable meanwhile).
                    let stale = runtime
                        .index
                        .read()
                        .ok()
                        .and_then(|guard| {
                            guard
                                .as_ref()
                                .map(|index| index.todo_matcher().key() != matcher.key())
                        })
                        .unwrap_or(false);
                    if stale && let Ok(mut guard) = runtime.index.write() {
                        let cancel = runtime.cancel.clone();
                        if let Some(index) = guard.as_mut()
                            && index
                                .set_todo_matcher(&registry, matcher.clone(), &|| {
                                    cancel.is_cancelled()
                                })
                                .is_some()
                        {
                            runtime.save_cache(index);
                            sink.emit(SessionEvent::TodoChanged(ipc::TodoChanged {
                                paths: Vec::new(),
                            }));
                        }
                    }
                    let guard = runtime.index.read().map_err(|_| {
                        IpcError::new(IpcErrorKind::Internal, "index lock poisoned")
                    })?;
                    Ok(match guard.as_ref() {
                        Some(index) => page(
                            scope,
                            index.todos().map(|(path, items)| {
                                (path.to_owned(), items.iter().map(item_to_ipc).collect())
                            }),
                            &query,
                            invalid,
                            false,
                        ),
                        None => page(scope, std::iter::empty(), &query, invalid, true),
                    })
                })
                .await
            }
            TodoScope::OpenFiles | TodoScope::CurrentFile => {
                let docs = if scope == TodoScope::CurrentFile {
                    let id = query.doc_id.ok_or_else(|| {
                        IpcError::new(
                            IpcErrorKind::InvalidArgument,
                            "the current-file scope needs a document",
                        )
                    })?;
                    vec![self.doc(id)?]
                } else {
                    self.open_docs()
                };
                blocking(move || {
                    let mut files: Vec<(String, Vec<ipc::TodoItem>)> = Vec::new();
                    for doc in docs {
                        if doc.read_only {
                            continue;
                        }
                        let text = doc.lock()?.doc.text();
                        let items = find_todos(&registry, &doc.path, &text, &matcher);
                        if !items.is_empty() {
                            files.push((
                                doc.rel_path.clone(),
                                items.iter().map(item_to_ipc).collect(),
                            ));
                        }
                    }
                    files.sort_by(|a, b| a.0.cmp(&b.0));
                    Ok(page(scope, files.into_iter(), &query, invalid, false))
                })
                .await
            }
        }
    }
}
