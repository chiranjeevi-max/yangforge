//! Diff operations and plan model.

use crate::instance::tree::Row;
use crate::instance::value::FieldValue;
use std::collections::BTreeMap;

/// One operation kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum OpKind {
    /// The row exists only in the after snapshot.
    Create,
    /// The row exists in both with a non-empty delta.
    Update,
    /// The row exists only in the before snapshot.
    Delete,
}

impl OpKind {
    /// Stable lower-case name.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Create => "create",
            Self::Update => "update",
            Self::Delete => "delete",
        }
    }

    /// Ordering phase.
    pub const fn phase(self) -> u8 {
        match self {
            Self::Create => 1,
            Self::Update => 2,
            Self::Delete => 3,
        }
    }
}

/// One field change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldChange {
    /// Field name.
    pub field: String,
    /// Before value.
    pub before: Option<FieldValue>,
    /// After value.
    pub after: Option<FieldValue>,
}

/// One plan operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Operation {
    /// Stable id: `kind:table:key`.
    pub id: String,
    /// Operation kind.
    pub kind: OpKind,
    /// Phase used as the first tie-break.
    pub phase: u8,
    /// Table name.
    pub table: String,
    /// Canonical key.
    pub key: String,
    /// Table rank.
    pub rank: u32,
    /// Before row, for update and delete.
    pub before: Option<Row>,
    /// After row, for create and update.
    pub after: Option<Row>,
    /// Field-level delta.
    pub delta: Vec<FieldChange>,
    /// Why this operation follows another, when an edge placed it.
    pub reason: Option<String>,
}

impl Operation {
    /// Sort key: phase, table rank, key bytes, field.
    pub fn sort_key(&self) -> (u8, u32, String, String) {
        (self.phase, self.rank, self.key.clone(), String::new())
    }
}

/// One dependency edge.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edge {
    /// Source operation.
    pub from: String,
    /// Target operation.
    pub to: String,
    /// Human-readable reason.
    pub reason: String,
}

/// Counts in a plan.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PlanCounts {
    /// Created rows.
    pub create: u32,
    /// Updated rows.
    pub update: u32,
    /// Deleted rows.
    pub delete: u32,
    /// Edges before trimming.
    pub edges: u32,
    /// Edges trimmed as satisfied by the existing state.
    pub trimmed: u32,
}

/// A plan that passed ordering and replay.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    /// Operations in application order.
    pub ops: Vec<Operation>,
    /// Edges that placed operations.
    pub edges: Vec<Edge>,
    /// Edges removed as satisfied by the existing state.
    pub trimmed: Vec<Edge>,
    /// Counts.
    pub counts: PlanCounts,
    /// Always true for a returned plan; a non-convergent plan is an error.
    pub applicable: bool,
}

/// Why a plan cannot be produced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlanError {
    /// The operation count exceeds 10,000.
    TooLarge {
        /// Exact count.
        count: u64,
    },
    /// One identity is ambiguous.
    Ambiguous {
        /// Pointer or identity.
        at: String,
        /// Reason.
        message: String,
    },
    /// A dependency cycle remains after trimming.
    Cycle {
        /// Member operation ids.
        members: Vec<String>,
        /// Edges inside the component.
        edges: Vec<Edge>,
    },
    /// A delete would leave a reference behind.
    DeleteWhileReferenced {
        /// Target operation.
        target: String,
        /// Referring rows.
        referrers: Vec<String>,
    },
    /// A created row references a target that exists in neither snapshot.
    DanglingAfter {
        /// Source operation.
        source: String,
        /// Missing target.
        target: String,
    },
    /// Replay did not reproduce the after snapshot.
    NotConvergent {
        /// First divergent pointer.
        pointer: String,
        /// Expected value.
        expected: String,
        /// Actual value.
        actual: String,
    },
    /// The input could not be projected.
    InvalidInput {
        /// Pointer.
        pointer: String,
        /// Reason.
        message: String,
    },
    /// The input exceeds a documented config_db bound.
    LimitExceeded {
        /// Pointer.
        pointer: String,
        /// Reason, including the exact count.
        message: String,
    },
}

impl std::fmt::Display for PlanError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TooLarge { count } => {
                write!(formatter, "plan_too_large: {count} operations")
            }
            Self::Ambiguous { at, message } => {
                write!(formatter, "plan_ambiguous at `{at}`: {message}")
            }
            Self::Cycle { members, .. } => {
                write!(formatter, "plan_cycle: {}", members.join(", "))
            }
            Self::DeleteWhileReferenced { target, referrers } => write!(
                formatter,
                "delete_while_referenced: {target} is referenced by {}",
                referrers.join(", ")
            ),
            Self::DanglingAfter { source, target } => {
                write!(formatter, "dangling_after: {source} references {target}")
            }
            Self::NotConvergent {
                pointer,
                expected,
                actual,
            } => write!(
                formatter,
                "plan_not_convergent at {pointer}: expected {expected}, found {actual}"
            ),
            Self::InvalidInput { pointer, message } => {
                write!(formatter, "invalid_input at `{pointer}`: {message}")
            }
            Self::LimitExceeded { pointer, message } => {
                write!(formatter, "limit_exceeded at `{pointer}`: {message}")
            }
        }
    }
}

impl std::error::Error for PlanError {}

/// Plan limits.
pub const MAX_PLAN_OPS: u64 = 10_000;

/// Semantic difference of one row.
pub fn field_delta(before: &Row, after: &Row) -> Vec<FieldChange> {
    let mut fields: BTreeMap<String, ()> = BTreeMap::new();
    for field in before.fields.keys() {
        fields.insert(field.clone(), ());
    }
    for field in after.fields.keys() {
        fields.insert(field.clone(), ());
    }
    let mut delta = Vec::new();
    for field in fields.keys() {
        let before_value = before.fields.get(field).cloned();
        let after_value = after.fields.get(field).cloned();
        if before_value != after_value {
            delta.push(FieldChange {
                field: field.clone(),
                before: before_value,
                after: after_value,
            });
        }
    }
    delta
}
