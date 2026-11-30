//! XPath subset integration tests.

// Test bodies use expect() and panic!() to fail with a useful message; the
// production panic-free rule is enforced by scripts/check-no-panics.sh, which
// excludes tests.
#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

use yangforge_core::schema::xpath::{XPathSupport, support};

#[test]
fn the_evaluated_core_is_supported() {
    for expression in [
        "../config/enabled = 'true'",
        "not(../name)",
        "count(../interface) > 0",
        "a/b/c and (d or e)",
        "/if:interfaces/interface[name = 'eth0']",
        "../../x != 5",
        "current()",
    ] {
        assert_eq!(support(expression), XPathSupport::Supported, "{expression}");
    }
}

#[test]
fn functions_and_paths_outside_the_evaluator_are_unsupported() {
    for expression in [
        "derived-from(../type, 'x')",
        "deref(../a)/../b",
        "enum-value(../mode) = 1",
        "bit-is-set(../flags, 'up')",
        "../../../../../x",
        "../a[k > 'v']",
    ] {
        assert!(
            matches!(support(expression), XPathSupport::Unsupported(_)),
            "{expression}"
        );
    }
}
