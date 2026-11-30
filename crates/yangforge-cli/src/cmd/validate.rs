//! `validate`: the section 6 report.

use crate::cmd::{Failure, bindings, load_schema_many, read_snapshot};
use crate::output::count;
use std::path::{Path, PathBuf};
use yangforge_core::configdb::project;
use yangforge_core::validate::validate;

/// The output format.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Table,
    Json,
    Markdown,
}

impl Format {
    /// Parses the CLI spelling.
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "table" => Some(Self::Table),
            "json" => Some(Self::Json),
            "markdown" => Some(Self::Markdown),
            _ => None,
        }
    }
}

/// The failure threshold.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailOn {
    Error,
    Warning,
}

impl FailOn {
    /// Parses the CLI spelling.
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "error" => Some(Self::Error),
            "warning" => Some(Self::Warning),
            _ => None,
        }
    }
}

/// Runs `validate`.
pub fn run(
    schema_paths: &[PathBuf],
    config: &Path,
    strict: bool,
    format: Format,
    fail_on: FailOn,
    quiet: bool,
    limit: usize,
) -> Result<(), Failure> {
    if schema_paths.is_empty() {
        return Err(Failure::input("validate needs --schema"));
    }
    let schema = load_schema_many(schema_paths)?;
    let bindings = bindings();
    let text = read_snapshot(config)?;
    let projected = project("config_db.json", text.as_bytes(), &bindings).map_err(|error| {
        if error.class == "limit_exceeded" {
            Failure::limit(error.to_string())
        } else {
            Failure::input(error.to_string())
        }
    })?;
    let report = validate(&schema, &bindings, &projected, strict);
    match format {
        Format::Json => println!("{}", report.to_json()),
        Format::Markdown => print!("{}", markdown(&report)),
        Format::Table => {
            if !quiet {
                print_table(&report, limit);
            }
        }
    }
    let fails = match fail_on {
        FailOn::Error => report.summary.error > 0,
        FailOn::Warning => report.summary.error > 0 || report.summary.warning > 0,
    };
    if fails {
        return Err(Failure::findings(format!(
            "{} errors, {} warnings at or above the --fail-on threshold",
            report.summary.error, report.summary.warning
        )));
    }
    Ok(())
}

fn print_table(report: &yangforge_core::ValidationReport, limit: usize) {
    println!(
        "summary: {} error, {} warning, {} info, {} unverifiable; {} findings{}",
        count(report.summary.error),
        count(report.summary.warning),
        count(report.summary.info),
        count(report.summary.unverifiable),
        count(report.findings_total),
        if report.truncated { " (truncated)" } else { "" }
    );
    println!(
        "coverage: {}/{} tables, {}/{} rows validated, {} fields unmapped",
        report.coverage.tables_mapped,
        report.coverage.tables_total,
        report.coverage.rows_validated,
        report.coverage.rows,
        report.coverage.fields_unmapped
    );
    if report.findings.is_empty() {
        return;
    }
    let mut table = crate::output::Table::new(
        &["severity", "class", "pointer", "message"],
        &[false, false, false, false],
    );
    let retained = limit.max(1);
    for finding in report.findings.iter().take(retained) {
        table.push(vec![
            finding.severity.as_str().to_string(),
            finding.class.as_str().to_string(),
            finding.pointer.clone(),
            finding.message.clone(),
        ]);
    }
    print!("{}", table.render());
    if report.findings.len() > retained {
        println!(
            "{} more findings; use --limit, --format json, or GET /api/config/runs/{{id}}/findings",
            report.findings.len().saturating_sub(retained)
        );
    }
}

fn markdown(report: &yangforge_core::ValidationReport) -> String {
    let mut out = String::new();
    out.push_str("# yangforge validation\n\n");
    out.push_str(&format!(
        "- errors: {}\n- warnings: {}\n- info: {}\n- unverifiable: {}\n- findings total: {}\n- truncated: {}\n\n",
        report.summary.error,
        report.summary.warning,
        report.summary.info,
        report.summary.unverifiable,
        report.findings_total,
        report.truncated
    ));
    out.push_str("| severity | class | pointer | message |\n|---|---|---|---|\n");
    for finding in &report.findings {
        out.push_str(&format!(
            "| {} | {} | {} | {} |\n",
            finding.severity.as_str(),
            finding.class.as_str(),
            finding.pointer.replace('|', "\\|"),
            finding.message.replace('|', "\\|")
        ));
    }
    out
}
