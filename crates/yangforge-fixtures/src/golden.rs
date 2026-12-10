//! Golden validation reports and diff plans.

use crate::snapshots;
use crate::{FixtureError, golden_dir, read, write};
use std::collections::BTreeMap;
use std::path::Path;
use yangforge_core::binding::manifest::{
    Binding, ConstraintSpec, FORMAT, KeySpec, RefKind, RefSpec,
};
use yangforge_core::binding::{BindingSet, parse_binding};
use yangforge_core::configdb::project;
use yangforge_core::diff::{Edge, Plan, PlanError, diff};
use yangforge_core::validate::validate;
use yangforge_core::{CompileOptions, LoadUnit, Schema, compile};

/// Compiles the vendored schema used by the goldens.
pub fn compile_schema(root: &Path) -> Result<Schema, FixtureError> {
    let yang = root.join("yang");
    let mut units = Vec::new();
    for directory in ["real", "sonic", "test"] {
        let path = yang.join(directory);
        let entries = std::fs::read_dir(&path).map_err(|source| FixtureError::Io {
            path: path.display().to_string(),
            source,
        })?;
        let mut paths = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|source| FixtureError::Io {
                path: path.display().to_string(),
                source,
            })?;
            if entry
                .path()
                .extension()
                .and_then(|extension| extension.to_str())
                == Some("yang")
            {
                paths.push(entry.path());
            }
        }
        paths.sort();
        for path in paths {
            let name = path
                .file_name()
                .and_then(|name| name.to_str())
                .ok_or_else(|| FixtureError::Invalid(format!("{}: bad name", path.display())))?
                .to_string();
            let text = std::fs::read_to_string(&path).map_err(|source| FixtureError::Io {
                path: path.display().to_string(),
                source,
            })?;
            units.push(LoadUnit {
                filename: name,
                text,
            });
        }
    }
    match compile(&units, &CompileOptions::default()) {
        Ok(compiled) => Ok(compiled.schema),
        Err(error) => Err(FixtureError::Invalid(format!("golden schema: {error}"))),
    }
}

/// Loads the seven binding manifests from the fixtures tree.
pub fn load_bindings(root: &Path) -> Result<BindingSet, FixtureError> {
    let dir = root.join("bindings");
    let entries = std::fs::read_dir(&dir).map_err(|source| FixtureError::Io {
        path: dir.display().to_string(),
        source,
    })?;
    let mut paths = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|source| FixtureError::Io {
            path: dir.display().to_string(),
            source,
        })?;
        if entry
            .path()
            .extension()
            .and_then(|extension| extension.to_str())
            == Some("json")
        {
            paths.push(entry.path());
        }
    }
    paths.sort();
    let mut bindings = Vec::new();
    for path in paths {
        let bytes = read(&path)?;
        let binding =
            parse_binding(&bytes).map_err(|error| FixtureError::Invalid(error.to_string()))?;
        bindings.push(binding);
    }
    BindingSet::new(bindings).map_err(|error| FixtureError::Invalid(error.to_string()))
}

/// Writes the goldens.
pub fn generate(root: &Path) -> Result<usize, FixtureError> {
    let schema = compile_schema(root)?;
    let bindings = load_bindings(root)?;
    let golden = golden_dir(root);
    let faults = snapshots::FAULTS;
    let projected = project("faults.json", faults.as_bytes(), &bindings)
        .map_err(|error| FixtureError::Invalid(error.to_string()))?;
    let report = validate(&schema, &bindings, &projected, false);
    write(
        &golden.join("validate-faults.json"),
        report.to_json().as_bytes(),
    )?;

    let mac_bindings = mac_probe_binding()?;
    let mac_projected = project(
        "mac-fault.json",
        snapshots::MAC_FAULT.as_bytes(),
        &mac_bindings,
    )
    .map_err(|error| FixtureError::Invalid(error.to_string()))?;
    let mac_report = validate(&schema, &mac_bindings, &mac_projected, false);
    write(
        &golden.join("validate-mac.json"),
        mac_report.to_json().as_bytes(),
    )?;

    let before = read(&root.join("diff/create-target-before.json"))?;
    let after = read(&root.join("diff/create-target-after.json"))?;
    let plan = diff(&before, &after, &bindings, &schema)
        .map_err(|error| FixtureError::Invalid(format!("plan-order: {error}")))?;
    write(&golden.join("plan-order.json"), plan_json(&plan).as_bytes())?;

    let cycle = cycle_fixture()?;
    write(
        &golden.join("plan-cycle.json"),
        cycle_json(&cycle).as_bytes(),
    )?;
    Ok(4)
}

