//! One config_db field value.

/// A field value: a scalar string or an array of strings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FieldValue {
    /// One string.
    Scalar(String),
    /// An array of strings in source order.
    Array(Vec<String>),
}

impl FieldValue {
    /// The scalar value, when this is not an array.
    pub fn scalar(&self) -> Option<&str> {
        match self {
            Self::Scalar(value) => Some(value),
            Self::Array(_) => None,
        }
    }

    /// The array elements, when this is an array.
    pub fn array(&self) -> Option<&[String]> {
        match self {
            Self::Scalar(_) => None,
            Self::Array(values) => Some(values),
        }
    }

    /// Every element, treating a scalar as one element.
    pub fn elements(&self) -> Vec<&str> {
        match self {
            Self::Scalar(value) => vec![value.as_str()],
            Self::Array(values) => values.iter().map(String::as_str).collect(),
        }
    }
}
