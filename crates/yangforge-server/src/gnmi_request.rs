//! One JSON-to-gNMI request decoder for the HTTP server and the CLI.
//!
//! Both callers accept the same Set body. Keeping the shape here means a
//! grammar or pointer change cannot land on only one side.

use crate::error::ApiError;
use serde_json::Value;
use yangforge_core::gnmi::{GnmiPath, SetRequest, SetUpdate, SetValue, parse_path};

/// Parses a path string or array at `field`.
pub fn parse_paths(value: Option<&Value>, field: &str) -> Result<Vec<GnmiPath>, ApiError> {
    let mut out = Vec::new();
    match value {
        None | Some(Value::Null) => {}
        Some(Value::String(text)) => out.push(parse_one_at(text, &format!("/{field}"))?),
        Some(Value::Array(items)) => {
            for (index, item) in items.iter().enumerate() {
                let Some(text) = item.as_str() else {
                    return Err(ApiError::invalid("a path array must contain strings"));
                };
                out.push(parse_one_at(text, &format!("/{field}/{index}"))?);
            }
        }
        Some(_) => return Err(ApiError::invalid("`path` must be a string or array")),
    }
    Ok(out)
}

/// Parses a `replace` or `update` array at `field`.
pub fn parse_updates(value: Option<&Value>, field: &str) -> Result<Vec<SetUpdate>, ApiError> {
    let Some(value) = value else {
        return Ok(Vec::new());
    };
    if value.is_null() {
        return Ok(Vec::new());
    }
    let Some(items) = value.as_array() else {
        return Err(ApiError::invalid("`replace` and `update` must be arrays"));
    };
    let mut out = Vec::new();
    for (index, item) in items.iter().enumerate() {
        let Some(path) = item.get("path").and_then(Value::as_str) else {
            return Err(ApiError::invalid(format!(
                "operand {index} needs a string `path`"
            )));
        };
        let Some(value) = item.get("value") else {
            return Err(ApiError::invalid(format!(
                "operand {index} needs a `value`"
            )));
        };
        out.push(SetUpdate {
            path: parse_one_at(path, &format!("/{field}/{index}/path"))?,
            value: set_value(value),
        });
    }
    Ok(out)
}

/// Decodes one JSON value into a Set value.
pub fn set_value(value: &Value) -> SetValue {
    match value {
        Value::Null => SetValue::Null,
        Value::Bool(flag) => SetValue::Boolean(*flag),
        Value::Number(number) => SetValue::Number(number.to_string()),
        Value::String(text) => SetValue::String(text.clone()),
        Value::Array(items) => SetValue::Array(items.iter().map(set_value).collect()),
        Value::Object(map) => SetValue::Object(
            map.iter()
                .map(|(name, value)| (name.clone(), set_value(value)))
                .collect(),
        ),
    }
}

/// Parses a whole Set body, refusing an empty request.
pub fn parse_set_request(body: &Value) -> Result<SetRequest, ApiError> {
    let request = SetRequest {
        delete: parse_paths(body.get("delete"), "delete")?,
        replace: parse_updates(body.get("replace"), "replace")?,
        update: parse_updates(body.get("update"), "update")?,
    };
    if request.delete.is_empty() && request.replace.is_empty() && request.update.is_empty() {
        return Err(ApiError::invalid("Set has no delete, replace, or update"));
    }
    Ok(request)
}

fn parse_one_at(text: &str, pointer: &str) -> Result<GnmiPath, ApiError> {
    parse_path(text).map_err(|error| {
        ApiError::invalid(error.to_string()).with_details(serde_json::json!({
            "class": error.class,
            "offset": error.offset,
            "pointer": pointer,
        }))
    })
}
