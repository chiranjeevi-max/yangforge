//! `compile`: full compile with node counts and diagnostics.

use crate::cmd::{Failure, compile_failure, diagnostic_json, load_units, schema_manifest};
use crate::output::count;
use serde_json::json;
use std::path::{Path, PathBuf};
use yangforge_core::{CompileOptions, compile};

/// Runs `compile`.
pub fn run(
    dirs: &[PathBuf],
    features: &[String],
    out: Option<&Path>,
    json_output: bool,
    quiet: bool,
) -> Result<(), Failure> {
    if dirs.is_empty() {
        return Err(Failure::input("compile needs at least one directory"));
    }
    let units = load_units(dirs)?;
    let options = CompileOptions {
        features: features.iter().cloned().collect(),
    };
    let compiled = match compile(&units, &options) {
        Ok(compiled) => compiled,
        Err(error) => {
            if json_output {
                let value = json!({
                    "ok": false,
                    "diagnostics": error.diagnostics.iter().map(diagnostic_json).collect::<Vec<_>>(),
                    "diagnostics_total": error.total,
                    "diagnostics_truncated": error.truncated,
                    "transport": "sse-sim",
                });
                println!("{value}");
            }
            let mut failure = compile_failure(error);
            if json_output {
                failure.message.clear();
            }
            return Err(failure);
        }
    };
    if let Some(path) = out {
        let manifest = schema_manifest(&compiled, &units, &options)?;
        std::fs::write(path, manifest)
            .map_err(|error| Failure::input(format!("{}: {error}", path.display())))?;
    }
    let schema = &compiled.schema;
    if json_output {
        let value = json!({
            "ok": true,
            "digest": format!("{:016x}", schema.digest),
            "nodes": schema.nodes.len(),
            "types": schema.types.len(),
            "keys": schema.keys.len(),
            "modules": schema.modules.iter().map(|module| json!({
                "name": module.name,
                "revision": module.revision,
                "namespace": module.namespace,
            })).collect::<Vec<_>>(),
            "diagnostics": compiled.diagnostics.iter().map(diagnostic_json).collect::<Vec<_>>(),
            "out": out.map(|path| path.display().to_string()),
            "transport": "sse-sim",
        });
        println!("{value}");
    } else if !quiet {
        println!(
            "compiled {} modules, {} nodes, {} types, digest {:016x}",
            count(u64::try_from(schema.modules.len()).unwrap_or(u64::MAX)),
            count(u64::try_from(schema.nodes.len()).unwrap_or(u64::MAX)),
            count(u64::try_from(schema.types.len()).unwrap_or(u64::MAX)),
            schema.digest
        );
        for diagnostic in &compiled.diagnostics {
            eprintln!("{diagnostic}");
        }
        if let Some(path) = out {
            println!("wrote {}", path.display());
        }
    }
    Ok(())
}
