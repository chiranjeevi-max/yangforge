//! Diff planning: create, update, delete, dependency edges, Tarjan ordering,
//! and a replay proof.

use crate::binding::manifest::Binding;
use crate::binding::references::{ReferenceValues, reference_values};
use crate::binding::{BindingSet, find_leaf_under};
use crate::configdb::import::project;
use crate::diff::cycle;
use crate::diff::graph::tarjan;
use crate::diff::model::{
    Edge, FieldChange, MAX_PLAN_OPS, OpKind, Operation, Plan, PlanCounts, PlanError, field_delta,
};
use crate::diff::order;
use crate::diff::refs::{RefSource, Reference, References, TargetRows};
use crate::instance::tree::{Instance, Row};
use crate::instance::value::FieldValue;
use crate::schema::Schema;
use std::collections::{BTreeMap, BTreeSet};

fn plan_input_error(error: crate::configdb::SnapshotError) -> PlanError {
    if error.class == "limit_exceeded" {
        PlanError::LimitExceeded {
            pointer: error.pointer,
            message: error.message,
        }
    } else {
        PlanError::InvalidInput {
            pointer: error.pointer,
            message: error.message,
        }
    }
}

/// Builds the ordered plan between two config_db snapshots.
pub fn diff(
    before_bytes: &[u8],
    after_bytes: &[u8],
    bindings: &BindingSet,
    schema: &Schema,
) -> Result<Plan, PlanError> {
    let before = project("before.json", before_bytes, bindings).map_err(plan_input_error)?;
    let after = project("after.json", after_bytes, bindings).map_err(plan_input_error)?;
    if before
        .issues
        .iter()
        .chain(after.issues.iter())
        .any(|issue| issue.kind == crate::configdb::ProjectionKind::DuplicateKey)
    {
        return Err(PlanError::Ambiguous {
            at: "/".to_string(),
            message: "two rows normalise to one key".to_string(),
        });
    }
    let mut operations = build_operations(&before.instance, &after.instance, bindings);
    if u64::try_from(operations.len()).unwrap_or(u64::MAX) > MAX_PLAN_OPS {
        return Err(PlanError::TooLarge {
            count: u64::try_from(operations.len()).unwrap_or(u64::MAX),
        });
    }
    operations.sort_by_key(Operation::sort_key);
    let references = References::new(schema, bindings);
    let before_targets = TargetRows::new(schema, &before.instance, &references);
    let after_targets = TargetRows::new(schema, &after.instance, &references);
    check_safety(
        &before_targets,
        &after_targets,
        &after.instance,
        bindings,
        &references,
        &operations,
    )?;
    let index: BTreeMap<String, usize> = operations
        .iter()
        .enumerate()
        .map(|(index, operation)| (operation.id.clone(), index))
        .collect();
    let (mut edges, mut trimmed) = build_edges(
        &before_targets,
        &after_targets,
        bindings,
        &references,
        &operations,
    );
    edges.sort_by(|left, right| (&left.from, &left.to).cmp(&(&right.from, &right.to)));
    trimmed.sort_by(|left, right| (&left.from, &left.to).cmp(&(&right.from, &right.to)));
    let adjacency = adjacency(&operations, &edges, &index);
    let components = tarjan(&adjacency);
    if cycle::has_cycle(&components, &adjacency) {
        let mut members = Vec::new();
        let mut cycle_edges = Vec::new();
        for component in &components.items {
            if component.len() > 1
                || component.first().is_some_and(|node| {
                    adjacency
                        .get(*node)
                        .is_some_and(|targets| targets.contains(node))
                })
            {
                let ids: Vec<String> = component
                    .iter()
                    .filter_map(|node| operations.get(*node).map(|op| op.id.clone()))
                    .collect();
                members.extend(ids.clone());
                cycle_edges.extend(cycle::component_edges(
                    component,
                    &adjacency,
                    &edges,
                    &operations
                        .iter()
                        .map(|op| op.id.clone())
                        .collect::<Vec<_>>(),
                ));
            }
        }
        return Err(PlanError::Cycle {
            members,
            edges: cycle_edges,
        });
    }
    let Some(ordered) = order::order(&components, &adjacency, &operations) else {
        return Err(PlanError::Cycle {
            members: operations.iter().map(|op| op.id.clone()).collect(),
            edges: edges.clone(),
        });
    };
    let mut ordered_operations: Vec<Operation> = ordered
        .iter()
        .filter_map(|index| operations.get(*index).cloned())
        .collect();
    attach_reasons(&mut ordered_operations, &edges);
    let counts = PlanCounts {
        create: count_kind(&ordered_operations, OpKind::Create),
        update: count_kind(&ordered_operations, OpKind::Update),
        delete: count_kind(&ordered_operations, OpKind::Delete),
        edges: u32::try_from(edges.len()).unwrap_or(u32::MAX),
        trimmed: u32::try_from(trimmed.len()).unwrap_or(u32::MAX),
    };
    replay(&before.instance, &after.instance, &ordered_operations)?;
    Ok(Plan {
        ops: ordered_operations,
        edges,
        trimmed,
        counts,
        applicable: true,
    })
}

