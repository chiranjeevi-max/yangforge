// Test bodies use expect() and panic!() to fail with a useful message; the
// production panic-free rule is enforced by scripts/check-no-panics.sh.
#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

//! gNMI path grammar, canonical rendering, and schema resolution.

use yangforge_core::gnmi::{parse_path, resolve};
use yangforge_core::{CompileOptions, LoadUnit, Schema, compile};

fn sonic_schema() -> Schema {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/yang");
    let mut units = Vec::new();
    for directory in ["real", "sonic"] {
        let path = format!("{root}/{directory}");
        let mut entries: Vec<_> = std::fs::read_dir(&path)
            .expect("fixture directory")
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| {
                path.extension()
                    .is_some_and(|extension| extension == "yang")
            })
            .collect();
        entries.sort();
        for entry in entries {
            let name = entry
                .file_name()
                .and_then(|name| name.to_str())
                .expect("file name");
            let text = std::fs::read_to_string(&entry).expect("fixture");
            units.push(LoadUnit {
                filename: name.to_string(),
                text,
            });
        }
    }
    compile(&units, &CompileOptions::default())
        .expect("schema compile")
        .schema
}

#[test]
fn the_grammar_rejects_every_documented_shape() {
    let cases = [
        ("/a/", "path_trailing_slash"),
        ("/a[k=1][k=2]", "path_duplicate_key"),
        ("/a[k=1", "path_unclosed_key"),
        ("//b", "path_empty_elem"),
        ("/a[=1]", "path_unclosed_key"),
        ("/a[k=1]junk", "path_invalid"),
    ];
    for (text, class) in cases {
        let error = parse_path(text).expect_err(text);
        assert_eq!(error.class, class, "{text}");
    }
}

#[test]
fn keys_are_order_insensitive_and_canonical() {
    let left = parse_path("/list[b=2][a=1]").expect("path");
    let right = parse_path("/list[a=1][b=2]").expect("path");
    assert_eq!(left.canonical(), right.canonical());
    assert_eq!(left.canonical(), "/list[a=1][b=2]");
}

#[test]
fn a_resolved_list_requires_all_keys() {
    let schema = sonic_schema();
    let path = parse_path("sonic-port:/sonic-port/PORT/PORT_LIST").expect("path");
    let error = resolve(&schema, &path, false).expect_err("keys");
    assert!(error.to_string().contains("requires keys"), "{error}");
    let path = parse_path("sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]").expect("path");
    let resolved = resolve(&schema, &path, false).expect("resolve");
    assert_eq!(
        resolved.node().and_then(|node| schema.name(node)),
        Some("PORT_LIST")
    );
}

#[test]
fn an_unknown_key_names_the_declared_keys() {
    let schema = sonic_schema();
    let path = parse_path("sonic-port:/sonic-port/PORT/PORT_LIST[port=Ethernet0]").expect("path");
    let error = resolve(&schema, &path, false).expect_err("unknown key");
    assert!(error.to_string().contains("declared name"), "{error}");
}

#[test]
fn percent_escaped_key_values_decoded() {
    let path = parse_path(
        "sonic-vlan:/sonic-vlan/VLAN_MEMBER/VLAN_MEMBER_LIST[name=Vlan%2F1][port=Ethernet0]",
    )
    .expect("path");
    let key = path
        .elems
        .last()
        .and_then(|elem| elem.keys.first())
        .expect("key");
    assert_eq!(key.value, "Vlan/1");
}

#[test]
fn an_operation_node_is_not_data() {
    let schema = sonic_schema();
    let path = parse_path("sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]").expect("path");
    let resolved = resolve(&schema, &path, true).expect("resolve");
    assert!(resolved.node().is_some());
}

#[test]
fn only_a_unique_root_can_supply_the_origin() {
    let modules = ["one", "two"].map(|name| LoadUnit {
        filename: format!("{name}.yang"),
        text: format!(
            r#"module {name} {{
            yang-version 1.1;
            namespace "urn:{name}";
            prefix {name};
            container shared {{}}
            list {name} {{
                key "z a";
                leaf z {{type string;}}
                leaf a {{type string;}}
            }}
        }}"#
        ),
    });
    let schema = compile(&modules, &CompileOptions::default())
        .expect("schema")
        .schema;
    let ambiguous =
        resolve(&schema, &parse_path("/shared").expect("path"), false).expect_err("two roots");
    assert_eq!(ambiguous.class(), "ambiguous_node");
    let path = parse_path("/one[a=x%5Dy][z=a%2Fb]").expect("path");
    let resolved = resolve(&schema, &path, false).expect("unique root");
    assert_eq!(
        yangforge_core::gnmi::resolved_canonical(&schema, &resolved),
        "one:/one[z=a%2Fb][a=x%5Dy]"
    );
    assert_eq!(path.canonical(), "/one[a=x%5Dy][z=a%2Fb]");
}

#[test]
fn schema_paths_round_trip_through_augments_and_choices() {
    let modules = [
        LoadUnit {
            filename: "base.yang".into(),
            text: r#"module base {
                yang-version 1.1; namespace "urn:base"; prefix b;
                container root {
                    choice mode { case manual { leaf value { type string; } } }
                }
            }"#
            .into(),
        },
        LoadUnit {
            filename: "extra.yang".into(),
            text: r#"module extra {
                yang-version 1.1; namespace "urn:extra"; prefix e;
                import base { prefix b; }
                augment "/b:root" { leaf speed { type uint32; } }
            }"#
            .into(),
        },
    ];
    let schema = compile(&modules, &CompileOptions::default())
        .expect("compile")
        .schema;
    for (display, expected) in [
        ("/b:root/e:speed", "base:/root/speed"),
        ("/b:root/mode/manual/value", "base:/root/value"),
    ] {
        let node = schema.find_display(display).expect("display path");
        let path = schema.gnmi_path(node);
        assert_eq!(path, expected);
        let parsed = parse_path(&path).expect("gNMI path");
        assert_eq!(
            resolve(&schema, &parsed, true).expect("resolve").node(),
            Some(node)
        );
    }
    let choice = schema.find_display("/b:root/mode").expect("choice");
    assert!(schema.gnmi_path(choice).is_empty());
}
