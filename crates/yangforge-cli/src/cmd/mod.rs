//! Shared CLI loading, schema manifests, and exit-code mapping.

pub mod compile;
pub mod diff;
pub mod get;
pub mod parse;
pub mod serve;
pub mod set;
pub mod stream;
pub mod tree;
pub mod validate;

use std::path::{Path, PathBuf};
use yangforge_core::binding::{BindingSet, builtin};
use yangforge_core::configdb::project_instance;
use yangforge_core::gnmi::{Datastore, StoreValue, from_instance};
use yangforge_core::{
    CompileError, CompileOptions, Compiled, DiagCode, Diagnostic, LoadUnit, Schema, compile,
};

/// A CLI failure with its documented exit code.
#[derive(Debug, Clone)]
pub struct Failure {
    /// Message printed to stderr.
    pub message: String,
    /// Exit code 1, 2, 3, or 4.
    pub code: u8,
}

impl Failure {
    /// A usage, I/O, parse, or compile failure.
    pub fn input(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            code: 1,
        }
    }

    /// Findings at or above the failure threshold, or a blocked plan.
    pub fn findings(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            code: 2,
        }
    }

    /// A refused operation.
    pub fn refused(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            code: 3,
        }
    }

    /// A documented bound exceeded.
    pub fn limit(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            code: 4,
        }
    }
}

impl std::fmt::Display for Failure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.message)
    }
}

/// The seven binding manifests compiled into the binary.
pub fn bindings() -> BindingSet {
    BindingSet::new(builtin()).unwrap_or_default()
}

/// Loads YANG files from directories or files, sorted.
pub fn load_units(paths: &[PathBuf]) -> Result<Vec<LoadUnit>, Failure> {
    let mut files = Vec::new();
    for path in paths {
        if path.is_file() {
            files.push(path.clone());
            continue;
        }
        if !path.is_dir() {
            return Err(Failure::input(format!("{} does not exist", path.display())));
        }
        let entries = std::fs::read_dir(path)
            .map_err(|error| Failure::input(format!("{}: {error}", path.display())))?;
        let mut found = Vec::new();
        for entry in entries {
            let entry =
                entry.map_err(|error| Failure::input(format!("{}: {error}", path.display())))?;
            let candidate = entry.path();
            if candidate.is_file()
                && candidate
                    .extension()
                    .is_some_and(|extension| extension == "yang")
            {
                found.push(candidate);
            }
        }
        found.sort();
        files.extend(found);
    }
    if files.len() > yangforge_core::MAX_MODULES_PER_LOAD {
        return Err(Failure::limit(format!(
            "{} modules exceed the {}-module limit",
            files.len(),
            yangforge_core::MAX_MODULES_PER_LOAD
        )));
    }
    let mut units = Vec::new();
    for file in files {
        let name = file
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| Failure::input(format!("{}: name is not UTF-8", file.display())))?
            .to_string();
        let text = std::fs::read_to_string(&file)
            .map_err(|error| Failure::input(format!("{}: {error}", file.display())))?;
        units.push(LoadUnit {
            filename: name,
            text,
        });
    }
    Ok(units)
}

/// Loads units from a schema directory or a `compile --out` manifest.
pub fn load_units_from_schema(path: &Path) -> Result<Vec<LoadUnit>, Failure> {
    if path.is_file()
        && path
            .extension()
            .is_some_and(|extension| extension == "json")
    {
        let bytes = std::fs::read(path)
            .map_err(|error| Failure::input(format!("{}: {error}", path.display())))?;
        let value: serde_json::Value = serde_json::from_slice(&bytes)
            .map_err(|error| Failure::input(format!("{}: {error}", path.display())))?;
        if value.get("format").and_then(|value| value.as_str()) != Some("yangforge.schema.v1") {
            return Err(Failure::input(format!(
                "{} is not a yangforge.schema.v1 manifest",
                path.display()
            )));
        }
        let Some(modules) = value.get("modules").and_then(|value| value.as_array()) else {
            return Err(Failure::input("schema manifest has no `modules`"));
        };
        let mut units = Vec::new();
        for (index, module) in modules.iter().enumerate() {
            let filename = module
                .get("filename")
                .and_then(|value| value.as_str())
                .ok_or_else(|| Failure::input(format!("module {index} has no filename")))?;
            let source = module
                .get("source")
                .and_then(|value| value.as_str())
                .ok_or_else(|| Failure::input(format!("module {index} has no source")))?;
            units.push(LoadUnit {
                filename: filename.to_string(),
                text: source.to_string(),
            });
        }
        return Ok(units);
    }
    load_units(&[path.to_path_buf()])
}

/// Compiles units, mapping limit diagnostics to exit 4.
pub fn compile_units(units: Vec<LoadUnit>, features: &[String]) -> Result<Compiled, Failure> {
    compile_units_error(units, features).map_err(compile_failure)
}

/// Compiles units, keeping the typed compile error for the caller.
pub fn compile_units_error(
    units: Vec<LoadUnit>,
    features: &[String],
) -> Result<Compiled, CompileError> {
    let options = CompileOptions {
        features: features.iter().cloned().collect(),
    };
    compile(&units, &options)
}

