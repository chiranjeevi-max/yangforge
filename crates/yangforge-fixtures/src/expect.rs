//! The hand-written expectation paired with every corpus case.
//!
//! A valid case names its module. An invalid case names the diagnostic class
//! and the exact 1-based line and column of the first error. Every case names
//! the RFC 7950 clause it exercises. The verifier compares both directions:
//! a valid case that fails is an error, and an invalid case that parses or
//! fails differently is an error.

use crate::FixtureError;
use serde::{Deserialize, Serialize};
use std::path::Path;
use yangforge_core::DiagCode;

/// Format identifier written into every expectation.
pub const FORMAT: &str = "yangforge.yang-expect/1";

/// One corpus expectation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Expectation {
    /// Format identifier.
    pub format: String,
    /// Case path relative to the corpus root, such as `valid/minimal.yang`.
    pub case: String,
    /// `valid` or `invalid`.
    pub kind: String,
    /// Parsed module name for a valid case.
    pub module: Option<String>,
    /// Diagnostic class for an invalid case.
    pub class: Option<String>,
    /// 1-based line of the first error.
    pub line: Option<u32>,
    /// 1-based column of the first error.
    pub column: Option<u32>,
    /// RFC 7950 clause the case exercises.
    pub clause: String,
    /// What the case is testing.
    pub note: String,
}

impl Expectation {
    /// Reads an expectation from disk.
    pub fn load(path: &Path) -> Result<Self, FixtureError> {
        crate::read_json(path)
    }

    /// Checks the record's shape against the case it is paired with.
    pub fn validate(&self, expected_case: &str, expected_kind: &str) -> Result<(), FixtureError> {
        if self.format != FORMAT {
            return Err(FixtureError::Invalid(format!(
                "{}: expected format {FORMAT}, found {}",
                self.case, self.format
            )));
        }
        if self.case != expected_case {
            return Err(FixtureError::Invalid(format!(
                "expectation for {expected_case} names case {}",
                self.case
            )));
        }
        if self.kind != expected_kind {
            return Err(FixtureError::Invalid(format!(
                "{}: expected kind {expected_kind}, found {}",
                self.case, self.kind
            )));
        }
        if self.clause.trim().is_empty() {
            return Err(FixtureError::Invalid(format!(
                "{}: clause must not be empty",
                self.case
            )));
        }
        if self.note.trim().is_empty() {
            return Err(FixtureError::Invalid(format!(
                "{}: note must not be empty",
                self.case
            )));
        }
        match expected_kind {
            "valid" => {
                if self.module.as_deref().unwrap_or("").is_empty() {
                    return Err(FixtureError::Invalid(format!(
                        "{}: a valid case must name its module",
                        self.case
                    )));
                }
                if self.class.is_some() || self.line.is_some() || self.column.is_some() {
                    return Err(FixtureError::Invalid(format!(
                        "{}: a valid case must not name a diagnostic",
                        self.case
                    )));
                }
            }
            "invalid" => {
                let Some(class) = self.class.as_deref() else {
                    return Err(FixtureError::Invalid(format!(
                        "{}: an invalid case must name a diagnostic class",
                        self.case
                    )));
                };
                if DiagCode::from_name(class).is_none() {
                    return Err(FixtureError::Invalid(format!(
                        "{}: unknown diagnostic class {class}",
                        self.case
                    )));
                }
                if !matches!(self.line, Some(line) if line > 0) {
                    return Err(FixtureError::Invalid(format!(
                        "{}: an invalid case needs a 1-based line",
                        self.case
                    )));
                }
                if !matches!(self.column, Some(column) if column > 0) {
                    return Err(FixtureError::Invalid(format!(
                        "{}: an invalid case needs a 1-based column",
                        self.case
                    )));
                }
            }
            other => {
                return Err(FixtureError::Invalid(format!(
                    "{}: unknown kind {other}",
                    self.case
                )));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{Expectation, FORMAT};

    fn valid() -> Expectation {
        Expectation {
            format: FORMAT.to_string(),
            case: "valid/minimal.yang".to_string(),
            kind: "valid".to_string(),
            module: Some("minimal".to_string()),
            class: None,
            line: None,
            column: None,
            clause: "RFC 7950 section 7.1".to_string(),
            note: "minimal module".to_string(),
        }
    }

    #[test]
    fn a_valid_expectation_accepts_its_case() {
        assert!(valid().validate("valid/minimal.yang", "valid").is_ok());
    }

    #[test]
    fn a_valid_expectation_rejects_a_diagnostic() {
        let mut expectation = valid();
        expectation.class = Some("unknown_keyword".to_string());
        assert!(expectation.validate("valid/minimal.yang", "valid").is_err());
    }

    #[test]
    fn an_invalid_expectation_requires_a_known_class() {
        let mut expectation = valid();
        expectation.kind = "invalid".to_string();
        expectation.module = None;
        expectation.class = Some("not_a_class".to_string());
        expectation.line = Some(1);
        expectation.column = Some(1);
        assert!(
            expectation
                .validate("valid/minimal.yang", "invalid")
                .is_err()
        );
    }
}
