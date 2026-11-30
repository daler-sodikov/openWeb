//! A plain-text rendering of a parsed file: what the example binary prints and
//! what the golden tests compare against.

use std::fmt::Write as _;

use crate::model::{BodyPart, HttpFile, Severity};

/// Renders `file`, one fact per line, in a stable order.
pub fn dump(file: &HttpFile) -> String {
    let mut out = String::new();
    for variable in &file.variables {
        let _ = writeln!(
            out,
            "variable @{} = {} [line {}]",
            variable.name, variable.value, variable.line
        );
    }
    for (index, request) in file.requests.iter().enumerate() {
        let _ = writeln!(
            out,
            "request {} [lines {}-{}]",
            index + 1,
            request.first_line,
            request.last_line
        );
        if let Some(name) = &request.name {
            let _ = writeln!(out, "  name: {name}");
        }
        if let Some(title) = &request.title {
            let _ = writeln!(out, "  title: {title}");
        }
        for directive in &request.directives {
            let value = directive
                .value
                .as_deref()
                .map(|value| format!(" {value}"))
                .unwrap_or_default();
            let _ = writeln!(
                out,
                "  directive: @{}{value} [line {}]",
                directive.name, directive.line
            );
        }
        let version = request
            .version
            .as_deref()
            .map(|version| format!(" {version}"))
            .unwrap_or_default();
        let _ = writeln!(
            out,
            "  request: {} {}{version} [line {}]",
            request.method, request.url, request.line
        );
        for header in &request.headers {
            let _ = writeln!(
                out,
                "  header: {}: {} [line {}]",
                header.name, header.value, header.line
            );
        }
        for part in &request.body {
            match part {
                BodyPart::Text { text, line } => {
                    let _ = writeln!(out, "  body text [line {line}]: {text:?}");
                }
                BodyPart::File {
                    path,
                    substitute,
                    line,
                } => {
                    let _ = writeln!(
                        out,
                        "  body file [line {line}]: {path} substitute={substitute}"
                    );
                }
            }
        }
    }
    for diagnostic in &file.diagnostics {
        let kind = match diagnostic.severity {
            Severity::Error => "error",
            Severity::Warning => "warning",
        };
        let _ = writeln!(
            out,
            "diagnostic {kind} line {}: {}",
            diagnostic.line, diagnostic.message
        );
    }
    out
}
