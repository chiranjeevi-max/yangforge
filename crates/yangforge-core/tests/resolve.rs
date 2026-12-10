// Test bodies use expect() and panic!() to fail with a useful message; the
// production panic-free rule is enforced by scripts/check-no-panics.sh, which
// excludes tests.
#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

//! Resolver integration tests: imports, submodules, uses/refine, augment,
//! typedefs, identities, features, leafrefs, and cycles.

use yangforge_core::resolve::{CompileOptions, LoadUnit};
use yangforge_core::schema::types::BaseType;
use yangforge_core::{DiagCode, compile};

fn unit(filename: &str, text: &str) -> LoadUnit {
    LoadUnit {
        filename: filename.to_string(),
        text: text.to_string(),
    }
}

fn compile_ok(units: &[LoadUnit]) -> yangforge_core::Schema {
    match compile(units, &CompileOptions::default()) {
        Ok(compiled) => compiled.schema,
        Err(error) => {
            let messages: Vec<String> = error.diagnostics.iter().map(ToString::to_string).collect();
            panic!("compile failed: {}", messages.join("\n"));
        }
    }
}

fn compile_err(units: &[LoadUnit]) -> DiagCode {
    match compile(units, &CompileOptions::default()) {
        Ok(_) => panic!("compile unexpectedly succeeded"),
        Err(error) => error
            .first_error()
            .map_or(DiagCode::InternalInvariant, |diagnostic| diagnostic.code),
    }
}

const BASE: &str = r#"
module base {
  yang-version 1.1;
  namespace "urn:test:base";
  prefix b;
  typedef percent { type uint8 { range "0..100"; } }
  grouping address {
    leaf ip { type string; }
    leaf port { type uint16; }
  }
  container system {
    leaf name { type string; }
    uses address;
  }
}
"#;

#[test]
fn a_minimal_module_compiles_to_a_schema() {
    let schema = compile_ok(&[unit("base.yang", BASE)]);
    assert_eq!(schema.modules.len(), 1);
    assert!(schema.nodes.len() >= 4);
    let root = schema.find_display("/b:system").expect("system");
    assert_eq!(schema.name(root), Some("system"));
    assert!(schema.child(root, "ip").is_some());
}

#[test]
fn imports_resolve_prefixes_and_revisions() {
    let other = r#"
module other {
  yang-version 1.1;
  namespace "urn:test:other";
  prefix o;
  revision 2026-01-01;
  typedef other-string { type string { length "1..8"; } }
}
"#;
    let main = r#"
module main {
  yang-version 1.1;
  namespace "urn:test:main";
  prefix m;
  import other { prefix o; revision-date 2026-01-01; }
  leaf value { type o:other-string; }
}
"#;
    let schema = compile_ok(&[unit("other.yang", other), unit("main.yang", main)]);
    let leaf = schema.find_display("/m:value").expect("value");
    let type_def = schema.type_of(leaf).expect("type");
    assert_eq!(type_def.base, yangforge_core::BaseType::String);
    assert_eq!(type_def.lengths, vec![yangforge_core::Interval::new(1, 8)]);
}

#[test]
fn a_missing_import_is_typed() {
    let main = r#"
module main {
  yang-version 1.1;
  namespace "urn:test:main";
  prefix m;
  import missing { prefix x; }
}
"#;
    assert_eq!(
        compile_err(&[unit("main.yang", main)]),
        DiagCode::ImportNotFound
    );
}

#[test]
fn import_cycles_name_the_chain() {
    let a = r#"
module a { yang-version 1.1; namespace "urn:a"; prefix a; import b { prefix b; } }
"#;
    let b = r#"
module b { yang-version 1.1; namespace "urn:b"; prefix b; import a { prefix a; } }
"#;
    assert_eq!(
        compile_err(&[unit("a.yang", a), unit("b.yang", b)]),
        DiagCode::ImportCycle
    );
}

