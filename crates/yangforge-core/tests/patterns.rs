//! Pattern subset integration tests.

// Test bodies use expect() and panic!() to fail with a useful message; the
// production panic-free rule is enforced by scripts/check-no-panics.sh, which
// excludes tests.
#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

use yangforge_core::schema::pattern::{Match, Pattern};

#[test]
fn supported_patterns_are_anchored_and_never_backtrack() {
    let pattern = Pattern::compile("[a-z]+(-[a-z]+)*", false);
    assert!(pattern.nfa.is_some());
    assert_eq!(pattern.evaluate("alpha-beta"), Match::Yes);
    assert_eq!(pattern.evaluate("1alpha-beta"), Match::No);
    assert_eq!(pattern.evaluate("alpha-"), Match::No);
}

#[test]
fn invert_match_inverts_the_whole_value() {
    let pattern = Pattern::compile("[0-9]+", true);
    assert_eq!(pattern.evaluate("123"), Match::No);
    assert_eq!(pattern.evaluate("12a"), Match::Yes);
}

#[test]
fn unsupported_constructs_are_never_a_pass() {
    for source in [r"\p{L}+", r"[a-z-[aeiou]]", r"\d+", "a{1,2000}"] {
        let pattern = Pattern::compile(source, false);
        assert!(pattern.nfa.is_none(), "`{source}` must be unsupported");
        assert_eq!(pattern.evaluate("anything"), Match::Exceeded);
    }
}
