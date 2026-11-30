//! Diff planning between two config_db snapshots.

pub mod cycle;
pub mod graph;
pub mod model;
pub mod order;
pub mod plan;
mod refs;

pub use model::{Edge, FieldChange, MAX_PLAN_OPS, OpKind, Operation, Plan, PlanCounts, PlanError};
pub use plan::{diff, field_leaf};