fn build_operations(before: &Instance, after: &Instance, bindings: &BindingSet) -> Vec<Operation> {
    let mut tables: BTreeSet<String> = before.tables.keys().cloned().collect();
    tables.extend(after.tables.keys().cloned());
    let mut operations = Vec::new();
    for table_name in tables {
        let before_table = before.tables.get(&table_name);
        let after_table = after.tables.get(&table_name);
        let rank = bindings
            .get(&table_name)
            .map_or(1000, |binding| binding.rank);
        let mut keys: BTreeSet<String> = BTreeSet::new();
        if let Some(table) = before_table {
            keys.extend(table.rows.keys().cloned());
        }
        if let Some(table) = after_table {
            keys.extend(table.rows.keys().cloned());
        }
        for key in keys {
            let before_row = before_table.and_then(|table| table.rows.get(&key)).cloned();
            let after_row = after_table.and_then(|table| table.rows.get(&key)).cloned();
            match (before_row, after_row) {
                (None, Some(after_row)) => operations.push(Operation {
                    id: operation_id("create", &table_name, &key),
                    kind: OpKind::Create,
                    phase: 1,
                    table: table_name.clone(),
                    key,
                    rank,
                    before: None,
                    after: Some(after_row),
                    delta: Vec::new(),
                    reason: None,
                }),
                (Some(before_row), None) => operations.push(Operation {
                    id: operation_id("delete", &table_name, &key),
                    kind: OpKind::Delete,
                    phase: 3,
                    table: table_name.clone(),
                    key,
                    rank,
                    before: Some(before_row),
                    after: None,
                    delta: Vec::new(),
                    reason: None,
                }),
                (Some(before_row), Some(after_row)) => {
                    let delta = field_delta(&before_row, &after_row);
                    if delta.is_empty() {
                        continue;
                    }
                    let phase = if bindings
                        .get(&table_name)
                        .is_some_and(|binding| is_detach(binding, &delta))
                    {
                        0
                    } else {
                        2
                    };
                    operations.push(Operation {
                        id: operation_id("update", &table_name, &key),
                        kind: OpKind::Update,
                        phase,
                        table: table_name.clone(),
                        key,
                        rank,
                        before: Some(before_row),
                        after: Some(after_row),
                        delta,
                        reason: None,
                    });
                }
                (None, None) => {}
            }
        }
    }
    operations
}

fn operation_id(kind: &str, table: &str, key: &str) -> String {
    if table.contains(['%', ':']) {
        // Only the table segment needs escaping. The key occupies the suffix.
        let table = table.replace('%', "%25").replace(':', "%3A");
        format!("{kind}:{table}:{key}")
    } else {
        format!("{kind}:{table}:{key}")
    }
}

fn is_detach(binding: &Binding, delta: &[FieldChange]) -> bool {
    if delta.is_empty() {
        return false;
    }
    delta.iter().all(|change| {
        let is_ref = binding
            .refs
            .iter()
            .any(|reference| reference.leaf == change.field);
        if !is_ref {
            return false;
        }
        match (&change.before, &change.after) {
            (Some(_), None) => true,
            (Some(FieldValue::Array(before)), Some(FieldValue::Array(after))) => {
                after.iter().all(|value| before.contains(value))
            }
            _ => false,
        }
    })
}

