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

fn json_value() -> impl Strategy<Value = serde_json::Value> {
    let leaf = prop_oneof![
        Just(serde_json::Value::Null),
        any::<bool>().prop_map(serde_json::Value::Bool),
        any::<i64>().prop_map(serde_json::Value::from),
        "[a-z ]{0,8}".prop_map(serde_json::Value::from),
    ];
    leaf.prop_recursive(3, 16, 4, |inner| {
        prop_oneof![
            prop::collection::vec(inner.clone(), 0..4).prop_map(serde_json::Value::Array),
            prop::collection::btree_map("[a-z]{1,4}", inner, 0..4)
                .prop_map(|map| serde_json::Value::Object(map.into_iter().collect())),
        ]
    })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2000))]

    #[test]
    fn arbitrary_text_stays_within_its_span(text in arbitrary_text()) {
        let len = u32::try_from(text.len()).unwrap_or(u32::MAX);
        match parse("fuzz.json", text.as_bytes()) {
            Ok(doc) => prop_assert!(doc.root.span.end_offset <= len),
            Err(error) => prop_assert!(error.span.offset <= len),
        }
    }

    #[test]
    fn canonical_json_always_parses_to_the_declared_span(value in json_value()) {
        let text = serde_json::to_string(&value).expect("serialize");
        let len = u32::try_from(text.len()).expect("short input");
        let doc = parse("valid.json", text.as_bytes()).expect("valid json");
        prop_assert_eq!(doc.root.span.end_offset, len);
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
