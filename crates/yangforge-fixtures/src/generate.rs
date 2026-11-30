//! Writes the generated fixtures and checks that committed bytes still match.

use crate::corpus::{CaseKind, Corpus, STRESS_PATH, stress_bytes};
use crate::{FixtureError, read, write};
use std::path::Path;

/// Counts reported by a generate or check run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Summary {
    /// Valid hand-written cases.
    pub valid: usize,
    /// Invalid hand-written cases.
    pub invalid: usize,
    /// Vendored modules.
    pub real: usize,
    /// Generated files.
    pub generated: usize,
}

/// Writes `corpus.json` and the stress module under `root`.
pub fn generate(root: &Path) -> Result<Summary, FixtureError> {
    let corpus = Corpus::load(&root.join("yang"))?;
    let index = corpus.index_bytes()?;
    write(&root.join("corpus.json"), &index)?;
    write(&root.join(STRESS_PATH), &stress_bytes())?;
    Ok(summary(&corpus))
}

/// Compares the generated files under `root` with the bytes they should hold.
pub fn check(root: &Path) -> Result<Summary, FixtureError> {
    let corpus = Corpus::load(&root.join("yang"))?;
    let index = corpus.index_bytes()?;
    let mut problems = Vec::new();
    compare(&root.join("corpus.json"), &index, &mut problems);
    compare(&root.join(STRESS_PATH), &stress_bytes(), &mut problems);
    if problems.is_empty() {
        Ok(summary(&corpus))
    } else {
        Err(FixtureError::Mismatch(problems.join("\n")))
    }
}

fn summary(corpus: &Corpus) -> Summary {
    let valid = corpus
        .cases
        .iter()
        .filter(|case| case.kind == CaseKind::Valid)
        .count();
    let invalid = corpus
        .cases
        .iter()
        .filter(|case| case.kind == CaseKind::Invalid)
        .count();
    Summary {
        valid,
        invalid,
        real: corpus.real.len(),
        generated: corpus.index.generated.len(),
    }
}

fn compare(path: &Path, expected: &[u8], problems: &mut Vec<String>) {
    match read(path) {
        Err(error) => problems.push(error.to_string()),
        Ok(actual) => {
            if actual == expected {
                return;
            }
            let at = actual
                .iter()
                .zip(expected)
                .position(|(left, right)| left != right)
                .unwrap_or_else(|| actual.len().min(expected.len()));
            problems.push(format!(
                "mismatch {} at byte {at} (found {} bytes, expected {})",
                path.display(),
                actual.len(),
                expected.len()
            ));
        }
    }
}
