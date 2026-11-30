// Test bodies use expect() and panic!() to fail with a useful message; the
// production panic-free rule is enforced by scripts/check-no-panics.sh, which
// excludes tests.
#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

//! ARCHITECTURE.md states the memory bounds the compiler actually enforces.

#[test]
fn the_memory_ruling_does_not_deny_the_interned_name_table() {
    let text = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../ARCHITECTURE.md"
    ))
    .expect("ARCHITECTURE.md");
    assert!(
        !text.contains("no interned symbol table"),
        "Schema.names is an interned local-name table; the ruling must not deny it"
    );
}
