//! Pure YANG 1.1 compiler core.
//!
//! The crate lexes, parses, and prints YANG 1.1 module text. It performs no
//! I/O, reads no clock, forbids unsafe code, and has no panic path outside
//! `#[cfg(test)]`: a malformed module becomes a [`Diagnostic`] with a byte
//! span, a 1-based line, and a 1-based column.
//!
//! The syntax layer is the first stage of the pipeline described in
//! `ARCHITECTURE.md`: lexer, parser, AST, resolver, schema, validator, diff,
//! and gNMI. This release contains the syntax layer and the statement table
//! that the resolver will consume.

#![forbid(unsafe_code)]

pub mod binding;
pub mod configdb;
pub mod diff;
pub mod error;
pub mod gnmi;
pub mod instance;
pub mod json;
pub mod limits;
pub mod resolve;
pub mod schema;
pub mod span;
pub mod syntax;
pub mod validate;

pub use binding::{
    Binding, BindingError, BindingSet, ConstraintSpec, FieldKind, KeySpec, RefKind, RefSpec,
};
pub use configdb::{Coverage, Projected, ProjectionIssue, ProjectionKind, SnapshotError, project};
pub use diff::{
    Edge, FieldChange, MAX_PLAN_OPS, OpKind, Operation, Plan, PlanCounts, PlanError, diff,
};
pub use error::{DiagCode, Diagnostic, Severity};
pub use instance::{FieldValue, Instance, Row, Table};
pub use limits::{
    MAX_ARGUMENT_BYTES, MAX_CONFIG_DB_ROWS, MAX_DIAGNOSTICS_PER_COMPILE,
    MAX_DIAGNOSTICS_PER_MODULE, MAX_IDENTIFIER_BYTES, MAX_LOAD_BYTES, MAX_MODULE_BYTES,
    MAX_MODULES_PER_LOAD, MAX_SCHEMA_NODES, MAX_STATEMENT_DEPTH, MAX_STATEMENTS_PER_COMPILE,
    MAX_STATEMENTS_PER_MODULE,
};
pub use resolve::{CompileError, CompileOptions, Compiled, LoadUnit, compile};
pub use schema::node::{NO_NODE, NO_TYPE, Node, NodeKind};
pub use schema::pattern::{Match, Pattern};
pub use schema::types::{BaseType, Interval, TypeDef, TypeError, Value};
pub use schema::{
    Constraint, ConstraintKind, ExcludedPath, FeatureDef, IdentityDef, LookupError, ModuleInfo,
    Schema, Unverifiable,
};
pub use span::{Position, Span, position_at};
pub use syntax::{
    ArgRule, BodyRule, Context, Definition, Diagnostics, Import, Include, Keyword, LexError, Lexer,
    MaxOccurs, Module, ModuleKind, ParseFailure, ParseReport, QuoteStyle, Quoted, Revision, Spec,
    Statement, Token, TokenKind, Walk, ast_digest, escape_argument, normalize_double,
    normalize_single, parse_module, parse_module_bytes, print_module, spec,
    validate_double_escapes,
};
pub use validate::{Finding, FindingClass, Findings, Summary, ValidationReport};
