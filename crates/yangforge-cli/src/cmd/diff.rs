//! `diff`: dependency-safe plan between two snapshots.

use crate::cmd::{Failure, bindings, load_schema_many, read_snapshot};
use crate::output::count;
use std::path::PathBuf;
use yangforge_core::diff::{Plan, PlanError, diff};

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

/// Runs `diff`.
pub fn run(
    schema_paths: &[PathBuf],
    before: &std::path::Path,
    after: &std::path::Path,
    format: Format,
    convergence: bool,
    quiet: bool,
    limit: usize,
) -> Result<(), Failure> {
    if schema_paths.is_empty() {
        return Err(Failure::input("diff needs --schema"));
    }
    let schema = load_schema_many(schema_paths)?;
    let before_text = read_snapshot(before)?;
    let after_text = read_snapshot(after)?;
    let bindings = bindings();
    let plan = diff(
        before_text.as_bytes(),
        after_text.as_bytes(),
        &bindings,
        &schema,
    )
    .map_err(plan_failure)?;
    match format {
        Format::Json => println!("{}", plan_json(&plan, convergence)),
        Format::Markdown => print!("{}", markdown(&plan)),
        Format::Table => {
            if !quiet {
                print_table(&plan, convergence, limit);
            }
        }
    }
    Ok(())
}

fn plan_failure(error: PlanError) -> Failure {
    match error {
        PlanError::TooLarge { count } => {
            Failure::limit(format!("plan_too_large: {count} operations"))
        }
        PlanError::Cycle { members, .. } => {
            Failure::findings(format!("plan_cycle: {}", members.join(", ")))
        }
        PlanError::DeleteWhileReferenced { target, referrers } => Failure::findings(format!(
            "delete_while_referenced: {target} is referenced by {}",
            referrers.join(", ")
        )),
        PlanError::DanglingAfter { source, target } => {
            Failure::findings(format!("dangling_after: {source} references {target}"))
        }
        PlanError::NotConvergent { pointer, .. } => {
            Failure::findings(format!("plan_not_convergent at {pointer}"))
        }
        PlanError::Ambiguous { at, message } => {
            Failure::findings(format!("plan_ambiguous at {at}: {message}"))
        }
        PlanError::InvalidInput { pointer, message } => {
            Failure::input(format!("invalid input at {pointer}: {message}"))
        }
        PlanError::LimitExceeded { pointer, message } => {
            Failure::limit(format!("limit_exceeded at {pointer}: {message}"))
        }
    }
}

fn plan_json(plan: &Plan, convergence: bool) -> serde_json::Value {
    serde_json::json!({
        "status": "ok",
        "applicable": plan.applicable,
        "convergence": if convergence { "proven" } else { "not_requested" },
        "counts": {
            "create": plan.counts.create,
            "update": plan.counts.update,
            "delete": plan.counts.delete,
            "edges": plan.counts.edges,
            "trimmed": plan.counts.trimmed,
        },
        "ops": plan.ops.iter().map(|operation| serde_json::json!({
            "id": operation.id,
            "op": operation.kind.as_str(),
            "phase": operation.phase,
            "table": operation.table,
            "key": operation.key,
            "rank": operation.rank,
            "reason": operation.reason,
            "delta": operation.delta.iter().map(|change| serde_json::json!({
                "field": change.field,
                "before": change.before.as_ref().map(field_value_json),
                "after": change.after.as_ref().map(field_value_json),
            })).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
        "edges": plan.edges.iter().map(|edge| serde_json::json!({
            "from": edge.from,
            "to": edge.to,
            "reason": edge.reason,
        })).collect::<Vec<_>>(),
        "trimmed": plan.trimmed.iter().map(|edge| serde_json::json!({
            "from": edge.from,
            "to": edge.to,
            "reason": edge.reason,
        })).collect::<Vec<_>>(),
        "transport": "sse-sim",
    })
}

fn field_value_json(value: &yangforge_core::instance::value::FieldValue) -> serde_json::Value {
    match value {
        yangforge_core::instance::value::FieldValue::Scalar(text) => serde_json::json!(text),
        yangforge_core::instance::value::FieldValue::Array(values) => serde_json::json!(values),
    }
}

fn print_table(plan: &Plan, convergence: bool, limit: usize) {
    println!(
        "plan: {} create, {} update, {} delete, {} edges, {} trimmed; convergence {}",
        count(u64::from(plan.counts.create)),
        count(u64::from(plan.counts.update)),
        count(u64::from(plan.counts.delete)),
        count(u64::from(plan.counts.edges)),
        count(u64::from(plan.counts.trimmed)),
        if convergence {
            "proven"
        } else {
            "not requested"
        }
    );
    let mut table = crate::output::Table::new(
        &["#", "op", "table", "key", "reason"],
        &[true, false, false, false, false],
    );
    let retained = limit.max(1);
    for (index, operation) in plan.ops.iter().take(retained).enumerate() {
        table.push(vec![
            (index.saturating_add(1)).to_string(),
            operation.kind.as_str().to_string(),
            operation.table.clone(),
            operation.key.clone(),
            operation.reason.clone().unwrap_or_default(),
        ]);
    }
    print!("{}", table.render());
    if plan.ops.len() > retained {
        println!(
            "{} more operations; use --limit or --format json",
            plan.ops.len().saturating_sub(retained)
        );
    }
}

fn markdown(plan: &Plan) -> String {
    let mut out = String::new();
    out.push_str("# yangforge plan\n\n");
    out.push_str(&format!(
        "{} create, {} update, {} delete\n\n",
        plan.counts.create, plan.counts.update, plan.counts.delete
    ));
    out.push_str("| # | op | table | key | reason |\n|---|---|---|---|---|\n");
    for (index, operation) in plan.ops.iter().enumerate() {
        out.push_str(&format!(
            "| {} | {} | {} | {} | {} |\n",
            index.saturating_add(1),
            operation.kind.as_str(),
            operation.table,
            operation.key.replace('|', "\\|"),
            operation
                .reason
                .clone()
                .unwrap_or_default()
                .replace('|', "\\|")
        ));
    }
    out
}
