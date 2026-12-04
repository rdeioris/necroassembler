//! Source positions and diagnostics.

use std::fmt;

/// A position in a source file. Lines and columns are 1-based; `len` is in bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Span {
    pub file: u32,
    pub line: u32,
    pub col: u32,
    pub len: u32,
}

impl Span {
    /// The smallest span covering both `self` and `other` (same line only;
    /// otherwise `self` is returned unchanged).
    pub fn to(self, other: Span) -> Span {
        if self.file == other.file && self.line == other.line && other.col >= self.col {
            Span { len: (other.col + other.len).saturating_sub(self.col), ..self }
        } else {
            self
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    pub severity: Severity,
    pub span: Span,
    pub message: String,
    /// Where a macro or repeat block was expanded from, innermost first.
    pub expanded_from: Vec<Span>,
}

impl Diagnostic {
    pub fn error(span: Span, message: impl Into<String>) -> Self {
        Diagnostic { severity: Severity::Error, span, message: message.into(), expanded_from: Vec::new() }
    }

    pub fn warning(span: Span, message: impl Into<String>) -> Self {
        Diagnostic { severity: Severity::Warning, span, message: message.into(), expanded_from: Vec::new() }
    }

    /// Renders the diagnostic as `file:line:col: error: message`.
    pub fn render(&self, files: &[String]) -> String {
        let name = files.get(self.span.file as usize).map(String::as_str).unwrap_or("<input>");
        let kind = match self.severity {
            Severity::Error => "error",
            Severity::Warning => "warning",
        };
        let mut out = format!("{}:{}:{}: {}: {}", name, self.span.line, self.span.col, kind, self.message);
        for from in &self.expanded_from {
            let name = files.get(from.file as usize).map(String::as_str).unwrap_or("<input>");
            out.push_str(&format!("\n  expanded from {}:{}:{}", name, from.line, from.col));
        }
        out
    }
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}: {}", self.span.line, self.span.col, self.message)
    }
}

impl std::error::Error for Diagnostic {}

pub type Result<T, E = Diagnostic> = std::result::Result<T, E>;

/// Shorthand for `Err(Diagnostic::error(span, msg))`.
pub fn err<T>(span: Span, message: impl Into<String>) -> Result<T> {
    Err(Diagnostic::error(span, message))
}
