// Test bodies use expect() and panic!() to fail with a useful message; the
// production panic-free rule is enforced by scripts/check-no-panics.sh, which
// excludes tests.
#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

//! SONiC config_db validation: clean snapshots, every diagnostic class, and
//! exact JSON pointers.

use yangforge_core::binding::{BindingSet, builtin};
use yangforge_core::configdb::project;
use yangforge_core::validate::{FindingClass, validate};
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
    match compile(&units, &CompileOptions::default()) {
        Ok(compiled) => compiled.schema,
        Err(error) => {
            let messages: Vec<String> = error.diagnostics.iter().map(ToString::to_string).collect();
            panic!("schema compile failed: {}", messages.join("\n"));
        }
    }
}

fn bindings() -> BindingSet {
    BindingSet::new(builtin()).expect("bindings")
}

fn validate_text(text: &str) -> yangforge_core::ValidationReport {
    let schema = sonic_schema();
    let bindings = bindings();
    let projected = project("config_db.json", text.as_bytes(), &bindings).expect("project");
    validate(&schema, &bindings, &projected, false)
}

const CLEAN: &str = r#"{
  "PORT": {
    "Ethernet0": {
      "alias": "e0",
      "lanes": "1,2,3,4",
      "speed": "100000",
      "mtu": "9100",
      "admin_status": "up",
      "fec": "rs",
      "autoneg": "on",
      "tpid": "0x8100"
    }
  },
  "PORTCHANNEL": {
    "PortChannel100": {
      "min_links": "1",
      "description": "lag",
      "mtu": "9100",
      "admin_status": "up",
      "lacp_key": "auto",
      "tpid": "0x8100"
    }
  },
  "VLAN": {
    "Vlan100": {
      "vlanid": "100",
      "description": "v100",
      "mtu": "9100",
      "admin_status": "up"
    }
  },
  "VLAN_MEMBER": {
    "Vlan100|Ethernet0": {"tagging_mode": "tagged"}
  },
  "ACL_TABLE": {
    "DATAACL": {
      "policy_desc": "data",
      "type": "L3",
      "stage": "INGRESS",
      "ports": ["Ethernet0"]
    }
  },
  "ACL_RULE": {
    "DATAACL|RULE_1": {
      "PACKET_ACTION": "FORWARD",
      "IP_TYPE": "IPV4",
      "PRIORITY": "100",
      "SRC_IP": "10.0.0.0/8",
      "DST_IP": "192.0.2.1/32"
    }
  }
}"#;

#[test]
fn a_clean_sonic_snapshot_has_no_errors_but_reports_the_case_when() {
    let report = validate_text(CLEAN);
    assert_eq!(report.summary.error, 0, "{}", report.to_json());
    assert_eq!(report.summary.warning, 0, "{}", report.to_json());
    assert_eq!(report.summary.unverifiable, 4, "{}", report.to_json());
    assert_eq!(report.by_class.get("xpath_unsupported"), Some(&4));
    assert_eq!(report.coverage.tables_mapped, 6);
}

#[test]
fn a_broken_vlan_member_leafref_points_at_the_row() {
    let text = CLEAN.replace(
        "\"Vlan100|Ethernet0\": {\"tagging_mode\": \"tagged\"}",
        "\"Vlan4094|Ethernet0\": {\"tagging_mode\": \"tagged\"}",
    );
    let report = validate_text(&text);
    let finding = report
        .findings()
        .iter()
        .find(|finding| finding.class == FindingClass::BrokenLeafref)
        .unwrap_or_else(|| panic!("broken: {}", report.to_json()));
    assert_eq!(finding.pointer, "/VLAN_MEMBER/Vlan4094|Ethernet0");
    assert_eq!(finding.field.as_deref(), Some("name"));
}

#[test]
fn an_out_of_range_mtu_names_the_value_pointer() {
    let text = CLEAN.replace(
        "\"mtu\": \"9100\",\n      \"admin_status\"",
        "\"mtu\": \"99999\",\n      \"admin_status\"",
    );
    let report = validate_text(&text);
    let finding = report
        .findings()
        .iter()
        .find(|finding| finding.class == FindingClass::RangeViolation)
        .unwrap_or_else(|| panic!("range: {}", report.to_json()));
    assert_eq!(finding.pointer, "/PORT/Ethernet0/mtu");
    assert_eq!(finding.value.as_deref(), Some("99999"));
}