fn check_safety(
    before: &TargetRows<'_>,
    after: &TargetRows<'_>,
    after_instance: &Instance,
    bindings: &BindingSet,
    references: &References<'_>,
    operations: &[Operation],
) -> Result<(), PlanError> {
    for operation in operations {
        match operation.kind {
            OpKind::Delete => {
                let mut referrers = Vec::new();
                for binding in bindings.iter() {
                    let Some(table) = after_instance.table(&binding.table) else {
                        continue;
                    };
                    for row in table.rows.values() {
                        for reference in references.for_table(&binding.table) {
                            if reference.targets.iter().any(|target| {
                                target.table == operation.table
                                    && reference_values_for(binding, row, reference).iter().any(
                                        |value| {
                                            before
                                                .keys(*target, value)
                                                .any(|key| key == operation.key)
                                        },
                                    )
                            }) {
                                referrers.push(row.pointer.clone());
                            }
                        }
                    }
                }
                if !referrers.is_empty() {
                    return Err(PlanError::DeleteWhileReferenced {
                        target: operation.id.clone(),
                        referrers,
                    });
                }
            }
            OpKind::Create | OpKind::Update => {
                let Some(row) = &operation.after else {
                    continue;
                };
                let Some(binding) = bindings.get(&operation.table) else {
                    continue;
                };
                for reference in references.for_table(&operation.table) {
                    let values = reference_values_for(binding, row, reference);
                    let before_values = operation
                        .before
                        .as_ref()
                        .map(|row| reference_values_for(binding, row, reference))
                        .unwrap_or_default();
                    for value in values {
                        if operation.kind == OpKind::Update && before_values.contains(value) {
                            continue;
                        }
                        let matches = reference
                            .targets
                            .iter()
                            .filter(|target| after.keys(**target, value).next().is_some())
                            .count();
                        if matches == 0
                            && reference.source == RefSource::UnionMember
                            && !reference
                                .targets
                                .iter()
                                .any(|target| before.keys(*target, value).next().is_some())
                        {
                            continue;
                        }
                        if matches > 1 {
                            return Err(PlanError::Ambiguous {
                                at: format!("{}:{}", operation.table, operation.key),
                                message: format!(
                                    "reference `{value}` matches more than one target table"
                                ),
                            });
                        }
                        if matches == 0 {
                            return Err(PlanError::DanglingAfter {
                                source: operation.id.clone(),
                                target: format!(
                                    "{}:{value}",
                                    reference
                                        .targets
                                        .iter()
                                        .map(|target| target.table)
                                        .collect::<Vec<_>>()
                                        .join("|")
                                ),
                            });
                        }
                    }
                }
            }
        }
    }
    Ok(())
}

fn build_edges(
    before: &TargetRows<'_>,
    after: &TargetRows<'_>,
    bindings: &BindingSet,
    references: &References<'_>,
    operations: &[Operation],
) -> (Vec<Edge>, Vec<Edge>) {
    let mut edges = Vec::new();
    let mut trimmed = Vec::new();
    let by_row = operations
        .iter()
        .map(|operation| {
            (
                (operation.table.as_str(), operation.key.as_str()),
                operation,
            )
        })
        .collect();
    {
        let mut builder = EdgeBuilder {
            before,
            after,
            by_row,
            edges: &mut edges,
            trimmed: &mut trimmed,
        };
        for binding in bindings.iter() {
            let table_references = references.for_table(&binding.table);
            for operation in operations
                .iter()
                .filter(|operation| operation.table == binding.table)
            {
                match operation.kind {
                    OpKind::Create => {
                        if let Some(row) = &operation.after {
                            builder.create(binding, operation, row, table_references);
                        }
                    }
                    OpKind::Update => {
                        if let (Some(before_row), Some(after_row)) =
                            (&operation.before, &operation.after)
                        {
                            builder.update(
                                binding,
                                operation,
                                before_row,
                                after_row,
                                table_references,
                            );
                        }
                    }
                    OpKind::Delete => {
                        if let Some(row) = &operation.before {
                            builder.delete(binding, operation, row, table_references);
                        }
                    }
                }
            }
        }
    }
    (edges, trimmed)
}

struct EdgeBuilder<'a> {
    before: &'a TargetRows<'a>,
    after: &'a TargetRows<'a>,
    by_row: BTreeMap<(&'a str, &'a str), &'a Operation>,
    edges: &'a mut Vec<Edge>,
    trimmed: &'a mut Vec<Edge>,
}