#[test]
fn submodules_merge_into_the_parent() {
    let module = r#"
module parent {
  yang-version 1.1;
  namespace "urn:test:parent";
  prefix p;
  include child;
  container root { leaf a { type string; } }
}
"#;
    let submodule = r#"
submodule child {
  yang-version 1.1;
  belongs-to parent { prefix p; }
  container extra { leaf b { type string; } }
}
"#;
    let schema = compile_ok(&[unit("parent.yang", module), unit("child.yang", submodule)]);
    assert!(schema.find_display("/p:extra").is_ok());
}

#[test]
fn a_grouping_cycle_is_typed() {
    let module = r#"
module g {
  yang-version 1.1;
  namespace "urn:g";
  prefix g;
  grouping a { uses b; }
  grouping b { uses a; }
  container c { uses a; }
}
"#;
    assert_eq!(
        compile_err(&[unit("g.yang", module)]),
        DiagCode::GroupingCycle
    );
}

#[test]
fn refine_applies_to_the_expanded_copy() {
    let module = r#"
module r {
  yang-version 1.1;
  namespace "urn:r";
  prefix r;
  grouping g { leaf x { type string; default "a"; } }
  container c {
    uses g {
      refine "x" { default "b"; mandatory true; }
    }
  }
}
"#;
    let schema = compile_ok(&[unit("r.yang", module)]);
    let leaf = schema.find_display("/r:c/x").expect("x");
    assert_eq!(
        schema.defaults.get(&leaf).and_then(|values| values.first()),
        Some(&"b".to_string())
    );
}

#[test]
fn imported_grouping_overlays_resolve_prefixes_in_the_using_module() {
    let library = r#"
module library {
  yang-version 1.1;
  namespace "urn:library";
  prefix lib;
  grouping settings { container inner { leaf label { type string; } } }
}
"#;
    let consumer = r#"
module consumer {
  yang-version 1.1;
  namespace "urn:consumer";
  prefix c;
  import library { prefix shared; }
  typedef flag { type boolean; }
  container root {
    typedef local-t { type uint16; }
    grouping local-g { leaf from-group { type local-t; } }
    uses shared:settings {
      refine "c:inner/c:label" { mandatory true; }
      augment "c:inner" {
        leaf added { type local-t; }
        leaf qualified { type c:flag; }
        uses local-g;
      }
    }
  }
}
"#;
    let schema = compile_ok(&[
        unit("library.yang", library),
        unit("consumer.yang", consumer),
    ]);
    let label = schema
        .find_display("/consumer:root/inner/label")
        .expect("label");
    assert!(schema.mandatory_effective.contains(&label));
    for (name, base) in [
        ("added", BaseType::Uint16),
        ("from-group", BaseType::Uint16),
        ("qualified", BaseType::Boolean),
    ] {
        let leaf = schema
            .find_display(&format!("/consumer:root/inner/{name}"))
            .expect("augmented leaf");
        assert_eq!(schema.type_of(leaf).expect("augmented type").base, base);
    }
    for (from, to, expected) in [
        (
            "c:inner/c:label",
            "shared:inner/c:label",
            DiagCode::RefineTargetMissing,
        ),
        (
            "augment \"c:inner\"",
            "augment \"shared:inner\"",
            DiagCode::AugmentTargetMissing,
        ),
    ] {
        let wrong_prefix = consumer.replace(from, to);
        assert_eq!(
            compile_err(&[
                unit("library.yang", library),
                unit("consumer.yang", &wrong_prefix)
            ]),
            expected
        );
    }
}

#[test]
fn augment_adds_children_in_import_order() {
    let base = r#"
module abase {
  yang-version 1.1;
  namespace "urn:abase";
  prefix a;
  container root { leaf x { type string; } }
}
"#;
    let aug = r#"
module aaug {
  yang-version 1.1;
  namespace "urn:aaug";
  prefix z;
  import abase { prefix a; }
  augment "/a:root" { leaf y { type string; } }
}
"#;
    let schema = compile_ok(&[unit("abase.yang", base), unit("aaug.yang", aug)]);
    let root = schema.find_display("/a:root").expect("root");
    assert!(schema.child(root, "y").is_some());
}