/// Checks the goldens byte for byte.
pub fn check(root: &Path) -> Result<usize, FixtureError> {
    let schema = compile_schema(root)?;
    let bindings = load_bindings(root)?;
    let golden = golden_dir(root);
    let faults = snapshots::FAULTS;
    let projected = project("faults.json", faults.as_bytes(), &bindings)
        .map_err(|error| FixtureError::Invalid(error.to_string()))?;
    let report = validate(&schema, &bindings, &projected, false);
    let expected = report.to_json();
    compare(&golden.join("validate-faults.json"), expected.as_bytes())?;
    let mac_bindings = mac_probe_binding()?;
    let mac_projected = project(
        "mac-fault.json",
        snapshots::MAC_FAULT.as_bytes(),
        &mac_bindings,
    )
    .map_err(|error| FixtureError::Invalid(error.to_string()))?;
    let mac_report = validate(&schema, &mac_bindings, &mac_projected, false);
    compare(
        &golden.join("validate-mac.json"),
        mac_report.to_json().as_bytes(),
    )?;
    let before = read(&root.join("diff/create-target-before.json"))?;
    let after = read(&root.join("diff/create-target-after.json"))?;
    let plan = diff(&before, &after, &bindings, &schema)
        .map_err(|error| FixtureError::Invalid(format!("plan-order: {error}")))?;
    compare(&golden.join("plan-order.json"), plan_json(&plan).as_bytes())?;
    let cycle = cycle_fixture()?;
    compare(
        &golden.join("plan-cycle.json"),
        cycle_json(&cycle).as_bytes(),
    )?;
    Ok(4)
}

fn compare(path: &Path, expected: &[u8]) -> Result<(), FixtureError> {
    let actual = read(path)?;
    if actual == expected {
        Ok(())
    } else {
        Err(FixtureError::Mismatch(format!(
            "{}: bytes differ",
            path.display()
        )))
    }
}

fn cycle_fixture() -> Result<PlanError, FixtureError> {
    let a = Binding {
        format: FORMAT.to_string(),
        module: "m".to_string(),
        table: "A".to_string(),
        schema_path: "/m:a/A/LIST".to_string(),
        key: KeySpec {
            separator: "|".to_string(),
            leaves: vec!["name".to_string()],
            defaults: BTreeMap::new(),
        },
        fields: BTreeMap::new(),
        constraints: BTreeMap::<String, ConstraintSpec>::new(),
        refs: vec![RefSpec {
            leaf: "name".to_string(),
            tables: vec!["B".to_string()],
            kind: RefKind::Identity,
        }],
        rank: 10,
    };
    let b = Binding {
        format: FORMAT.to_string(),
        module: "m".to_string(),
        table: "B".to_string(),
        schema_path: "/m:a/B/LIST".to_string(),
        key: KeySpec {
            separator: "|".to_string(),
            leaves: vec!["name".to_string()],
            defaults: BTreeMap::new(),
        },
        fields: BTreeMap::new(),
        constraints: BTreeMap::<String, ConstraintSpec>::new(),
        refs: vec![RefSpec {
            leaf: "name".to_string(),
            tables: vec!["A".to_string()],
            kind: RefKind::Identity,
        }],
        rank: 11,
    };
    let bindings =
        BindingSet::new(vec![a, b]).map_err(|error| FixtureError::Invalid(error.to_string()))?;
    let after = br#"{"A": {"x": {}}, "B": {"x": {}}}"#;
    match diff(b"{}", after, &bindings, &Schema::empty()) {
        Err(error @ PlanError::Cycle { .. }) => Ok(error),
        Err(other) => Err(FixtureError::Invalid(format!(
            "expected a cycle, found {other}"
        ))),
        Ok(_) => Err(FixtureError::Invalid(
            "expected a cycle, but the plan was ordered".to_string(),
        )),
    }
}

