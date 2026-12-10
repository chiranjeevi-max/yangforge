// Test bodies use expect() and panic!() to fail with a useful message; the
// production panic-free rule is enforced by scripts/check-no-panics.sh.
#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

//! Cross-layer contracts that the type system cannot check on its own.

use yangforge_core::validate::report::ALL_CLASSES;

/// The TypeScript list is embedded at compile time so moving or deleting the
/// file fails this test instead of silently dropping the contract check.
const WEB_CLASSES: &str = include_str!("../../../web/src/api/finding-classes.ts");

fn web_classes() -> Vec<&'static str> {
    let start = WEB_CLASSES
        .find("export const FINDING_CLASSES = [")
        .expect("the web finding-class list");
    let body = WEB_CLASSES
        .get(start..)
        .and_then(|text| text.split_once('['))
        .and_then(|(_, rest)| rest.split_once("] as const;"))
        .map(|(body, _)| body)
        .expect("the finding-class array body");
    body.lines()
        .filter_map(|line| {
            let line = line.trim();
            let rest = line.strip_prefix('"')?;
            let end = rest.find('"')?;
            Some(&rest[..end])
        })
        .collect()
}

#[test]
fn the_web_finding_classes_match_the_core_contract() {
    let mut expected: Vec<&str> = ALL_CLASSES.iter().map(|class| class.as_str()).collect();
    let mut declared = web_classes();
    expected.sort_unstable();
    declared.sort_unstable();
    assert_eq!(
        declared, expected,
        "web/src/api/finding-classes.ts and ALL_CLASSES disagree"
    );
}

#[test]
fn the_web_finding_classes_are_unique() {
    let mut declared = web_classes();
    declared.sort_unstable();
    let mut unique = declared.clone();
    unique.dedup();
    assert_eq!(unique, declared, "a finding class is declared twice");
}