#[test]
fn an_invalid_cidr_names_the_value_pointer() {
    let text = CLEAN.replace("10.0.0.0/8", "10.0.0.0/33");
    let report = validate_text(&text);
    let finding = report
        .findings()
        .iter()
        .find(|finding| finding.class == FindingClass::InvalidCidr)
        .unwrap_or_else(|| panic!("cidr: {}", report.to_json()));
    assert_eq!(finding.pointer, "/ACL_RULE/DATAACL|RULE_1/SRC_IP");
}

#[test]
fn an_unreferenced_acl_port_names_the_array_element() {
    let text = CLEAN.replace(
        "\"ports\": [\"Ethernet0\"]",
        "\"ports\": [\"Ethernet0\", \"Ethernet404\"]",
    );
    let report = validate_text(&text);
    let finding = report
        .findings()
        .iter()
        .find(|finding| finding.class == FindingClass::UnreferencedBinding)
        .unwrap_or_else(|| panic!("unreferenced: {}", report.to_json()));
    assert_eq!(finding.pointer, "/ACL_TABLE/DATAACL/ports/1");
}

#[test]
fn a_missing_mandatory_leaf_points_at_the_row() {
    let text = CLEAN.replace("      \"speed\": \"100000\",\n", "");
    let report = validate_text(&text);
    let finding = report
        .findings()
        .iter()
        .find(|finding| finding.class == FindingClass::MissingMandatory)
        .unwrap_or_else(|| panic!("mandatory: {}", report.to_json()));
    assert_eq!(finding.pointer, "/PORT/Ethernet0");
    assert_eq!(finding.field.as_deref(), Some("speed"));
    assert!(finding.missing);
    assert!(report.to_json().contains("\"missing\":true"));
}

#[test]
fn a_duplicate_json_key_fails_closed() {
    let text = r#"{
      "PORT": {"Ethernet0": {"speed": "1000"}, "Ethernet0": {"speed": "2000"}}
    }"#;
    let schema = sonic_schema();
    let bindings = bindings();
    let error = project("config_db.json", text.as_bytes(), &bindings);
    assert!(error.is_err());
    let Err(error) = error else { return };
    assert_eq!(error.class, "duplicate_json_key");
    assert_eq!(error.pointer, "/PORT/Ethernet0");
    let _ = schema;
}

#[test]
fn a_manifest_constraint_survives_an_unsupported_yang_type() {
    let text = r#"{
      "BGP_NEIGHBOR": {
        "default|10.0.0.1": {"local_addr": "not-an-ip"}
      }
    }"#;
    let report = validate_text(text);
    let finding = report
        .findings()
        .iter()
        .find(|finding| {
            finding.class == FindingClass::InvalidCidr
                && finding.field.as_deref() == Some("local_addr")
        })
        .unwrap_or_else(|| panic!("cidr: {}", report.to_json()));
    assert_eq!(finding.pointer, "/BGP_NEIGHBOR/default|10.0.0.1/local_addr");
}

#[test]
fn a_manifest_cidr_constraint_applies_to_a_key_leaf() {
    let text = r#"{
      "BGP_NEIGHBOR": {
        "not-an-ip": {"asn": "65001"}
      }
    }"#;
    let report = validate_text(text);
    let finding = report
        .findings()
        .iter()
        .find(|finding| {
            finding.class == FindingClass::InvalidCidr
                && finding.field.as_deref() == Some("neighbor")
        })
        .unwrap_or_else(|| panic!("cidr: {}", report.to_json()));
    assert_eq!(finding.pointer, "/BGP_NEIGHBOR/not-an-ip");
}

#[test]
fn an_ipv6_acl_rule_with_an_ipv4_source_is_unverifiable_not_green() {
    let text = r#"{
      "ACL_TABLE": {
        "DATAACL": {"stage": "INGRESS", "type": "L3", "ports": []}
      },
      "ACL_RULE": {
        "DATAACL|RULE_1": {
          "IP_TYPE": "IPV6",
          "PRIORITY": "100",
          "SRC_IP": "10.0.0.0/8"
        }
      }
    }"#;
    let report = validate_text(text);
    assert_eq!(report.summary.error, 0, "{}", report.to_json());
    let finding = report
        .findings()
        .iter()
        .find(|finding| {
            finding.class == FindingClass::XPathUnsupported
                && finding.pointer == "/ACL_RULE/DATAACL|RULE_1/SRC_IP"
        })
        .unwrap_or_else(|| panic!("case when: {}", report.to_json()));
    assert!(finding.message.contains("when"));
    assert!(report.summary.unverifiable >= 1);
}
