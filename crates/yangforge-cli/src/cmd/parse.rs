//! `parse`: lex and parse only, with exact spans.

use crate::cmd::{Failure, diagnostic_json, is_limit};
use serde_json::json;
use std::path::PathBuf;
use yangforge_core::{Module, ParseReport, parse_module_bytes};

/// Runs `parse`.
pub fn run(files: &[PathBuf], ast: bool, json_output: bool, quiet: bool) -> Result<(), Failure> {
    if files.is_empty() {
        return Err(Failure::input("parse needs at least one module"));
    }
    let mut reports = Vec::new();
    let mut limit_hit = false;
    let mut failed = false;
    for file in files {
        let bytes = std::fs::read(file)
            .map_err(|error| Failure::input(format!("{}: {error}", file.display())))?;
        let source = file.display().to_string();
        let report = parse_module_bytes(&source, &bytes);
        if report
            .diagnostics()
            .iter()
            .any(|diagnostic| is_limit(diagnostic.code))
        {
            limit_hit = true;
        }
        if !report.is_ok() {
            failed = true;
        }
        if !json_output && !quiet {
            for diagnostic in report.diagnostics() {
                eprintln!("{diagnostic}");
            }
            match report.module() {
                Some(module) => println!(
                    "{} {} ({} statements, digest {:016x})",
                    module.kind.as_str(),
                    module.name,
                    module.statement_count(),
                    module.digest
                ),
                None => println!("{source}: rejected"),
            }
            if ast && let Some(module) = report.module() {
                print_ast(module);
            }
        }
        reports.push(report_json(&report, ast));
    }
    if json_output {
        let value = json!({
            "ok": !failed,
            "files": reports,
            "transport": "sse-sim",
        });
        println!("{value}");
    }
    if limit_hit {
        return Err(Failure::limit("a documented parse bound was exceeded"));
    }
    if failed {
        return Err(Failure::input("one or more modules were rejected"));
    }
    Ok(())
}

fn print_ast(module: &Module) {
    for (depth, statement) in module.walk() {
        let mut line = String::new();
        for _ in 0..depth {
            line.push_str("  ");
        }
        line.push_str(statement.keyword_text());
        if let Some(argument) = statement.argument() {
            line.push(' ');
            line.push_str(&format!("{argument:?}"));
        }
        println!("{line}");
    }
}

fn report_json(report: &ParseReport, ast: bool) -> serde_json::Value {
    let diagnostics: Vec<serde_json::Value> =
        report.diagnostics().iter().map(diagnostic_json).collect();
    let module = report.module().map(|module| {
        json!({
            "kind": module.kind.as_str(),
            "name": module.name,
            "yang_version": module.yang_version,
            "namespace": module.namespace,
            "prefix": module.prefix,
            "belongs_to": module.belongs_to,
            "imports": module.imports.iter().map(|import| json!({
                "module": import.module,
                "prefix": import.prefix,
                "revision": import.revision,
            })).collect::<Vec<_>>(),
            "includes": module.includes.iter().map(|include| json!({
                "submodule": include.submodule,
                "revision": include.revision,
            })).collect::<Vec<_>>(),
            "revisions": module.revisions.iter().map(|revision| json!({
                "date": revision.date,
                "description": revision.description,
                "reference": revision.reference,
            })).collect::<Vec<_>>(),
            "statement_count": module.statement_count(),
            "digest": format!("{:016x}", module.digest),
        })
    });
    let ast = if ast {
        report.module().map(|module| {
            module
                .walk()
                .map(|(depth, statement)| {
                    json!({
                        "depth": depth,
                        "keyword": statement.keyword_text(),
                        "argument": statement.argument(),
                    })
                })
                .collect::<Vec<_>>()
        })
    } else {
        None
    };
    json!({
        "ok": report.is_ok(),
        "module": module,
        "diagnostics": diagnostics,
        "ast": ast,
        "total": report.diagnostics_report().total(),
        "truncated": report.diagnostics_report().truncated(),
    })
}
