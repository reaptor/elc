//! Diagnostics with Elm-style terminal rendering and JSON output for the browser overlay.
use crate::span::{LineIndex, Span};
use serde_json::{json, Value};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Severity {
    Error,
    Warning,
}

#[derive(Clone, Debug)]
pub struct Diagnostic {
    pub severity: Severity,
    pub code: &'static str,
    pub title: String,
    pub message: String,
    pub hint: Option<String>,
    /// Text shown after the source snippet.
    pub detail: Option<String>,
    pub span: Span,
    /// Index of the file in the project (u32::MAX = project-level diagnostic).
    pub file: u32,
}

impl Diagnostic {
    pub fn error(code: &'static str, title: &str, span: Span, message: impl Into<String>) -> Diagnostic {
        Diagnostic {
            severity: Severity::Error,
            code,
            title: title.to_string(),
            message: message.into(),
            hint: None,
            detail: None,
            span,
            file: 0,
        }
    }
    pub fn hint(mut self, h: impl Into<String>) -> Diagnostic {
        self.hint = Some(h.into());
        self
    }
    pub fn detail(mut self, d: impl Into<String>) -> Diagnostic {
        self.detail = Some(d.into());
        self
    }
    pub fn in_file(mut self, file: u32) -> Diagnostic {
        self.file = file;
        self
    }
}

pub struct SourceFile<'a> {
    pub path: &'a str,
    pub text: &'a str,
    pub index: &'a LineIndex,
}

fn color(on: bool, code: &str, s: &str) -> String {
    if on {
        format!("\x1b[{}m{}\x1b[0m", code, s)
    } else {
        s.to_string()
    }
}

/// Render the snippet (line number gutter, source line, caret underline).
pub fn snippet(src: &SourceFile, span: Span, use_color: bool) -> String {
    let (l0, c0) = src.index.line_col(src.text, span.lo);
    let hi = span.hi.max(span.lo);
    let (l1, _) = src.index.line_col(src.text, hi);
    let last = l1.min(l0 + 4);
    let width = last.to_string().len().max(2);
    let mut out = String::new();
    for ln in l0..=last {
        let start = src.index.line_start(ln - 1) as usize;
        let end = if ln < src.index.line_count() { src.index.line_start(ln) as usize } else { src.text.len() };
        let line = src.text[start..end].trim_end_matches(['\n', '\r']);
        out.push_str(&format!("{:>w$} | {}\n", ln, line, w = width));
        if ln == l0 {
            // caret underline on the first line only
            let len_chars = if l1 == l0 {
                src.text[span.lo as usize..(hi as usize).min(src.text.len())].chars().count().max(1)
            } else {
                line.chars().count().saturating_sub(c0 - 1).max(1)
            };
            let pad = " ".repeat(width + 3 + c0 - 1);
            out.push_str(&format!("{}{}\n", pad, color(use_color, "31;1", &"^".repeat(len_chars))));
        }
    }
    out
}

pub fn render_terminal(d: &Diagnostic, src: Option<&SourceFile>, use_color: bool) -> String {
    let kind = match d.severity {
        Severity::Error => "31;1",
        Severity::Warning => "33;1",
    };
    let loc = match src {
        Some(s) => {
            let (l, c) = s.index.line_col(s.text, d.span.lo);
            format!("{}:{}:{}", s.path, l, c)
        }
        None => String::new(),
    };
    let title = d.title.to_uppercase();
    let dashes = 76usize.saturating_sub(title.len() + loc.len() + 4).max(3);
    let mut out = format!(
        "{}\n",
        color(use_color, kind, &format!("-- {} {} {}", title, "-".repeat(dashes), loc))
    );
    out.push('\n');
    out.push_str(&d.message);
    out.push_str("\n\n");
    if let Some(s) = src {
        out.push_str(&snippet(s, d.span, use_color));
        out.push('\n');
    }
    if let Some(t) = &d.detail {
        out.push_str(t);
        out.push_str("\n\n");
    }
    if let Some(h) = &d.hint {
        out.push_str(&format!("{} {}\n\n", color(use_color, "36;1", "Hint:"), h));
    }
    out
}

/// A diagnostic resolved against its source: what tools (the browser overlay, an editor, a CLI) show.
#[derive(Clone, Debug)]
pub struct DiagView {
    /// Path as shown to the user (relative to the project root); empty for project-level problems.
    pub file: String,
    /// 1-based; 0 when there is no source position.
    pub line: usize,
    pub col: usize,
    pub end_line: usize,
    pub end_col: usize,
    pub code: String,
    pub severity: Severity,
    /// Upper-case heading, e.g. `TYPE MISMATCH`.
    pub title: String,
    pub message: String,
    /// The whole Elm-style report without colors.
    pub rendered: String,
    /// `rendered` without its heading line.
    pub body: String,
}

impl DiagView {
    /// A problem that is not at a source position (the project file, a tool running before the build).
    pub fn project(code: &str, title: &str, file: &str, message: &str) -> DiagView {
        DiagView {
            file: file.to_string(),
            line: 0,
            col: 0,
            end_line: 0,
            end_col: 0,
            code: code.to_string(),
            severity: Severity::Error,
            title: title.to_uppercase(),
            message: message.to_string(),
            rendered: message.to_string(),
            body: message.to_string(),
        }
    }

    pub fn to_json(&self) -> Value {
        json!({
            "file": self.file,
            "line": self.line,
            "col": self.col,
            "endLine": self.end_line,
            "endCol": self.end_col,
            "code": self.code,
            "severity": if self.severity == Severity::Error { "error" } else { "warning" },
            "title": self.title,
            "message": self.message,
            "rendered": self.rendered,
            "body": self.body,
        })
    }
}

pub fn view(d: &Diagnostic, src: Option<&SourceFile>) -> DiagView {
    let (line, col, end_line, end_col, file) = match src {
        Some(s) => {
            let (l, c) = s.index.line_col(s.text, d.span.lo);
            let (l2, c2) = s.index.line_col(s.text, d.span.hi);
            (l, c, l2, c2, s.path.to_string())
        }
        None => (0, 0, 0, 0, String::new()),
    };
    let rendered = render_terminal(d, src, false);
    let body = rendered.splitn(3, '\n').nth(2).unwrap_or("").trim_end().to_string();
    DiagView { file, line, col, end_line, end_col, code: d.code.to_string(), severity: d.severity, title: d.title.to_uppercase(), message: d.message.clone(), rendered, body }
}

pub fn to_json(d: &Diagnostic, src: Option<&SourceFile>) -> Value {
    view(d, src).to_json()
}