#[test]
fn an_augment_that_targets_a_later_augment_is_late() {
    let early = r#"
module early {
  yang-version 1.1;
  namespace "urn:early";
  prefix e;
  import second { prefix s; }
  augment "/s:root/added" { leaf late { type string; } }
}
"#;
    let second = r#"
module second {
  yang-version 1.1;
  namespace "urn:second";
  prefix s;
  container root { leaf base { type string; } }
}
"#;
    let later = r#"
module later {
  yang-version 1.1;
  namespace "urn:later";
  prefix l;
  import second { prefix s; }
  augment "/s:root" { container added { leaf x { type string; } } }
}
"#;
    let error = compile_err(&[
        unit("early.yang", early),
        unit("second.yang", second),
        unit("later.yang", later),
    ]);
    assert_eq!(error, DiagCode::AugmentLateTarget);
}

#[test]
fn a_typedef_cycle_is_typed() {
    let module = r#"
module t {
  yang-version 1.1;
  namespace "urn:t";
  prefix t;
  typedef a { type b; }
  typedef b { type a; }
  leaf x { type a; }
}
"#;
    assert_eq!(
        compile_err(&[unit("t.yang", module)]),
        DiagCode::TypedefCycle
    );
}

#[test]
fn an_identity_cycle_is_typed() {
    let module = r#"
module i {
  yang-version 1.1;
  namespace "urn:i";
  prefix i;
  identity a { base b; }
  identity b { base a; }
}
"#;
    assert_eq!(
        compile_err(&[unit("i.yang", module)]),
        DiagCode::IdentityCycle
    );
}

#[test]
fn a_leafref_resolves_to_its_target_type() {
    let module = r#"
module l {
  yang-version 1.1;
  namespace "urn:l";
  prefix l;
  container ports {
    list port {
      key "name";
      leaf name { type string; }
    }
  }
  container vlans {
    list vlan {
      key "id";
      leaf id { type uint16; }
      leaf member { type leafref { path "../../../ports/port/name"; } }
    }
  }
}
"#;
    let schema = compile_ok(&[unit("l.yang", module)]);
    let member = schema.find_display("/l:vlans/vlan/member").expect("member");
    let type_def = schema.type_of(member).expect("type");
    assert_eq!(
        type_def.leafref_path.as_deref(),
        Some("../../../ports/port/name")
    );
    assert_eq!(type_def.base, yangforge_core::BaseType::String);
}

#[test]
fn the_leafref_depth_limit_is_independent_of_declaration_order() {
    use yangforge_core::resolve::leafref::MAX_LEAFREF_DEPTH;

    let depth = MAX_LEAFREF_DEPTH + 1;
    let mut leaves: Vec<_> = (0..depth)
        .map(|index| {
            format!(
                "leaf hop{index} {{ type leafref {{ path \"../hop{}\"; }} }}",
                index + 1
            )
        })
        .collect();
    leaves.push(format!("leaf hop{depth} {{ type string; }}"));
    let module = |leaves: &[String]| {
        format!(
            "module chain {{ yang-version 1.1; namespace \"urn:chain\"; prefix c; container root {{ {} }} }}",
            leaves.join("\n")
        )
    };
    assert_eq!(
        compile_err(&[unit("chain.yang", &module(&leaves))]),
        DiagCode::LeafrefDepth
    );
    leaves.reverse();
    assert_eq!(
        compile_err(&[unit("chain.yang", &module(&leaves))]),
        DiagCode::LeafrefDepth
    );
}

#[test]
fn a_relative_leafref_in_a_foreign_grouping_uses_the_using_module() {
    let grouping = r#"
module grp {
  yang-version 1.1;
  namespace "urn:test:grp";
  prefix g;
  grouping common {
    leaf name { type string; }
    leaf selected { type leafref { path "../name"; } }
  }
}
"#;
    let user = r#"
module user {
  yang-version 1.1;
  namespace "urn:test:user";
  prefix u;
  import grp { prefix g; }
  container c { uses g:common; }
}
"#;
    let schema = compile_ok(&[unit("grp.yang", grouping), unit("user.yang", user)]);
    let selected = schema.find_display("/u:c/selected").expect("selected");
    let type_def = schema.type_of(selected).expect("type");
    assert_eq!(type_def.leafref_path.as_deref(), Some("../name"));
    assert_eq!(type_def.base, yangforge_core::BaseType::String);
}