impl EdgeBuilder<'_> {
    fn create(
        &mut self,
        binding: &Binding,
        operation: &Operation,
        row: &Row,
        references: &[Reference<'_>],
    ) {
        for reference in references {
            for value in reference_values_for(binding, row, reference) {
                for target in &reference.targets {
                    let table = target.table;
                    for key in self.after.keys(*target, value) {
                        if let Some(target_op) = self.by_row.get(&(table, key)) {
                            if target_op.id == operation.id
                                && reference.source != RefSource::Manifest
                            {
                                continue;
                            }
                            let reason = match target_op.kind {
                                OpKind::Create => {
                                    format!("{} references {value} in {table}", operation.table)
                                }
                                OpKind::Update => format!(
                                    "{} references updated {value} in {table}",
                                    operation.table
                                ),
                                OpKind::Delete => continue,
                            };
                            self.edges.push(Edge {
                                from: target_op.id.clone(),
                                to: operation.id.clone(),
                                reason,
                            });
                        } else {
                            self.trimmed.push(Edge {
                                from: operation_id("existing", table, key),
                                to: operation.id.clone(),
                                reason: format!("{value} already exists in {table}"),
                            });
                        }
                    }
                }
            }
        }
    }

    fn delete(
        &mut self,
        binding: &Binding,
        operation: &Operation,
        row: &Row,
        references: &[Reference<'_>],
    ) {
        for reference in references {
            for value in reference_values_for(binding, row, reference) {
                self.before_delete(operation, reference, value, || {
                    format!("{} references {value} before delete", binding.table)
                });
            }
        }
    }

    fn update(
        &mut self,
        binding: &Binding,
        operation: &Operation,
        before_row: &Row,
        after_row: &Row,
        references: &[Reference<'_>],
    ) {
        for reference in references {
            let before_values = reference_values_for(binding, before_row, reference);
            let after_values = reference_values_for(binding, after_row, reference);
            for value in after_values
                .iter()
                .filter(|value| !before_values.contains(value))
            {
                for target in &reference.targets {
                    for key in self.after.keys(*target, value) {
                        if let Some(target_op) = self.by_row.get(&(target.table, key))
                            && target_op.kind == OpKind::Create
                        {
                            self.edges.push(Edge {
                                from: target_op.id.clone(),
                                to: operation.id.clone(),
                                reason: format!("update adds reference {value}"),
                            });
                        } else {
                            self.trimmed.push(Edge {
                                from: format!("existing:{key}"),
                                to: operation.id.clone(),
                                reason: format!("{value} already exists"),
                            });
                        }
                    }
                }
            }
            for value in before_values
                .iter()
                .filter(|value| !after_values.contains(value))
            {
                self.before_delete(operation, reference, value, || {
                    format!("update removes reference {value} before delete")
                });
            }
        }
    }

    fn before_delete(
        &mut self,
        operation: &Operation,
        reference: &Reference<'_>,
        value: &str,
        reason: impl Fn() -> String,
    ) {
        for target in &reference.targets {
            for key in self.before.keys(*target, value) {
                if let Some(target_op) = self.by_row.get(&(target.table, key))
                    && target_op.kind == OpKind::Delete
                    && (target_op.id != operation.id || reference.source == RefSource::Manifest)
                {
                    self.edges.push(Edge {
                        from: operation.id.clone(),
                        to: target_op.id.clone(),
                        reason: reason(),
                    });
                }
            }
        }
    }
}

fn reference_values_for<'a>(
    binding: &Binding,
    row: &'a Row,
    reference: &Reference<'_>,
) -> &'a [String] {
    reference_values(binding, row, reference.leaf, reference.kind)
        .map_or(&[], ReferenceValues::values)
}

fn adjacency(
    operations: &[Operation],
    edges: &[Edge],
    index: &BTreeMap<String, usize>,
) -> Vec<Vec<usize>> {
    let mut adjacency = vec![Vec::new(); operations.len()];
    for edge in edges {
        let (Some(from), Some(to)) = (index.get(&edge.from), index.get(&edge.to)) else {
            continue;
        };
        if let Some(targets) = adjacency.get_mut(*from) {
            targets.push(*to);
        }
    }
    for targets in &mut adjacency {
        targets.sort_unstable();
        targets.dedup();
    }
    adjacency
}

fn attach_reasons(operations: &mut [Operation], edges: &[Edge]) {
    let mut incoming: BTreeMap<&str, &str> = BTreeMap::new();
    for edge in edges {
        incoming
            .entry(edge.to.as_str())
            .or_insert(edge.reason.as_str());
    }
    for operation in operations {
        if let Some(reason) = incoming.get(operation.id.as_str()) {
            operation.reason = Some((*reason).to_string());
        }
    }
}

