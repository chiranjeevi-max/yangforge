//! JSON reader integration tests.

// Test bodies use expect() and panic!() to fail with a useful message; the
// production panic-free rule is enforced by scripts/check-no-panics.sh, which
// excludes tests.
#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

use yangforge_core::json::{JsonErrorCode, parse};

#[test]
fn values_keep_spans_and_duplicate_names_fail_closed() {
    let doc = parse("t.json", br#"{"a": {"b": "c"}}"#);
    assert!(doc.is_ok());
    let Ok(doc) = doc else { return };
    let Some(a) = doc.root.get("a") else { return };
    let Some(b) = a.get("b") else { return };
    assert_eq!(b.as_str(), Some("c"));
    assert_eq!(b.span.line, 1);
    assert_eq!(b.span.column, 13);

    let error = parse("t.json", br#"{"a": 1, "a": 2}"#);
    assert!(error.is_err());
    let Err(error) = error else { return };
    assert_eq!(error.code, JsonErrorCode::DuplicateKey);
    assert_eq!(error.pointer, "/a");
    assert_eq!(error.span.column, 10);
}

#[test]
fn depth_and_trailing_data_are_refused() {
    let mut nested = String::new();
    for _ in 0..66 {
        nested.push('[');
    }
    nested.push('0');
    for _ in 0..66 {
        nested.push(']');
    }
    let error = parse("deep.json", nested.as_bytes());
    assert!(error.is_err());
    let Err(error) = error else { return };
    assert_eq!(error.code, JsonErrorCode::Depth);

    let trailing = parse("t.json", b"{} x");
    assert!(trailing.is_err());
    let Err(trailing) = trailing else { return };
    assert_eq!(trailing.code, JsonErrorCode::TrailingData);
}

#[test]
fn pointer_tokens_escape_tilde_and_slash() {
    let error = parse("t.json", br#"{"a/b~c": 1, "a/b~c": 2}"#);
    assert!(error.is_err());
    let Err(error) = error else { return };
    assert_eq!(error.pointer, "/a~1b~0c");
}
