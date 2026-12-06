//! Inline and gutter editor diagnostics (`EditorDiagnostic`, `DiagnosticSeverity`).

use gpui::SharedString;
use std::ops::Range;

/// Severity level of an [`EditorDiagnostic`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DiagnosticSeverity {
    /// Compiler/validation error (highest priority).
    Error,
    /// Potential issue or deprecation warning.
    Warning,
    /// Informational message.
    Info,
    /// Subtle suggestion or style hint.
    Hint,
}

/// Diagnostic annotation attached to a UTF-8 byte `range` in the document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditorDiagnostic {
    /// UTF-8 byte span in the buffer.
    pub range: Range<usize>,
    /// Severity level controlling gutter dot and wavy underline color.
    pub severity: DiagnosticSeverity,
    /// Human-readable diagnostic message shown in hover tooltips.
    pub message: SharedString,
}

impl EditorDiagnostic {
    /// Construct a new [`EditorDiagnostic`].
    pub fn new(
        range: Range<usize>,
        severity: DiagnosticSeverity,
        message: impl Into<SharedString>,
    ) -> Self {
        Self {
            range,
            severity,
            message: message.into(),
        }
    }

    /// Convenience constructor for [`DiagnosticSeverity::Error`].
    pub fn error(range: Range<usize>, message: impl Into<SharedString>) -> Self {
        Self::new(range, DiagnosticSeverity::Error, message)
    }

    /// Convenience constructor for [`DiagnosticSeverity::Warning`].
    pub fn warning(range: Range<usize>, message: impl Into<SharedString>) -> Self {
        Self::new(range, DiagnosticSeverity::Warning, message)
    }

    /// Convenience constructor for [`DiagnosticSeverity::Info`].
    pub fn info(range: Range<usize>, message: impl Into<SharedString>) -> Self {
        Self::new(range, DiagnosticSeverity::Info, message)
    }

    /// Convenience constructor for [`DiagnosticSeverity::Hint`].
    pub fn hint(range: Range<usize>, message: impl Into<SharedString>) -> Self {
        Self::new(range, DiagnosticSeverity::Hint, message)
    }
}
