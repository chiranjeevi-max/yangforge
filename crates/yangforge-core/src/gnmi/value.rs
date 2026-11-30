//! Typed datastore values and their gNMI JSON rendering.

use crate::schema::Schema;
use crate::schema::types::{BaseType, TypeDef, TypeError, Value};

/// A value stored for one leaf or leaf-list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreValue {
    /// One lexical value.
    Scalar(String),
    /// A leaf-list's lexical values in order.
    List(Vec<String>),
}

impl StoreValue {
    /// The scalar text, when this is not a list.
    pub fn scalar(&self) -> Option<&str> {
        match self {
            Self::Scalar(value) => Some(value),
            Self::List(_) => None,
        }
    }

    /// All lexical values.
    pub fn values(&self) -> Vec<&str> {
        match self {
            Self::Scalar(value) => vec![value.as_str()],
            Self::List(values) => values.iter().map(String::as_str).collect(),
        }
    }

    /// A compact size estimate for subscription bounds.
    pub fn byte_len(&self) -> usize {
        match self {
            Self::Scalar(value) => value.len(),
            Self::List(values) => values.iter().map(String::len).sum(),
        }
    }
}

/// A value ready for JSON rendering under RFC 7951 rules.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Rendered {
    /// A JSON string.
    String(String),
    /// A JSON number.
    Number(i128),
    /// A JSON boolean.
    Boolean(bool),
    /// The `empty` type, encoded as `[null]`.
    Empty,
}

impl Rendered {
    /// A stable display form for tables and SSE diffs.
    pub fn display(&self) -> String {
        match self {
            Self::String(value) => value.clone(),
            Self::Number(value) => value.to_string(),
            Self::Boolean(true) => "true".to_string(),
            Self::Boolean(false) => "false".to_string(),
            Self::Empty => "null".to_string(),
        }
    }
}

/// Renders one lexical value under its schema type.
pub fn render_scalar(type_def: Option<&TypeDef>, types: &[TypeDef], text: &str) -> Rendered {
    let Some(type_def) = type_def else {
        return Rendered::String(text.to_string());
    };
    if matches!(type_def.base, BaseType::Leafref | BaseType::Union) {
        return Rendered::String(text.to_string());
    }
    match type_def.parse(text, types) {
        Ok(Value::Number(value)) => match type_def.base {
            BaseType::Int8
            | BaseType::Int16
            | BaseType::Int32
            | BaseType::Uint8
            | BaseType::Uint16
            | BaseType::Uint32 => Rendered::Number(value),
            BaseType::Int64 | BaseType::Uint64 | BaseType::Decimal64 => Rendered::String(
                crate::schema::types::canonical_decimal(value, type_def.fraction_digits),
            ),
            _ => Rendered::String(text.to_string()),
        },
        Ok(Value::Boolean(value)) => Rendered::Boolean(value),
        Ok(Value::Empty) => Rendered::Empty,
        Ok(_) => Rendered::String(text.to_string()),
        Err(TypeError::Unsupported { .. }) => Rendered::String(text.to_string()),
        Err(_) => Rendered::String(text.to_string()),
    }
}

/// Renders a stored value. A leaf-list produces one entry per element.
pub fn render_store_value(schema: &Schema, node: u32, value: &StoreValue) -> Vec<Rendered> {
    let type_def = schema.type_of(node);
    value
        .values()
        .into_iter()
        .map(|text| render_scalar(type_def, &schema.types, text))
        .collect()
}

/// Maps a type failure to its finding class.
pub fn type_error_class(error: &TypeError) -> &'static str {
    error.class()
}

#[cfg(test)]
mod tests {
    use super::{Rendered, render_scalar};
    use crate::schema::types::TypeDef;
    use crate::span::Span;

    #[test]
    fn int32_renders_as_a_number() {
        let builtin =
            TypeDef::builtin(crate::schema::types::BaseType::Int32, Span::new(0, 1, 1, 1));
        let rendered = render_scalar(Some(&builtin), std::slice::from_ref(&builtin), "42");
        assert_eq!(rendered, Rendered::Number(42));
    }

    #[test]
    fn uint64_renders_as_a_string() {
        let builtin = TypeDef::builtin(
            crate::schema::types::BaseType::Uint64,
            Span::new(0, 1, 1, 1),
        );
        assert_eq!(
            render_scalar(
                Some(&builtin),
                std::slice::from_ref(&builtin),
                "18446744073709551615",
            ),
            Rendered::String("18446744073709551615".to_string())
        );
    }
}
