//! config_db validation against a compiled schema and its binding manifests.

pub mod cidr;
pub mod findings;
pub mod mac;
mod references;
pub mod report;
pub mod rules;
mod sonic;
pub(crate) mod xpath_context;

pub use findings::{
    ConstraintSource, Finding, FindingBuilder, FindingClass, Findings, MAX_FINDINGS,
};
pub use report::{Summary, ValidationReport};
pub use rules::validate;
