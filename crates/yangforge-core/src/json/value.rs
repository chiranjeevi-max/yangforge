//! JSON values with source spans.

use crate::span::Span;

/// One object member, keeping the name span for duplicate diagnostics.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JsonMember {
    /// Decoded member name.
    pub name: String,
    /// Span of the quoted name.
    pub name_span: Span,
    /// Member value.
    pub value: JsonValue,
}

/// The kind and payload of one JSON value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JsonKind {
    /// `null`.
    Null,
    /// `true` or `false`.
    Bool(bool),
    /// A number, preserved exactly as written.
    Number(String),
    /// A decoded string.
    String(String),
    /// An array in source order.
    Array(Vec<JsonValue>),
    /// An object in source order.
    Object(Vec<JsonMember>),
}

/// One JSON value and its span.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JsonValue {
    /// The value.
    pub kind: JsonKind,
    /// Byte span from the first byte through the last byte of the value.
    pub span: Span,
}

impl JsonValue {
    /// The object members, when this is an object.
    pub fn as_object(&self) -> Option<&[JsonMember]> {
        match &self.kind {
            JsonKind::Object(members) => Some(members),
            _ => None,
        }
    }

    /// The array elements, when this is an array.
    pub fn as_array(&self) -> Option<&[JsonValue]> {
        match &self.kind {
            JsonKind::Array(items) => Some(items),
            _ => None,
        }
    }

    /// The string value, when this is a string.
    pub fn as_str(&self) -> Option<&str> {
        match &self.kind {
            JsonKind::String(text) => Some(text),
            _ => None,
        }
    }

    /// A member by name; the reader has already refused duplicates.
    pub fn get(&self, name: &str) -> Option<&JsonValue> {
        self.as_object()?
            .iter()
            .find(|member| member.name == name)
            .map(|member| &member.value)
    }

    /// A short stable name used in diagnostics.
    pub const fn type_name(&self) -> &'static str {
        match self.kind {
            JsonKind::Null => "null",
            JsonKind::Bool(_) => "boolean",
            JsonKind::Number(_) => "number",
            JsonKind::String(_) => "string",
            JsonKind::Array(_) => "array",
            JsonKind::Object(_) => "object",
        }
    }
}

/// A parsed document and the source text its spans index.
#[derive(Debug, Clone)]
pub struct JsonDoc {
    /// Source label used in diagnostics.
    pub source: String,
    /// The document text.
    pub text: String,
    /// The root value.
    pub root: JsonValue,
}