#[test]
fn if_feature_defaults_to_disabled_and_records_the_path() {
    let module = r#"
module f {
  yang-version 1.1;
  namespace "urn:f";
  prefix f;
  feature fast;
  container c { leaf x { if-feature fast; type string; } }
}
"#;
    let schema = compile_ok(&[unit("f.yang", module)]);
    assert!(schema.find_display("/f:c/x").is_err());
    assert!(
        schema
            .excluded
            .iter()
            .any(|excluded| excluded.path.contains("x"))
    );
}

#[test]
fn an_enabled_feature_keeps_its_subtree() {
    let module = r#"
module f {
  yang-version 1.1;
  namespace "urn:f";
  prefix f;
  feature fast;
  container c { leaf x { if-feature fast; type string; } }
}
"#;
    let options = CompileOptions {
        features: ["f:fast".to_string()].into_iter().collect(),
    };
    let compiled = match compile(&[unit("f.yang", module)], &options) {
        Ok(compiled) => compiled,
        Err(error) => panic!(
            "compile failed: {}",
            error
                .diagnostics
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("\n")
        ),
    };
    assert!(compiled.schema.find_display("/f:c/x").is_ok());
    assert!(compiled.schema.excluded.is_empty());
}

#[test]
fn a_deviation_is_indexed_but_never_applied() {
    let module = r#"
module d {
  yang-version 1.1;
  namespace "urn:d";
  prefix d;
  container c { leaf x { type uint8; } }
  deviation "/d:c/d:x" { deviate not-supported; }
}
"#;
    let schema = compile_ok(&[unit("d.yang", module)]);
    let leaf = schema.find_display("/d:c/x").expect("x");
    assert!(schema.is_unverifiable(leaf));
    assert_eq!(schema.deviations.len(), 1);
}

#[test]
fn the_vendored_sonic_modules_compile_together() {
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
            units.push(unit(name, &text));
        }
    }
    let schema = compile_ok(&units);
    assert!(schema.modules.len() >= 10);
    let port = schema
        .find_display("/port:sonic-port/PORT/PORT_LIST/name")
        .expect("PORT name");
    assert_eq!(schema.kind(port), Some(yangforge_core::NodeKind::Leaf));
    assert!(
        schema
            .find_display("/acl:sonic-acl/ACL_TABLE/ACL_TABLE_LIST/ACL_TABLE_NAME")
            .is_ok()
    );
}

#[test]
fn the_vendored_openconfig_modules_compile_together() {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/yang");
    let mut units = Vec::new();
    for directory in ["real", "openconfig"] {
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
            units.push(unit(name, &text));
        }
    }
    let schema = compile_ok(&units);
    assert!(schema.modules.len() >= 8);
    assert!(
        schema
            .find_display("/oc-if:interfaces/interface/name")
            .is_ok()
    );
    assert!(
        schema
            .find_display(
                "/oc-if:interfaces/interface/ethernet/switched-vlan/config/interface-mode"
            )
            .is_ok()
    );
}

#[test]
fn the_vendored_ietf_modules_compile_together() {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/yang/real");
    let mut units = Vec::new();
    for name in [
        "ietf-yang-types@2013-07-15.yang",
        "ietf-interfaces@2018-02-20.yang",
    ] {
        let text = std::fs::read_to_string(format!("{root}/{name}")).expect("fixture");
        units.push(unit(name, &text));
    }
    let schema = compile_ok(&units);
    assert!(schema.modules.len() >= 2);
    assert!(schema.nodes.len() > 50);
    assert!(schema.find_display("/if:interfaces/interface/name").is_ok());
}