/// Compiles a schema path.
pub fn load_schema(path: &Path, features: &[String]) -> Result<Compiled, Failure> {
    compile_units(load_units_from_schema(path)?, features)
}

/// Loads a schema path and returns only its schema.
pub fn load_schema_only(path: &Path) -> Result<Schema, Failure> {
    Ok(load_schema(path, &[])?.schema)
}

/// Loads one or more schema directories or manifests into one schema.
pub fn load_schema_many(paths: &[PathBuf]) -> Result<Schema, Failure> {
    let mut units = Vec::new();
    for path in paths {
        units.extend(load_units_from_schema(path)?);
    }
    Ok(compile_units(units, &[])?.schema)
}

fn compile_failure(error: CompileError) -> Failure {
    let mut message = error
        .diagnostics
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("\n");
    if error.truncated {
        message.push_str(&format!(
            "\n{} diagnostics; only {} retained",
            error.total,
            error.diagnostics.len()
        ));
    }
    if error
        .diagnostics
        .iter()
        .any(|diagnostic| is_limit(diagnostic.code))
    {
        return Failure::limit(message);
    }
    Failure::input(message)
}

/// Whether a diagnostic code names a documented bound.
pub fn is_limit(code: DiagCode) -> bool {
    matches!(
        code,
        DiagCode::InputTooLarge
            | DiagCode::ArgumentTooLong
            | DiagCode::StatementCount
            | DiagCode::StatementDepth
            | DiagCode::LimitExceeded
            | DiagCode::SchemaTooLarge
    )
}

/// Reads a config_db file.
pub fn read_snapshot(path: &Path) -> Result<String, Failure> {
    std::fs::read_to_string(path)
        .map_err(|error| Failure::input(format!("{}: {error}", path.display())))
}

/// Loads a datastore from config_db or a canonical datastore manifest.
pub fn load_datastore(
    schema: &Schema,
    bindings: &BindingSet,
    path: &Path,
) -> Result<Datastore, Failure> {
    let text = read_snapshot(path)?;
    let value: serde_json::Value = serde_json::from_str(&text)
        .map_err(|error| Failure::input(format!("{}: {error}", path.display())))?;
    if value.get("format").and_then(|value| value.as_str()) == Some("yangforge.datastore.v1") {
        let mut store = Datastore::new();
        let Some(entries) = value.get("entries").and_then(|value| value.as_object()) else {
            return Err(Failure::input("datastore manifest has no `entries`"));
        };
        for (key, value) in entries {
            let store_value = if let Some(text) = value.as_str() {
                StoreValue::Scalar(text.to_string())
            } else if let Some(items) = value.as_array() {
                StoreValue::List(
                    items
                        .iter()
                        .filter_map(|item| item.as_str().map(str::to_string))
                        .collect(),
                )
            } else {
                return Err(Failure::input(format!(
                    "datastore entry `{key}` must be a string or array"
                )));
            };
            store
                .insert_path(schema, key, store_value, false)
                .map_err(|error| Failure::input(error.to_string()))?;
        }
        return Ok(store);
    }
    let instance =
        project_instance("config_db.json", text.as_bytes(), bindings).map_err(|error| {
            if error.class == "limit_exceeded" {
                Failure::limit(error.to_string())
            } else {
                Failure::input(error.to_string())
            }
        })?;
    from_instance(schema, bindings, &instance).map_err(|error| Failure::input(error.to_string()))
}

/// Writes a canonical datastore manifest.
pub fn write_datastore(path: &Path, store: &Datastore) -> Result<(), Failure> {
    let mut entries = serde_json::Map::new();
    for (key, entry) in &store.entries {
        entries.insert(key.clone(), serde_json::json!(entry.value.values()));
    }
    let value = serde_json::json!({
        "format": "yangforge.datastore.v1",
        "entries": entries,
    });
    let text = serde_json::to_string_pretty(&value)
        .map_err(|error| Failure::input(format!("datastore: {error}")))?;
    std::fs::write(path, text)
        .map_err(|error| Failure::input(format!("{}: {error}", path.display())))
}

/// Serializes a compile result as the `compile --out` manifest.
pub fn schema_manifest(compiled: &Compiled, units: &[LoadUnit]) -> Result<String, Failure> {
    let modules: Vec<serde_json::Value> = units
        .iter()
        .map(|unit| {
            serde_json::json!({
                "filename": unit.filename,
                "source": unit.text,
            })
        })
        .collect();
    let value = serde_json::json!({
        "format": "yangforge.schema.v1",
        "digest": format!("{:016x}", compiled.schema.digest),
        "nodes": compiled.schema.nodes.len(),
        "types": compiled.schema.types.len(),
        "modules": modules,
    });
    serde_json::to_string_pretty(&value)
        .map_err(|error| Failure::input(format!("schema manifest: {error}")))
}

/// A rendered diagnostic list.
pub fn diagnostic_json(diagnostic: &Diagnostic) -> serde_json::Value {
    serde_json::json!({
        "code": diagnostic.code.as_str(),
        "severity": diagnostic.severity.as_str(),
        "message": diagnostic.message,
        "module": diagnostic.source,
        "line": diagnostic.span.line,
        "column": diagnostic.span.column,
        "offset": diagnostic.span.offset,
        "end_offset": diagnostic.span.end_offset,
    })
}