fn count_kind(operations: &[Operation], kind: OpKind) -> u32 {
    u32::try_from(
        operations
            .iter()
            .filter(|operation| operation.kind == kind)
            .count(),
    )
    .unwrap_or(u32::MAX)
}

fn replay(before: &Instance, after: &Instance, operations: &[Operation]) -> Result<(), PlanError> {
    let mut state = before.clone();
    for operation in operations {
        match operation.kind {
            OpKind::Create => {
                let Some(row) = &operation.after else {
                    continue;
                };
                let table = state
                    .tables
                    .entry(operation.table.clone())
                    .or_insert_with(|| crate::instance::tree::Table {
                        name: operation.table.clone(),
                        rows: BTreeMap::new(),
                    });
                table.rows.insert(operation.key.clone(), row.clone());
            }
            OpKind::Update => {
                let Some(row) = &operation.after else {
                    continue;
                };
                if let Some(table) = state.tables.get_mut(&operation.table) {
                    table.rows.insert(operation.key.clone(), row.clone());
                }
            }
            OpKind::Delete => {
                if let Some(table) = state.tables.get_mut(&operation.table) {
                    table.rows.remove(&operation.key);
                }
            }
        }
    }
    if let Some((pointer, expected, actual)) = first_divergence(&state, after) {
        return Err(PlanError::NotConvergent {
            pointer,
            expected,
            actual,
        });
    }
    Ok(())
}

fn first_divergence(left: &Instance, right: &Instance) -> Option<(String, String, String)> {
    let mut tables: BTreeSet<&String> = left.tables.keys().collect();
    tables.extend(right.tables.keys());
    for table in tables {
        let left_rows = left
            .tables
            .get(table)
            .map(|table| &table.rows)
            .filter(|rows| !rows.is_empty());
        let right_rows = right
            .tables
            .get(table)
            .map(|table| &table.rows)
            .filter(|rows| !rows.is_empty());
        match (left_rows, right_rows) {
            (None, None) => {}
            (Some(rows), None) => {
                if let Some((key, _)) = rows.iter().next() {
                    return Some((
                        format!("/{table}/{key}"),
                        "absent".to_string(),
                        "present".to_string(),
                    ));
                }
            }
            (None, Some(rows)) => {
                if let Some((key, _)) = rows.iter().next() {
                    return Some((
                        format!("/{table}/{key}"),
                        "present".to_string(),
                        "absent".to_string(),
                    ));
                }
            }
            (Some(left_rows), Some(right_rows)) => {
                let mut keys: BTreeSet<&String> = left_rows.keys().collect();
                keys.extend(right_rows.keys());
                for key in keys {
                    match (left_rows.get(key), right_rows.get(key)) {
                        (None, Some(_)) => {
                            return Some((
                                format!("/{table}/{key}"),
                                "present".to_string(),
                                "absent".to_string(),
                            ));
                        }
                        (Some(_), None) => {
                            return Some((
                                format!("/{table}/{key}"),
                                "absent".to_string(),
                                "present".to_string(),
                            ));
                        }
                        (Some(left_row), Some(right_row)) => {
                            let mut fields: BTreeSet<&String> = left_row.fields.keys().collect();
                            fields.extend(right_row.fields.keys());
                            for field in fields {
                                if left_row.fields.get(field) != right_row.fields.get(field) {
                                    return Some((
                                        format!("/{table}/{key}/{field}"),
                                        format!("{:?}", right_row.fields.get(field)),
                                        format!("{:?}", left_row.fields.get(field)),
                                    ));
                                }
                            }
                        }
                        (None, None) => {}
                    }
                }
            }
        }
    }
    None
}

/// The list node a binding targets, when the schema is available.
pub fn binding_list(schema: &Schema, binding: &Binding) -> Option<u32> {
    schema.find_display(&binding.schema_path).ok()
}

/// A field's mapped leaf, when the schema is available.
pub fn field_leaf(schema: &Schema, binding: &Binding, field: &str) -> Option<u32> {
    let list = binding_list(schema, binding)?;
    binding
        .fields
        .get(field)
        .and_then(|leaf| find_leaf_under(schema, list, leaf))
}
