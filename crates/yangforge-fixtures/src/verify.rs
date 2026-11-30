//! Verifies every corpus expectation against the parser.

use crate::FixtureError;
use crate::corpus::{CaseKind, Corpus};
use std::path::Path;
use yangforge_core::parse_module_bytes;

/// Counts reported by a successful verification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VerifySummary {
    /// Valid cases checked.
    pub valid: usize,
    /// Invalid cases checked.
    pub invalid: usize,
    /// Vendored modules checked.
    pub real: usize,
}

/// Parses every case and real module, comparing each failure with its
/// expectation.
pub fn verify(root: &Path) -> Result<VerifySummary, FixtureError> {
    let corpus = Corpus::load(root)?;
    let mut failures: Vec<String> = Vec::new();
    let mut valid = 0usize;
    let mut invalid = 0usize;
    for case in &corpus.cases {
        let source = case.path.display().to_string();
        let report = parse_module_bytes(&source, &case.bytes);
        match case.kind {
            CaseKind::Valid => {
                valid = valid.saturating_add(1);
                match report.module() {
                    Some(module) => {
                        let expected = case.expect.module.as_deref().unwrap_or("");
                        if module.name != expected {
                            failures.push(format!(
                                "{}: expected module `{expected}`, parsed `{}`",
                                case.path.display(),
                                module.name
                            ));
                        }
                    }
                    None => {
                        let first = report
                            .diagnostics()
                            .iter()
                            .find(|diagnostic| diagnostic.is_error())
                            .map_or_else(|| "no error diagnostic".to_string(), ToString::to_string);
                        failures.push(format!(
                            "{}: expected a valid module, found {first}",
                            case.path.display()
                        ));
                    }
                }
            }
            CaseKind::Invalid => {
                invalid = invalid.saturating_add(1);
                if report.module().is_some() {
                    failures.push(format!(
                        "{}: expected a diagnostic, but the module parsed",
                        case.path.display()
                    ));
                    continue;
                }
                let first = report
                    .diagnostics()
                    .iter()
                    .find(|diagnostic| diagnostic.is_error());
                let Some(first) = first else {
                    failures.push(format!(
                        "{}: rejected without an error diagnostic",
                        case.path.display()
                    ));
                    continue;
                };
                let expected_class = case.expect.class.as_deref().unwrap_or("");
                let expected_line = case.expect.line.unwrap_or(0);
                let expected_column = case.expect.column.unwrap_or(0);
                if first.code.as_str() != expected_class
                    || first.span.line != expected_line
                    || first.span.column != expected_column
                {
                    failures.push(format!(
                        "{}: expected {expected_class} at {}:{}, found {} at {}:{}",
                        case.path.display(),
                        expected_line,
                        expected_column,
                        first.code,
                        first.span.line,
                        first.span.column
                    ));
                }
            }
        }
    }
    for module in &corpus.real {
        let report = parse_module_bytes(&module.path.display().to_string(), &module.bytes);
        if !report.is_ok() {
            let first = report
                .diagnostics()
                .first()
                .map_or_else(|| "no diagnostic".to_string(), ToString::to_string);
            failures.push(format!(
                "{}: vendored module does not parse: {first}",
                module.path.display()
            ));
        }
    }
    if failures.is_empty() {
        Ok(VerifySummary {
            valid,
            invalid,
            real: corpus.real.len(),
        })
    } else {
        Err(FixtureError::Invalid(failures.join("\n")))
    }
}
