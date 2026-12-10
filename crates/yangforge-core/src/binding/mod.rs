//! Binding manifests: the checked-in mapping from a config_db table to a YANG
//! list, its key shape, field names, constraint overlays, and references.

pub mod manifest;
pub(crate) mod references;
pub mod sonic;

pub use manifest::{
    Binding, BindingError, BindingSet, ConstraintSpec, FieldKind, KeySpec, RefKind, RefSpec,
    binding_json, find_leaf_under, parse_binding,
};
pub use sonic::{TABLE_RANKS, builtin};
