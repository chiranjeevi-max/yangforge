//! A hand-written JSON reader with a byte span per value.
//!
//! A general-purpose JSON parser discards the two facts validation needs: where
//! each value starts, and whether an object repeats a name. This reader keeps
//! both, refuses duplicate names at the second occurrence, and reports every
//! failure with an RFC 6901 pointer and a span.

pub mod pointer;
pub mod reader;
pub mod value;
pub(crate) mod writer;

pub use pointer::{escape_token, join_pointer};
pub use reader::{JsonError, JsonErrorCode, JsonLimits, parse};
pub use value::{JsonDoc, JsonKind, JsonMember, JsonValue};
