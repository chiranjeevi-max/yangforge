//! Parser integration tests: headers, indexes, cardinality, bounds, and the
//! full valid corpus round-trip.

use std::path::Path;
use yangforge_core::{
    DiagCode, Keyword, Module, ModuleKind, parse_module, parse_module_bytes, print_module,
};

const INTERFACES: &str =
    include_str!("../../../fixtures/yang/real/ietf-interfaces@2018-02-20.yang");
const YANG_TYPES: &str =
    include_str!("../../../fixtures/yang/real/ietf-yang-types@2013-07-15.yang");

fn fixture_source(name: &str) -> Option<String> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/yang/corpus/valid")
        .join(name);
    assert!(path.is_file(), "missing fixture {}", path.display());
    std::fs::read_to_string(&path).ok()
}

fn fixture_module(name: &str) -> Option<Module> {
    let source = fixture_source(name)?;
    let report = parse_module(name, &source);
    assert!(report.is_ok(), "{name}: {:?}", report.diagnostics());
    report.module().cloned()
}

fn first_error(source: &str) -> Option<(DiagCode, u32, u32)> {
    let report = parse_module("t.yang", source);
    report
        .diagnostics()
        .iter()
        .find(|diagnostic| diagnostic.is_error())
        .map(|diagnostic| {
            (
                diagnostic.code,
                diagnostic.span.line,
                diagnostic.span.column,
            )
        })
}

#[test]
fn a_minimal_module_has_a_complete_header() {
    let Some(module) = fixture_module("minimal.yang") else {
        return;
    };
    assert_eq!(module.kind, ModuleKind::Module);
    assert_eq!(module.name, "minimal");
    assert_eq!(module.yang_version.as_deref(), Some("1.1"));
    assert_eq!(module.namespace(), Some("urn:yangforge:minimal"));
    assert_eq!(module.prefix(), Some("minimal"));
    assert!(module.imports.is_empty());
    assert!(module.includes.is_empty());
    assert!(module.revisions.is_empty());
    assert_eq!(module.digest, module.compute_digest());
}

#[test]
fn a_submodule_records_belongs_to() {
    let Some(module) = fixture_module("submodule.yang") else {
        return;
    };
    assert_eq!(module.kind, ModuleKind::Submodule);
    assert_eq!(module.name, "shared-types");
    assert_eq!(module.belongs_to.as_deref(), Some("main-module"));
}

#[test]
fn the_all_statements_fixture_collects_every_index() {
    let Some(module) = fixture_module("all-statements.yang") else {
        return;
    };
    assert_eq!(module.imports.len(), 1);
    assert_eq!(module.imports[0].module, "ietf-yang-types");
    assert_eq!(module.imports[0].prefix.as_deref(), Some("yang"));
    assert_eq!(module.imports[0].revision.as_deref(), Some("2013-07-15"));
    assert_eq!(module.includes.len(), 1);
    assert_eq!(module.revisions.len(), 1);
    assert_eq!(module.features.len(), 1);
    assert_eq!(module.identities.len(), 2);
    assert_eq!(module.typedefs.len(), 1);
    assert_eq!(module.groupings.len(), 1);
    assert_eq!(module.features[0].name, "advanced");
    assert_eq!(module.identities[1].name, "ethernet");
    assert_eq!(module.typedefs[0].name, "counter64");
    assert_eq!(module.groupings[0].name, "endpoint");
}

#[test]
fn real_interfaces_module_parses_with_its_header() {
    let report = parse_module("ietf-interfaces@2018-02-20.yang", INTERFACES);
    assert!(report.is_ok(), "{:?}", report.diagnostics());
    let Some(module) = report.module() else {
        return;
    };
    assert_eq!(module.name, "ietf-interfaces");
    assert_eq!(module.yang_version.as_deref(), Some("1.1"));
    assert_eq!(module.prefix.as_deref(), Some("if"));
    assert_eq!(module.imports.len(), 1);
    assert_eq!(module.imports[0].module, "ietf-yang-types");
    assert_eq!(module.imports[0].prefix.as_deref(), Some("yang"));
    assert_eq!(module.revisions.len(), 2);
    assert_eq!(module.features.len(), 3);
    assert_eq!(module.identities.len(), 1);
    assert_eq!(module.typedefs.len(), 2);
}

