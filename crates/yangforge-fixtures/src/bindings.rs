//! Generated binding manifests.

use crate::bindings_dir;
use crate::{FixtureError, read, write};
use std::path::Path;
use yangforge_core::binding::{binding_json, builtin};

/// Writes the seven manifests and reports how many were written.
pub fn generate(root: &Path) -> Result<usize, FixtureError> {
    let bindings = builtin();
    for binding in &bindings {
        let text =
            binding_json(binding).map_err(|error| FixtureError::Invalid(error.to_string()))?;
        write(
            &bindings_dir(root).join(format!("{}.json", binding.table.to_ascii_lowercase())),
            text.as_bytes(),
        )?;
    }
    Ok(bindings.len())
}

/// Compares the committed manifests with the built-in ones.
pub fn check(root: &Path) -> Result<usize, FixtureError> {
    let bindings = builtin();
    let mut problems = Vec::new();
    for binding in &bindings {
        let text =
            binding_json(binding).map_err(|error| FixtureError::Invalid(error.to_string()))?;
        let path = bindings_dir(root).join(format!("{}.json", binding.table.to_ascii_lowercase()));
        match read(&path) {
            Ok(actual) => {
                if actual != text.as_bytes() {
                    problems.push(format!("{}: bytes differ", path.display()));
                }
            }
            Err(error) => problems.push(error.to_string()),
        }
    }
    if problems.is_empty() {
        Ok(bindings.len())
    } else {
        Err(FixtureError::Mismatch(problems.join("\n")))
    }
}
