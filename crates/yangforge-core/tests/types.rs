//! Type system integration tests.

// Test bodies use expect() and panic!() to fail with a useful message; the
// production panic-free rule is enforced by scripts/check-no-panics.sh, which
// excludes tests.
#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

use yangforge_core::schema::types::BaseType;
use yangforge_core::{CompileOptions, LoadUnit, compile};

fn compile_one(text: &str) -> yangforge_core::Schema {
    match compile(
        &[LoadUnit {
            filename: "types.yang".to_string(),
            text: text.to_string(),
        }],
        &CompileOptions::default(),
    ) {
        Ok(compiled) => compiled.schema,
        Err(error) => panic!("compile: {error}"),
    }
}

const TYPES: &str = r#"
module types {
  yang-version 1.1;
  namespace "urn:types";
  prefix t;
  typedef percent { type uint8 { range "0..100"; } }
  typedef price { type decimal64 { fraction-digits 2; range "0.00..99.99"; } }
  typedef label { type string { length "1..8"; pattern "[a-z]+"; } }
  container root {
    leaf p { type percent; default "50"; }
    leaf price { type price; }
    leaf label { type label; }
    leaf mode { type enumeration { enum up; enum down { value 7; } } }
    leaf flags { type bits { bit a; bit b { position 5; } } }
    leaf either { type union { type uint8; type string; } }
    leaf target { type string; }
    leaf reference { type leafref { path "../target"; require-instance false; } }
  }
}
"#;

#[test]
fn ranges_lengths_decimals_enums_bits_and_unions_are_resolved() {
    let schema = compile_one(TYPES);
    let root = schema.find_display("/t:root").expect("root");
    let percent_node = schema.child(root, "p").expect("p");
    let percent = schema.type_of(percent_node).expect("percent");
    assert_eq!(
        percent.numeric_intervals(),
        vec![yangforge_core::Interval::new(0, 100)]
    );
    assert_eq!(
        schema
            .defaults
            .get(&percent_node)
            .and_then(|values| values.first()),
        Some(&"50".to_string())
    );

    let price = schema
        .child(root, "price")
        .and_then(|node| schema.type_of(node))
        .expect("price");
    assert_eq!(price.base, BaseType::Decimal64);
    assert_eq!(price.fraction_digits, 2);
    assert_eq!(
        price.numeric_intervals(),
        vec![yangforge_core::Interval::new(0, 9999)]
    );

    let label = schema
        .child(root, "label")
        .and_then(|node| schema.type_of(node))
        .expect("label");
    assert_eq!(label.lengths, vec![yangforge_core::Interval::new(1, 8)]);
    assert_eq!(label.patterns.len(), 1);

    let mode = schema
        .child(root, "mode")
        .and_then(|node| schema.type_of(node))
        .expect("mode");
    assert_eq!(mode.enums.len(), 2);
    assert_eq!(mode.enums.get(1).map(|item| item.value), Some(7));

    let flags = schema
        .child(root, "flags")
        .and_then(|node| schema.type_of(node))
        .expect("flags");
    assert_eq!(flags.bits.get(1).map(|item| item.position), Some(5));

    let either = schema
        .child(root, "either")
        .and_then(|node| schema.type_of(node))
        .expect("either");
    assert_eq!(either.base, BaseType::Union);
    assert_eq!(either.members.len(), 2);

    let reference = schema
        .child(root, "reference")
        .and_then(|node| schema.type_of(node))
        .expect("reference");
    assert_eq!(reference.base, BaseType::String);
    assert_eq!(reference.leafref_path.as_deref(), Some("../target"));
    assert!(!reference.require_instance);
}

#[test]
fn a_default_outside_the_range_is_a_compile_error() {
    let text = TYPES.replace("default \"50\"", "default \"200\"");
    let error = compile(
        &[LoadUnit {
            filename: "types.yang".to_string(),
            text,
        }],
        &CompileOptions::default(),
    );
    assert!(error.is_err());
    let Err(error) = error else { return };
    assert_eq!(
        error.first_error().map(|diagnostic| diagnostic.code),
        Some(yangforge_core::DiagCode::DefaultInvalid)
    );
}

#[test]
fn a_range_outside_the_base_is_a_compile_error() {
    let text = TYPES.replace("range \"0..100\"", "range \"0..300\"");
    let error = compile(
        &[LoadUnit {
            filename: "types.yang".to_string(),
            text,
        }],
        &CompileOptions::default(),
    );
    assert!(error.is_err());
    let Err(error) = error else { return };
    assert_eq!(
        error.first_error().map(|diagnostic| diagnostic.code),
        Some(yangforge_core::DiagCode::RangeOutOfBase)
    );
}

#[test]
fn a_duplicate_enum_value_is_a_compile_error() {
    let text = TYPES.replace("enum down { value 7; }", "enum down { value 0; }");
    let error = compile(
        &[LoadUnit {
            filename: "types.yang".to_string(),
            text,
        }],
        &CompileOptions::default(),
    );
    assert!(error.is_err());
    let Err(error) = error else { return };
    assert_eq!(
        error.first_error().map(|diagnostic| diagnostic.code),
        Some(yangforge_core::DiagCode::EnumValueDuplicate)
    );
}

#[test]
fn a_key_default_is_a_compile_error() {
    let text = r#"
module k {
  yang-version 1.1;
  namespace "urn:k";
  prefix k;
  container c {
    list rows {
      key "name";
      leaf name { type string; default "x"; }
    }
  }
}
"#;
    let error = compile(
        &[LoadUnit {
            filename: "k.yang".to_string(),
            text: text.to_string(),
        }],
        &CompileOptions::default(),
    );
    assert!(error.is_err());
    let Err(error) = error else { return };
    assert_eq!(
        error.first_error().map(|diagnostic| diagnostic.code),
        Some(yangforge_core::DiagCode::KeyDefault)
    );
}

#[test]
fn duplicate_enum_and_bit_names_are_rejected() {
    let enum_module = r#"
module e {
  yang-version 1.1;
  namespace "urn:e";
  prefix e;
  leaf x { type enumeration { enum a { value 1; } enum a { value 2; } } }
}
"#;
    let error = match compile(
        &[LoadUnit {
            filename: "e.yang".to_string(),
            text: enum_module.to_string(),
        }],
        &CompileOptions::default(),
    ) {
        Ok(_) => panic!("duplicate enum name compiled"),
        Err(error) => error,
    };
    let first = error.first_error().expect("diagnostic");
    assert_eq!(first.code.as_str(), "enum_name_duplicate");
    assert_eq!(first.span.line, 6);

    let bit_module = r#"
module b {
  yang-version 1.1;
  namespace "urn:b";
  prefix b;
  leaf x { type bits { bit a { position 1; } bit a { position 2; } } }
}
"#;
    let error = match compile(
        &[LoadUnit {
            filename: "b.yang".to_string(),
            text: bit_module.to_string(),
        }],
        &CompileOptions::default(),
    ) {
        Ok(_) => panic!("duplicate bit name compiled"),
        Err(error) => error,
    };
    let first = error.first_error().expect("diagnostic");
    assert_eq!(first.code.as_str(), "bit_name_duplicate");
    assert_eq!(first.span.line, 6);
}
