//! JSON rendering shared by the HTTP routes and the offline commands.

use serde_json::{Value, json};
use yangforge_core::gnmi::{EventValue, Rendered, StoreValue, Update};

/// Encodes a Get update with its schema cardinality.
pub fn update_value(update: &Update) -> Value {
    if update.is_list {
        Value::Array(update.values.iter().map(rendered_json).collect())
    } else {
        update
            .values
            .first()
            .map(rendered_json)
            .unwrap_or(Value::Null)
    }
}

/// Encodes a subscription event value.
pub fn event_value(value: &EventValue) -> Value {
    match value {
        EventValue::Scalar(one) => rendered_json(one),
        EventValue::List(items) => Value::Array(items.iter().map(rendered_json).collect()),
    }
}

fn rendered_json(value: &Rendered) -> Value {
    match value {
        Rendered::String(text) => json!(text),
        Rendered::Number(number) => json!(number),
        Rendered::Boolean(flag) => json!(flag),
        Rendered::Empty => json!([null]),
    }
}

/// Encodes the lexical value of a datastore entry or Set change.
pub fn store_value_json(value: &StoreValue) -> Value {
    match value {
        StoreValue::Scalar(text) => json!(text),
        StoreValue::List(values) => json!(values),
    }
}
