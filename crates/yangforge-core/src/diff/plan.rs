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
    let (mut edges, mut trimmed) = Dependencies::build(
        schema,
        bindings,
        &before.instance,
        &after.instance,
        &operations,
    )?;
    let index: BTreeMap<String, usize> = operations
        .iter()
        .enumerate()
        .map(|(index, operation)| (operation.id.clone(), index))
        .collect();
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

fn membership(values: &[String]) -> impl Fn(&String) -> bool {
    let index = (values.len() > 1).then(|| values.iter().collect::<BTreeSet<_>>());
    move |value| match &index {
        Some(set) => set.contains(value),
        None => values.contains(value),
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
                after.iter().all(membership(before))
            }
            _ => false,
        }
    })
}

struct Dependencies<'a> {
    before: TargetRows<'a>,
    after: TargetRows<'a>,
    operations: BTreeMap<(&'a str, &'a str), &'a Operation>,
    referrers: BTreeMap<&'a str, Vec<&'a str>>,
    edges: Vec<Edge>,
    trimmed: Vec<Edge>,
}

impl<'a> Dependencies<'a> {
    fn build(
        schema: &'a Schema,
        bindings: &BindingSet,
        before: &'a Instance,
        after: &'a Instance,
        operations: &'a [Operation],
    ) -> Result<(Vec<Edge>, Vec<Edge>), PlanError> {
        let references = References::new(schema, bindings);
        let mut dependencies = Self {
            before: TargetRows::new(schema, before, &references)?,
            after: TargetRows::new(schema, after, &references)?,
            operations: operations
                .iter()
                .map(|op| ((op.table.as_str(), op.key.as_str()), op))
                .collect(),
            referrers: BTreeMap::new(),
            edges: Vec::new(),
            trimmed: Vec::new(),
        };
        let has_deletes = operations.iter().any(|op| op.kind == OpKind::Delete);
        for binding in bindings.iter() {
            let Some(table) = after.table(&binding.table) else {
                continue;
            };
            let refs = references.for_table(&binding.table);
            if refs.is_empty() {
                continue;
            }
            for (key, row) in &table.rows {
                let op = dependencies
                    .operations
                    .get(&(binding.table.as_str(), key.as_str()))
                    .copied();
                for reference in refs {
                    // A second matching table can appear even when the source row is unchanged.
                    if op.is_some() || has_deletes || reference.targets.len() > 1 {
                        dependencies.check_row(binding, reference, row, op, has_deletes)?;
                    }
                }
            }
        }
        for op in operations {
            if let Some(referrers) = dependencies.referrers.remove(op.id.as_str()) {
                return Err(PlanError::DeleteWhileReferenced {
                    target: op.id.clone(),
                    referrers: referrers.into_iter().map(str::to_owned).collect(),
                });
            }
            if let Some(old) = &op.before
                && let Some(binding) = bindings.get(&op.table)
            {
                for reference in references.for_table(&op.table) {
                    dependencies.removed(binding, reference, op, old);
                }
            }
        }
        Ok((dependencies.edges, dependencies.trimmed))
    }

    fn check_row(
        &mut self,
        binding: &Binding,
        reference: &Reference<'_>,
        row: &'a Row,
        op: Option<&Operation>,
        has_deletes: bool,
    ) -> Result<(), PlanError> {
        let previous = op
            .and_then(|op| op.before.as_ref())
            .map(|old| reference_values_for(binding, old, reference))
            .unwrap_or_default();
        let retained = membership(previous);
        for value in reference_values_for(binding, row, reference) {
            if has_deletes {
                self.record_referrers(reference, value, &row.pointer);
            }
            let matched = {
                let mut matches = self.after.matches(reference, value);
                let first = matches.next();
                if matches.next().is_some() {
                    return Err(PlanError::Ambiguous {
                        at: format!("{}:{}", binding.table, row.key_text),
                        message: format!("reference `{value}` matches more than one target table"),
                    });
                }
                first
            };
            let Some(op) = op.filter(|_| !retained(value)) else {
                continue;
            };
            if let Some((table, key)) = matched {
                self.added(op, reference.source, table, key, value);
            } else if reference.source != RefSource::UnionMember
                || self.before.matches(reference, value).next().is_some()
            {
                let tables = reference
                    .targets
                    .iter()
                    .map(|target| target.table)
                    .collect::<Vec<_>>()
                    .join("|");
                return Err(PlanError::DanglingAfter {
                    source: op.id.clone(),
                    target: format!("{tables}:{value}"),
                });
            }
        }
        Ok(())
    }

    fn record_referrers(&mut self, reference: &Reference<'_>, value: &str, pointer: &'a str) {
        for target in self.before.matches(reference, value) {
            if let Some(deleted) = self.operations.get(&target)
                && deleted.kind == OpKind::Delete
            {
                let rows = self.referrers.entry(&deleted.id).or_default();
                if rows.last().copied() != Some(pointer) {
                    rows.push(pointer);
                }
            }
        }
    }

    fn added(&mut self, op: &Operation, source: RefSource, table: &str, key: &str, value: &str) {
        let Some(target) = self.operations.get(&(table, key)) else {
            self.trim_existing(op, table, key, value);
            return;
        };
        if op.kind == OpKind::Create && target.id == op.id && source != RefSource::Manifest {
            return;
        }
        let reason = match (op.kind, target.kind) {
            (OpKind::Create, OpKind::Create) => {
                format!("{} references {value} in {table}", op.table)
            }
            (OpKind::Create, OpKind::Update) => {
                format!("{} references updated {value} in {table}", op.table)
            }
            (OpKind::Update, OpKind::Create) => format!("update adds reference {value}"),
            _ => {
                self.trim_existing(op, table, key, value);
                return;
            }
        };
        self.edges.push(Edge {
            from: target.id.clone(),
            to: op.id.clone(),
            reason,
        });
    }

    fn removed(&mut self, binding: &Binding, reference: &Reference<'_>, op: &Operation, old: &Row) {
        let remaining = op
            .after
            .as_ref()
            .map(|row| reference_values_for(binding, row, reference))
            .unwrap_or_default();
        let retained = membership(remaining);
        for value in reference_values_for(binding, old, reference) {
            if retained(value) {
                continue;
            }
            self.before_delete(op, reference, value, || match op.kind {
                OpKind::Delete => format!("{} references {value} before delete", binding.table),
                _ => format!("update removes reference {value} before delete"),
            });
        }
    }

    fn trim_existing(&mut self, operation: &Operation, table: &str, key: &str, value: &str) {
        self.trimmed.push(Edge {
            from: operation_id("existing", table, key),
            to: operation.id.clone(),
            reason: format!("{value} already exists in {table}"),
        });
    }

    fn before_delete(
        &mut self,
        operation: &Operation,
        reference: &Reference<'_>,
        value: &str,
        reason: impl Fn() -> String,
    ) {
        for target in self.before.matches(reference, value) {
            if let Some(target_op) = self.operations.get(&target)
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