#[test]
fn real_yang_types_module_parses_as_legacy_yang() {
    let report = parse_module("ietf-yang-types@2013-07-15.yang", YANG_TYPES);
    assert!(report.is_ok(), "{:?}", report.diagnostics());
    let Some(module) = report.module() else {
        return;
    };
    assert_eq!(module.name, "ietf-yang-types");
    assert_eq!(module.yang_version, None);
    assert_eq!(module.prefix.as_deref(), Some("yang"));
    assert_eq!(module.typedefs.len(), 18);
    assert_eq!(module.revisions.len(), 2);
    assert!(
        report
            .diagnostics()
            .iter()
            .any(|diagnostic| diagnostic.code == DiagCode::LegacyYangVersion)
    );
}

#[test]
fn every_valid_corpus_module_round_trips_through_the_printer() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/yang/corpus/valid");
    let entries = std::fs::read_dir(&dir);
    assert!(entries.is_ok(), "missing {}", dir.display());
    let Ok(entries) = entries else {
        return;
    };
    let mut count = 0usize;
    for entry in entries {
        let Ok(entry) = entry else {
            continue;
        };
        let path = entry.path();
        if path.extension().and_then(|extension| extension.to_str()) != Some("yang") {
            continue;
        }
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        let report = parse_module_bytes(&path.display().to_string(), &bytes);
        assert!(
            report.is_ok(),
            "{}: {:?}",
            path.display(),
            report.diagnostics()
        );
        let Some(module) = report.module() else {
            continue;
        };
        let printed = print_module(module);
        let second = parse_module("printed.yang", &printed);
        assert!(
            second.is_ok(),
            "{} printed form: {:?}",
            path.display(),
            second.diagnostics()
        );
        let Some(reparsed) = second.module() else {
            continue;
        };
        assert_eq!(module.digest, reparsed.digest, "{}", path.display());
        assert_eq!(
            module.statement_count(),
            reparsed.statement_count(),
            "{}",
            path.display()
        );
        count = count.saturating_add(1);
    }
    assert!(
        count >= 40,
        "expected at least 40 valid modules, found {count}"
    );
}

#[test]
fn duplicate_substatements_name_the_second_span() {
    let error = first_error("module m {\n  namespace \"a\";\n  namespace \"b\";\n  prefix m;\n}\n");
    assert_eq!(error, Some((DiagCode::DuplicateSubstatement, 3, 3)));
}

#[test]
fn a_keyword_in_the_wrong_parent_is_refused() {
    let error = first_error("module m { namespace \"u\"; prefix m; container c { key \"a\"; } }");
    assert_eq!(error, Some((DiagCode::StatementNotAllowed, 1, 51)));
}

#[test]
fn a_leaf_without_a_type_is_refused() {
    let error = first_error("module m { namespace \"u\"; prefix m; leaf x; }");
    assert_eq!(error, Some((DiagCode::MissingSubstatement, 1, 37)));
}

#[test]
fn a_key_leaf_may_not_carry_when() {
    let error = first_error(
        "module m { namespace \"u\"; prefix m; list l { key \"k\"; leaf k { when \"../x\"; type string; } } }",
    );
    assert_eq!(error, Some((DiagCode::KeyLeafRestriction, 1, 64)));
}

#[test]
fn yang_version_must_come_first() {
    let error =
        first_error("module m {\n  namespace \"u\";\n  yang-version 1.1;\n  prefix m;\n}\n");
    assert_eq!(error, Some((DiagCode::YangVersionNotFirst, 3, 3)));
}

#[test]
fn the_statement_depth_cap_is_typed() {
    let mut source = String::from("module m { namespace \"u\"; prefix m;\n");
    for index in 0..64 {
        source.push_str(&format!("container c{index} {{\n"));
    }
    for _ in 0..64 {
        source.push_str("}\n");
    }
    source.push_str("}\n");
    let report = parse_module("depth.yang", &source);
    assert!(!report.is_ok());
    let first = report
        .diagnostics()
        .iter()
        .find(|diagnostic| diagnostic.is_error());
    assert!(first.is_some());
    let Some(first) = first else {
        return;
    };
    assert_eq!(first.code, DiagCode::StatementDepth);
}

#[test]
fn argument_validation_is_typed() {
    let error =
        first_error("module m { namespace \"u\"; prefix m; leaf x { type string; config yes; } }");
    assert_eq!(error, Some((DiagCode::InvalidArgument, 1, 66)));
}

