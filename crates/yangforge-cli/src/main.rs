//! yangforge command-line interface.
//!
//! Slice S1 implements `parse`: lex and parse one module, print diagnostics,
//! and optionally print the AST or a JSON report. The remaining commands from
//! `ARCHITECTURE.md` section 9.3 land with the resolver, validator, diff, and
//! gNMI slices.

use clap::{Parser, Subcommand};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use yangforge_core::{DiagCode, Module, ParseReport, parse_module_bytes};

#[derive(Debug, Parser)]
#[command(
    name = "yangforge",
    version,
    about = "YANG 1.1 compiler, config_db validator, diff planner, and gNMI simulator"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Lex and parse a module, printing diagnostics with exact spans.
    Parse {
        /// Module file to parse.
        file: PathBuf,
        /// Emit a JSON report.
        #[arg(long)]
        json: bool,
        /// Print the statement tree after the summary.
        #[arg(long)]
        ast: bool,
    },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match cli.command {
        Command::Parse { file, json, ast } => parse(&file, json, ast),
    }
}

fn parse(file: &Path, json: bool, ast: bool) -> ExitCode {
    let bytes = match std::fs::read(file) {
        Ok(bytes) => bytes,
        Err(error) => {
            eprintln!("yangforge: {}: {error}", file.display());
            return ExitCode::FAILURE;
        }
    };
    let source = file.display().to_string();
    let report = parse_module_bytes(&source, &bytes);
    if json {
        let value = report_json(&report, ast);
        match serde_json::to_string_pretty(&value) {
            Ok(text) => println!("{text}"),
            Err(error) => {
                eprintln!("yangforge: could not render the JSON report: {error}");
                return ExitCode::FAILURE;
            }
        }
    } else {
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
    if report
        .diagnostics()
        .iter()
        .any(|diagnostic| is_limit(diagnostic.code))
    {
        return ExitCode::from(4);
    }
    if report.is_ok() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn is_limit(code: DiagCode) -> bool {
    matches!(
        code,
        DiagCode::InputTooLarge
            | DiagCode::ArgumentTooLong
            | DiagCode::StatementCount
            | DiagCode::StatementDepth
    )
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
    let diagnostics: Vec<serde_json::Value> = report
        .diagnostics()
        .iter()
        .map(|diagnostic| {
            serde_json::json!({
                "code": diagnostic.code.as_str(),
                "severity": diagnostic.severity.as_str(),
                "message": diagnostic.message,
                "line": diagnostic.span.line,
                "column": diagnostic.span.column,
                "offset": diagnostic.span.offset,
                "end_offset": diagnostic.span.end_offset,
                "related": diagnostic.related.map(|span| serde_json::json!({
                    "line": span.line,
                    "column": span.column,
                    "offset": span.offset,
                    "end_offset": span.end_offset,
                })),
            })
        })
        .collect();
    let module = report.module().map(|module| {
        serde_json::json!({
            "kind": module.kind.as_str(),
            "name": module.name,
            "yang_version": module.yang_version,
            "namespace": module.namespace,
            "prefix": module.prefix,
            "belongs_to": module.belongs_to,
            "imports": module.imports.iter().map(|import| serde_json::json!({
                "module": import.module,
                "prefix": import.prefix,
                "revision": import.revision,
            })).collect::<Vec<_>>(),
            "includes": module.includes.iter().map(|include| serde_json::json!({
                "submodule": include.submodule,
                "revision": include.revision,
            })).collect::<Vec<_>>(),
            "revisions": module.revisions.iter().map(|revision| serde_json::json!({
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
                    serde_json::json!({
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
    serde_json::json!({
        "ok": report.is_ok(),
        "module": module,
        "diagnostics": diagnostics,
        "ast": ast,
        "total": report.diagnostics_report().total(),
        "truncated": report.diagnostics_report().truncated(),
    })
}
