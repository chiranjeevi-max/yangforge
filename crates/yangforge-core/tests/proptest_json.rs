//! Proptest: arbitrary JSON text never panics, and duplicate names fail closed.

#![cfg(feature = "proptest-corpus")]

use proptest::prelude::*;
use yangforge_core::json::{JsonErrorCode, parse};

fn arbitrary_text() -> impl Strategy<Value = String> {
    prop::collection::vec(
        prop::char::any().prop_filter("not a surrogate", |ch| *ch != '\u{feff}'),
        0..256,
    )
    .prop_map(|chars| chars.into_iter().collect())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2000))]

    #[test]
    fn arbitrary_text_is_rejected_without_panicking(text in arbitrary_text()) {
        let _ = parse("fuzz.json", text.as_bytes());
    }

    #[test]
    fn a_repeated_name_is_always_refused(
        keys in prop::collection::vec("[a-z]{1,4}", 2..8),
    ) {
        let mut object = String::from("{");
        for (index, key) in keys.iter().enumerate() {
            if index > 0 {
                object.push(',');
            }
            object.push_str(&format!("\"{key}\": {index}"));
        }
        object.push('}');
        let result = parse("dup.json", object.as_bytes());
        let has_duplicate = {
            let mut seen = std::collections::BTreeSet::new();
            keys.iter().any(|key| !seen.insert(key.clone()))
        };
        if has_duplicate {
            let Err(error) = result else {
                return Err(TestCaseError::fail("duplicate object parsed"));
            };
            prop_assert_eq!(error.code, JsonErrorCode::DuplicateKey);
        }
    }
}
