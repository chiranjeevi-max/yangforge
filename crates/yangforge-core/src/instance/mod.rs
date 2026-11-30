//! The projected config_db instance: tables, rows, and fields.

pub mod tree;
pub mod value;

pub use tree::{Instance, Row, Table};
pub use value::FieldValue;