fn plan_json(plan: &Plan) -> String {
    let mut out = String::new();
    out.push('{');
    out.push_str("\"status\":\"ok\",\"applicable\":true,");
    out.push_str(&format!(
        "\"counts\":{{\"create\":{},\"update\":{},\"delete\":{},\"edges\":{},\"trimmed\":{}}},",
        plan.counts.create,
        plan.counts.update,
        plan.counts.delete,
        plan.counts.edges,
        plan.counts.trimmed
    ));
    out.push_str("\"ops\":[");
    for (index, op) in plan.ops.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        out.push_str(&format!(
            "{{\"id\":{},\"op\":{},\"phase\":{},\"table\":{},\"key\":{},\"rank\":{},\"reason\":{}}}",
            json_string(&op.id),
            json_string(op.kind.as_str()),
            op.phase,
            json_string(&op.table),
            json_string(&op.key),
            op.rank,
            op.reason
                .as_deref()
                .map_or_else(|| "null".to_string(), json_string)
        ));
    }
    out.push_str("],\"edges\":[");
    for (index, edge) in plan.edges.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        out.push_str(&edge_json(edge));
    }
    out.push_str("],\"trimmed\":[");
    for (index, edge) in plan.trimmed.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        out.push_str(&edge_json(edge));
    }
    out.push_str("]}");
    out
}

fn edge_json(edge: &Edge) -> String {
    format!(
        "{{\"from\":{},\"to\":{},\"reason\":{}}}",
        json_string(&edge.from),
        json_string(&edge.to),
        json_string(&edge.reason)
    )
}

fn cycle_json(error: &PlanError) -> String {
    match error {
        PlanError::Cycle { members, edges } => {
            let members = members
                .iter()
                .map(|member| json_string(member))
                .collect::<Vec<_>>()
                .join(",");
            let edges = edges.iter().map(edge_json).collect::<Vec<_>>().join(",");
            format!("{{\"error\":\"plan_cycle\",\"members\":[{members}],\"edges\":[{edges}]}}")
        }
        other => format!("{{\"error\":{}}}", json_string(&other.to_string())),
    }
}

fn json_string(text: &str) -> String {
    let mut out = String::with_capacity(text.len().saturating_add(2));
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            ch if ch < '\u{0020}' => out.push_str(&format!("\\u{:04x}", u32::from(ch))),
            _ => out.push(ch),
        }
    }
    out.push('"');
    out
}

/// A binding set for the MAC probe table.
pub fn mac_probe_binding() -> Result<BindingSet, FixtureError> {
    let binding = Binding {
        format: FORMAT.to_string(),
        module: "mac-probe".to_string(),
        table: "MAC_PROBE".to_string(),
        schema_path: "/mac-probe:mac-probe/MAC_PROBE/MAC_PROBE_LIST".to_string(),
        key: KeySpec {
            separator: "|".to_string(),
            leaves: vec!["name".to_string()],
            defaults: BTreeMap::new(),
        },
        fields: [("address".to_string(), "address".to_string())]
            .into_iter()
            .collect(),
        constraints: [(
            "address".to_string(),
            ConstraintSpec {
                range: None,
                pattern: None,
                kind: Some(yangforge_core::binding::FieldKind::Mac),
                canonical: true,
                unicast: true,
            },
        )]
        .into_iter()
        .collect(),
        refs: Vec::new(),
        rank: 70,
    };
    BindingSet::new(vec![binding]).map_err(|error| FixtureError::Invalid(error.to_string()))
}
