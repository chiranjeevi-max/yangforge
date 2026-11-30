//! Writes the generated fixtures and checks that committed bytes still match.

use crate::bindings;
use crate::corpus::{CaseKind, Corpus, STRESS_PATH, stress_bytes};
use crate::golden;
use crate::snapshots;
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
    /// Binding manifests.
    pub bindings: usize,
    /// Config_db snapshots and diff pairs.
    pub snapshots: usize,
    /// Golden reports and plans.
    pub goldens: usize,
}

/// Writes `corpus.json`, the stress module, bindings, snapshots, and goldens.
pub fn generate(root: &Path) -> Result<Summary, FixtureError> {
    let corpus = Corpus::load(&root.join("yang"))?;
    let index = corpus.index_bytes()?;
    write(&root.join("corpus.json"), &index)?;
    write(&root.join(STRESS_PATH), &stress_bytes())?;
    let bindings_written = bindings::generate(root)?;
    let snapshots_written = snapshots::generate(root)?;
    let goldens_written = golden::generate(root)?;
    Ok(Summary {
        valid: corpus
            .cases
            .iter()
            .filter(|case| case.kind == CaseKind::Valid)
            .count(),
        invalid: corpus
            .cases
            .iter()
            .filter(|case| case.kind == CaseKind::Invalid)
            .count(),
        real: corpus.real.len(),
        generated: corpus.index.generated.len(),
        bindings: bindings_written,
        snapshots: snapshots_written,
        goldens: goldens_written,
    })
}

/// Compares every generated file under `root` with the bytes it should hold.
pub fn check(root: &Path) -> Result<Summary, FixtureError> {
    let corpus = Corpus::load(&root.join("yang"))?;
    let index = corpus.index_bytes()?;
    let mut problems = Vec::new();
    compare(&root.join("corpus.json"), &index, &mut problems);
    compare(&root.join(STRESS_PATH), &stress_bytes(), &mut problems);
    let bindings_checked = bindings::check(root)
        .map_err(|error| FixtureError::Mismatch(format!("bindings: {error}")))?;
    let snapshots_checked = snapshots::check(root)
        .map_err(|error| FixtureError::Mismatch(format!("snapshots: {error}")))?;
    let goldens_checked =
        golden::check(root).map_err(|error| FixtureError::Mismatch(format!("goldens: {error}")))?;
    if problems.is_empty() {
        Ok(Summary {
            valid: corpus
                .cases
                .iter()
                .filter(|case| case.kind == CaseKind::Valid)
                .count(),
            invalid: corpus
                .cases
                .iter()
                .filter(|case| case.kind == CaseKind::Invalid)
                .count(),
            real: corpus.real.len(),
            generated: corpus.index.generated.len(),
            bindings: bindings_checked,
            snapshots: snapshots_checked,
            goldens: goldens_checked,
        })
    } else {
        Err(FixtureError::Mismatch(problems.join("\n")))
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
