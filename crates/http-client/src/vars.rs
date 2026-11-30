//! `{{variable}}` substitution.

use std::collections::BTreeMap;
use std::fmt;

use crate::env::Environment;
use crate::model::{BodyPart, HttpFile, Request};

/// How deep a variable may refer to others before it counts as a cycle.
const MAX_DEPTH: usize = 16;

/// Supplies dynamic variables (`{{$uuid}}`, `{{$timestamp}}`, ...): the
/// caller owns the clock and the randomness. Returns `None` for a name it
/// does not know.
pub type DynamicVariables = Box<dyn Fn(&str) -> Option<String> + Send + Sync>;

/// The text of `{{name}}` references replaced, and the names that were not found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Expanded {
    /// The text; an unresolved `{{name}}` is left as written.
    pub text: String,
    /// Names that could not be resolved, in order of appearance (repeats kept).
    pub unresolved: Vec<String>,
}

/// Replaces every `{{name}}` in `text` with what `lookup` says. A `{{` without
/// a closing `}}` is left alone.
pub fn expand(text: &str, lookup: &dyn Fn(&str) -> Option<String>) -> Expanded {
    let mut out = String::with_capacity(text.len());
    let mut unresolved = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("{{") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let Some(end) = after.find("}}") else {
            out.push_str(&rest[start..]);
            rest = "";
            break;
        };
        let name = after[..end].trim();
        match lookup(name) {
            Some(value) => out.push_str(&value),
            None => {
                out.push_str(&rest[start..start + 2 + end + 2]);
                unresolved.push(name.to_owned());
            }
        }
        rest = &after[end + 2..];
    }
    out.push_str(rest);
    Expanded {
        text: out,
        unresolved,
    }
}

/// The variables a request sees: the environment, then the file's own on top
/// (the file is more specific, so it wins).
#[derive(Default)]
pub struct Scope {
    values: BTreeMap<String, String>,
    dynamic: Option<DynamicVariables>,
}

// Values may be secrets (the private environment file): only names are shown.
impl fmt::Debug for Scope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Scope")
            .field("names", &self.values.keys().collect::<Vec<_>>())
            .field("dynamic", &self.dynamic.is_some())
            .finish()
    }
}

impl Scope {
    /// An empty scope.
    pub fn new() -> Self {
        Self::default()
    }

    /// The scope of `request`: `environment` first, then the file variables
    /// defined before the request, a later definition replacing an earlier one.
    pub fn for_request(
        file: &HttpFile,
        request: &Request,
        environment: Option<&Environment>,
    ) -> Self {
        let mut scope = Self::new();
        if let Some(environment) = environment {
            scope.add_environment(environment);
        }
        for variable in file.variables_for(request) {
            scope.set(&variable.name, &variable.value);
        }
        scope
    }

    /// Adds the variables of an environment, replacing those with the same name.
    pub fn add_environment(&mut self, environment: &Environment) {
        for (name, value) in environment.variables() {
            self.values.insert(name.clone(), value.clone());
        }
    }

    /// Defines one variable (its value may use other variables).
    pub fn set(&mut self, name: &str, value: &str) {
        self.values.insert(name.to_owned(), value.to_owned());
    }

    /// Sets the source of `{{$name}}` variables.
    #[must_use]
    pub fn with_dynamic(mut self, dynamic: DynamicVariables) -> Self {
        self.dynamic = Some(dynamic);
        self
    }

    /// The value of `name` with its own references replaced, or `None` if it
    /// is not defined, refers to something that is not, or is part of a cycle.
    pub fn get(&self, name: &str) -> Option<String> {
        self.lookup(name, 0)
    }

    fn lookup(&self, name: &str, depth: usize) -> Option<String> {
        if depth >= MAX_DEPTH {
            return None;
        }
        if name.starts_with('$') {
            return self.dynamic.as_ref().and_then(|dynamic| dynamic(name));
        }
        let raw = self.values.get(name)?;
        let expanded = expand(raw, &|inner| self.lookup(inner, depth + 1));
        expanded.unresolved.is_empty().then_some(expanded.text)
    }

    /// Replaces the references in `text` (also what a `<@` file contains).
    pub fn expand(&self, text: &str) -> Expanded {
        expand(text, &|name| self.get(name))
    }
}

/// A reference that could not be resolved, with the line it is on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unresolved {
    /// The variable's name.
    pub name: String,
    /// One-based line of the request line, the header or the body text.
    pub line: u32,
}

/// A body piece with its variables replaced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResolvedBodyPart {
    /// Text.
    Text(String),
    /// A file to read; with `substitute` the caller runs [`Scope::expand`]
    /// on its content.
    File {
        /// The path, variables replaced.
        path: String,
        /// `<@`: replace variables in the content.
        substitute: bool,
    },
}

/// A request ready to send.
#[derive(Clone, PartialEq, Eq)]
pub struct ResolvedRequest {
    /// The method.
    pub method: String,
    /// The URL.
    pub url: String,
    /// `HTTP/1.1` and the like, if given.
    pub version: Option<String>,
    /// Header name and value pairs, in order.
    pub headers: Vec<(String, String)>,
    /// The body pieces, in order.
    pub body: Vec<ResolvedBodyPart>,
    /// Everything that could not be resolved. A caller that sends the request
    /// must refuse (or ask) when this is not empty.
    pub unresolved: Vec<Unresolved>,
}

// Headers, the URL and the body may hold secrets from the private environment
// file: `Debug` shows the method and sizes only.
impl fmt::Debug for ResolvedRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ResolvedRequest")
            .field("method", &self.method)
            .field("headers", &self.headers.len())
            .field("body_parts", &self.body.len())
            .field("unresolved", &self.unresolved)
            .finish_non_exhaustive()
    }
}

impl Request {
    /// Replaces the variables of this request.
    pub fn resolve(&self, scope: &Scope) -> ResolvedRequest {
        let mut unresolved = Vec::new();
        let mut run = |text: &str, line: u32| {
            let expanded = scope.expand(text);
            unresolved.extend(
                expanded
                    .unresolved
                    .into_iter()
                    .map(|name| Unresolved { name, line }),
            );
            expanded.text
        };
        let url = run(&self.url, self.line);
        let headers = self
            .headers
            .iter()
            .map(|header| (header.name.clone(), run(&header.value, header.line)))
            .collect();
        let body = self
            .body
            .iter()
            .map(|part| match part {
                BodyPart::Text { text, line } => ResolvedBodyPart::Text(run(text, *line)),
                BodyPart::File {
                    path,
                    substitute,
                    line,
                } => ResolvedBodyPart::File {
                    path: run(path, *line),
                    substitute: *substitute,
                },
            })
            .collect();
        ResolvedRequest {
            method: self.method.clone(),
            url,
            version: self.version.clone(),
            headers,
            body,
            unresolved,
        }
    }
}