#[test]
fn a_standalone_plus_is_an_unquoted_argument() {
    let source = "module m { yang-version 1.1; namespace \"u\"; prefix m; description +; }";
    let report = parse_module("m.yang", source);
    assert!(report.is_ok(), "{:?}", report.diagnostics());
    let Some(module) = report.module() else {
        return;
    };
    assert_eq!(
        module
            .root
            .child(Keyword::Description)
            .and_then(|statement| statement.argument()),
        Some("+")
    );
}

#[test]
fn a_leaf_only_keyword_rejects_a_body() {
    let error = first_error(
        "module m { namespace \"u\"; prefix m; leaf x { type string; config true { } } }",
    );
    assert_eq!(error, Some((DiagCode::UnexpectedBody, 1, 71)));
}

#[test]
fn a_bom_and_invalid_utf8_are_refused_before_lexing() {
    let bom = parse_module_bytes("bom.yang", b"\xef\xbb\xbfmodule m {}");
    assert!(!bom.is_ok());
    let Some(first) = bom.diagnostics().first() else {
        return;
    };
    assert_eq!(first.code, DiagCode::Bom);

    let bad = parse_module_bytes("bad.yang", b"module m { \xff }");
    assert!(!bad.is_ok());
    let Some(first) = bad.diagnostics().first() else {
        return;
    };
    assert_eq!(first.code, DiagCode::InvalidUtf8);
    assert_eq!(first.span.offset, 11);
}

#[test]
fn an_augment_may_add_a_case_to_a_choice() {
    let source = "module m { yang-version 1.1; namespace \"u\"; prefix m; container c { choice ch { case a { leaf x { type string; } } } } augment \"/m:c/m:ch\" { case b { leaf y { type string; } } } }";
    let report = parse_module("m.yang", source);
    assert!(report.is_ok(), "{:?}", report.diagnostics());
}

#[test]
fn the_diagnostic_cap_is_recorded_as_truncated() {
    let mut source = String::from("module m { namespace \"u\"; prefix m;\n");
    for _ in 0..250 {
        source.push_str("bogus;\n");
    }
    source.push_str("}\n");
    let report = parse_module("cap.yang", &source);
    assert!(!report.is_ok());
    assert_eq!(report.diagnostics().len(), 200);
    assert!(report.diagnostics_report().truncated());
    assert_eq!(report.diagnostics_report().total(), 200);
}

#[test]
fn the_walk_is_deterministic() {
    let Some(module) = fixture_module("all-statements.yang") else {
        return;
    };
    let first: Vec<(u32, String, Option<String>)> = module
        .walk()
        .map(|(depth, statement)| {
            (
                depth,
                statement.keyword_text().to_string(),
                statement.argument().map(str::to_string),
            )
        })
        .collect();
    let second: Vec<(u32, String, Option<String>)> = module
        .walk()
        .map(|(depth, statement)| {
            (
                depth,
                statement.keyword_text().to_string(),
                statement.argument().map(str::to_string),
            )
        })
        .collect();
    assert_eq!(first, second);
    assert!(first.len() > 40);
}

#[test]
fn the_crlf_tabs_and_unicode_fixtures_decode_to_the_same_values() {
    let Some(crlf) = fixture_module("crlf.yang") else {
        return;
    };
    let Some(description) = crlf.root.child(Keyword::Description) else {
        return;
    };
    assert_eq!(description.argument(), Some("line one\nline two"));

    let Some(tabs) = fixture_module("tabs.yang") else {
        return;
    };
    let Some(description) = tabs.root.child(Keyword::Description) else {
        return;
    };
    assert_eq!(description.argument(), Some("first\nsecond"));

    let Some(unicode) = fixture_module("unicode.yang") else {
        return;
    };
    let Some(description) = unicode.root.child(Keyword::Description) else {
        return;
    };
    assert!(description.argument().unwrap_or("").contains("東京"));
}

#[test]
fn revisions_and_includes_carry_their_dates() {
    let Some(module) = fixture_module("revisions.yang") else {
        return;
    };
    assert_eq!(module.imports.len(), 1);
    assert_eq!(module.imports[0].revision.as_deref(), Some("2013-07-15"));
    assert_eq!(module.includes.len(), 1);
    assert_eq!(module.includes[0].revision.as_deref(), Some("2026-01-01"));
    assert_eq!(module.revisions.len(), 2);
    assert_eq!(module.revisions[0].date, "2026-11-30");
    assert_eq!(module.revisions[0].description.as_deref(), Some("Current."));
    assert_eq!(module.revisions[1].date, "2024-01-01");
}
