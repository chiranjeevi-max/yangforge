//! Diagnostic collection and the parse result.
//!
//! The collector caps retained diagnostics per module. Once the cap is reached
//! it sets `truncated`, keeps counting, and refuses to retain the excess, so
//! `total` stays the exact number of diagnostics the parser produced.

use crate::error::Diagnostic;
use crate::syntax::ast::Module;
use std::error::Error;
use std::fmt;

/// Diagnostics for one module, with the cap that applied.
#[derive(Debug, Clone)]
pub struct Diagnostics {
    items: Vec<Diagnostic>,
    total: u64,
    truncated: bool,
    limit: usize,
}

impl Diagnostics {
    /// Creates a collector that retains at most `limit` diagnostics.
    pub fn new(limit: usize) -> Self {
        Self {
            items: Vec::new(),
            total: 0,
            truncated: false,
            limit,
        }
    }

    /// Records a diagnostic. Returns false when the cap has been reached.
    ///
    /// Reaching the cap marks the collector truncated; further pushes are
    /// counted but not retained.
    pub fn push(&mut self, diagnostic: Diagnostic) -> bool {
        self.total = self.total.saturating_add(1);
        if self.items.len() >= self.limit {
            self.truncated = true;
            return false;
        }
        self.items.push(diagnostic);
        if self.items.len() >= self.limit {
            self.truncated = true;
        }
        true
    }

    /// Whether the retained list is at its cap.
    pub fn is_full(&self) -> bool {
        self.items.len() >= self.limit
    }

    /// Whether any retained diagnostic rejects the module.
    pub fn has_errors(&self) -> bool {
        self.items.iter().any(Diagnostic::is_error)
    }

    /// Retained diagnostics in emission order.
    pub fn items(&self) -> &[Diagnostic] {
        &self.items
    }

    /// Consumes the collector and returns the retained diagnostics.
    pub fn into_items(self) -> Vec<Diagnostic> {
        self.items
    }

    /// Number of diagnostics seen, including any not retained.
    pub fn total(&self) -> u64 {
        self.total
    }

    /// Whether the cap was reached; later diagnostics would not be retained.
    pub fn truncated(&self) -> bool {
        self.truncated
    }

    /// Number of retained diagnostics.
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Whether no diagnostic was retained.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// The first retained error.
    pub fn first_error(&self) -> Option<&Diagnostic> {
        self.items.iter().find(|diagnostic| diagnostic.is_error())
    }
}

/// The result of parsing one module.
#[derive(Debug, Clone)]
pub struct ParseReport {
    module: Option<Module>,
    diagnostics: Diagnostics,
}

impl ParseReport {
    pub(crate) fn new(module: Option<Module>, diagnostics: Diagnostics) -> Self {
        Self {
            module,
            diagnostics,
        }
    }

    /// The module when no error diagnostic was produced.
    pub fn module(&self) -> Option<&Module> {
        self.module.as_ref()
    }

    /// Retained diagnostics in emission order.
    pub fn diagnostics(&self) -> &[Diagnostic] {
        self.diagnostics.items()
    }

    /// The collector, including its total and truncation state.
    pub fn diagnostics_report(&self) -> &Diagnostics {
        &self.diagnostics
    }

    /// Whether the module parsed without an error.
    pub fn is_ok(&self) -> bool {
        self.module.is_some()
    }

    /// Consumes the report, returning the module or every diagnostic.
    pub fn into_result(self) -> Result<Module, ParseFailure> {
        match self.module {
            Some(module) => Ok(module),
            None => Err(ParseFailure {
                diagnostics: self.diagnostics,
            }),
        }
    }
}

/// A rejected module and the diagnostics that rejected it.
#[derive(Debug, Clone)]
pub struct ParseFailure {
    diagnostics: Diagnostics,
}

impl ParseFailure {
    /// Retained diagnostics in emission order.
    pub fn diagnostics(&self) -> &[Diagnostic] {
        self.diagnostics.items()
    }

    /// The first error diagnostic.
    pub fn first_error(&self) -> Option<&Diagnostic> {
        self.diagnostics.first_error()
    }

    /// Number of diagnostics seen, including any not retained.
    pub fn total(&self) -> u64 {
        self.diagnostics.total()
    }

    /// Whether the cap was reached; later diagnostics would not be retained.
    pub fn truncated(&self) -> bool {
        self.diagnostics.truncated()
    }
}

impl fmt::Display for ParseFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.diagnostics.first_error() {
            Some(diagnostic) => write!(formatter, "{diagnostic}"),
            None => formatter.write_str("module rejected without a retained error"),
        }
    }
}

impl Error for ParseFailure {}

#[cfg(test)]
mod tests {
    use super::Diagnostics;
    use crate::error::{DiagCode, Diagnostic};
    use crate::span::Span;

    fn diagnostic() -> Diagnostic {
        Diagnostic::error(
            DiagCode::UnknownKeyword,
            "m.yang",
            Span::new(0, 1, 1, 1),
            "unknown keyword",
        )
    }

    #[test]
    fn the_cap_sets_truncated_and_keeps_counting() {
        let mut diagnostics = Diagnostics::new(2);
        assert!(diagnostics.push(diagnostic()));
        assert!(diagnostics.push(diagnostic()));
        assert!(diagnostics.is_full());
        assert!(!diagnostics.push(diagnostic()));
        assert_eq!(diagnostics.len(), 2);
        assert_eq!(diagnostics.total(), 3);
        assert!(diagnostics.truncated());
    }

    #[test]
    fn an_empty_collector_has_no_errors() {
        let diagnostics = Diagnostics::new(10);
        assert!(diagnostics.is_empty());
        assert!(!diagnostics.has_errors());
        assert_eq!(diagnostics.first_error(), None);
    }
}
