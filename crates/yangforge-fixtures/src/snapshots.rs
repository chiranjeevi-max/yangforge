//! Generated config_db snapshots and diff pairs.

use crate::config_db_dir;
use crate::diff_dir;
use crate::{FixtureError, read, write};
use std::path::Path;

/// The clean snapshot: six mapped tables, no findings.
pub const CLEAN: &str = r#"{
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
}
"#;

/// One snapshot with every diagnostic class the seven tables can carry.
pub const FAULTS: &str = r#"{
    "PORT": {
    "Ethernet1": {"lanes": "1", "speed": "1000", "mtu": "99999"},
    "Ethernet2": {"lanes": "1", "speed": "1000", "fec": "bad"},
    "Ethernet3": {"lanes": "1"},
    "Ethernet4": {"lanes": "1", "speed": "1000", "bogus": "x"},
    "Ethernet5": {"lanes": "1", "speed": "1000", "mtu": 9000},
    "PortChannel100": {"lanes": "1", "speed": "1000"}
  },
  "PORTCHANNEL": {
    "PortChannel100": {"min_links": "1", "admin_status": "up"}
  },
  "VLAN": {
    "Vlan5000": {"vlanid": "5000"},
    "Vlan101": {"vlanid": "101"},
    "Vlan102": {"vlanid": "101"},
    "Vlan103": {"vlanid": "104"}
  },
  "VLAN_MEMBER": {
    "Vlan9999|Ethernet404": {"tagging_mode": "tagged"},
    "Vlan100|Ethernet0|extra": {"tagging_mode": "tagged"},
    "": {}
  },
  "ACL_TABLE": {
    "DATAACL": {"type": "L3", "ports": ["Ethernet404"]},
    "AMBIG": {"type": "L3", "ports": ["PortChannel100"]}
  },
  "ACL_RULE": {
    "DATAACL|RULE_BAD": {
      "PACKET_ACTION": "FORWARD",
      "PRIORITY": "10",
      "SRC_IP": "10.0.0.0/33"
    },
    "MISSING|RULE_X": {"PACKET_ACTION": "FORWARD"}
  },
  "BGP_NEIGHBOR": {
    "not-an-ip": {"asn": "65001"},
    "default|10.0.0.1": {"asn": "65001"},
    "10.0.0.1": {"asn": "65002"}
  },
  "MIRROR_TABLE": {
    "MIRROR0": {"src_ip": "10.0.0.1"}
  }
}
"#;

/// An ACL table whose only port is missing.
pub const ACL_ORPHAN: &str = r#"{
  "ACL_TABLE": {"DATAACL": {"type": "L3", "ports": ["Ethernet404"]}}
}
"#;

/// A VLAN member whose VLAN and port are both missing.
pub const VLAN_BROKEN: &str = r#"{
  "VLAN_MEMBER": {"Vlan9999|Ethernet404": {"tagging_mode": "tagged"}}
}
"#;

/// A probe table with a MAC constraint, used by the validator test.
pub const MAC_FAULT: &str = r#"{
  "MAC_PROBE": {
    "bad": {"address": "01:00:5e:00:00:01"},
    "lower": {"address": "aa:bb:cc:dd:ee:ff"}
  }
}
"#;

const CREATE_TARGET_BEFORE: &str = "{}";
const CREATE_TARGET_AFTER: &str = r#"{
  "PORT": {"Ethernet0": {"lanes": "1", "speed": "1000"}},
  "VLAN": {"Vlan100": {"vlanid": "100"}},
  "VLAN_MEMBER": {"Vlan100|Ethernet0": {"tagging_mode": "tagged"}}
}
"#;
const DELETE_REF_BEFORE: &str = r#"{
  "PORT": {"Ethernet0": {"lanes": "1", "speed": "1000"}},
  "VLAN": {"Vlan100": {"vlanid": "100"}},
  "VLAN_MEMBER": {"Vlan100|Ethernet0": {"tagging_mode": "tagged"}}
}
"#;
const DELETE_REF_AFTER: &str = "{}";
const DETACH_BEFORE: &str = r#"{
  "PORT": {"Ethernet0": {"lanes": "1", "speed": "1000"}},
  "ACL_TABLE": {"DATAACL": {"type": "L3", "ports": ["Ethernet0"]}}
}
"#;
const DETACH_AFTER: &str = r#"{
  "ACL_TABLE": {"DATAACL": {"type": "L3", "ports": []}}
}
"#;
const SATISFIED_BEFORE: &str = r#"{
  "PORT": {"Ethernet0": {"lanes": "1", "speed": "1000"}}
}
"#;
const SATISFIED_AFTER: &str = r#"{
  "PORT": {"Ethernet0": {"lanes": "1", "speed": "1000"}},
  "ACL_TABLE": {"DATAACL": {"type": "L3", "ports": ["Ethernet0"]}}
}
"#;
const ACL_DELETE_BEFORE: &str = r#"{
  "ACL_TABLE": {"DATAACL": {"type": "L3"}},
  "ACL_RULE": {"DATAACL|RULE_1": {"PACKET_ACTION": "FORWARD", "PRIORITY": "10"}}
}
"#;
const ACL_DELETE_AFTER: &str = "{}";
const DANGLING_AFTER: &str = r#"{
  "ACL_TABLE": {"DATAACL": {"type": "L3", "ports": ["Ethernet404"]}}
}
"#;
const BLOCKED_DELETE_BEFORE: &str = r#"{
  "PORT": {"Ethernet0": {"lanes": "1", "speed": "1000"}},
  "ACL_TABLE": {"DATAACL": {"type": "L3", "ports": ["Ethernet0"]}}
}
"#;
const BLOCKED_DELETE_AFTER: &str = r#"{
  "ACL_TABLE": {"DATAACL": {"type": "L3", "ports": ["Ethernet0"]}}
}
"#;

/// The 12,000-row stress snapshot.
pub fn large() -> String {
    let mut rows = String::new();
    for index in 0..12_000 {
        if index > 0 {
            rows.push(',');
        }
        rows.push_str(&format!(
            "\"Ethernet{index}\": {{\"lanes\": \"1\", \"speed\": \"1000\", \"mtu\": \"9100\"}}"
        ));
    }
    format!("{{\"PORT\": {{{rows}}}}}\n")
}

/// Writes every snapshot and diff pair.
pub fn generate(root: &Path) -> Result<usize, FixtureError> {
    let config = config_db_dir(root);
    let diff = diff_dir(root);
    let files: &[(&Path, &str)] = &[
        (&config.join("clean.json"), CLEAN),
        (&config.join("faults.json"), FAULTS),
        (&config.join("acl-orphan.json"), ACL_ORPHAN),
        (&config.join("vlan-broken.json"), VLAN_BROKEN),
        (&config.join("mac-fault.json"), MAC_FAULT),
        (
            &diff.join("create-target-before.json"),
            CREATE_TARGET_BEFORE,
        ),
        (&diff.join("create-target-after.json"), CREATE_TARGET_AFTER),
        (&diff.join("delete-ref-before.json"), DELETE_REF_BEFORE),
        (&diff.join("delete-ref-after.json"), DELETE_REF_AFTER),
        (&diff.join("detach-before.json"), DETACH_BEFORE),
        (&diff.join("detach-after.json"), DETACH_AFTER),
        (&diff.join("satisfied-before.json"), SATISFIED_BEFORE),
        (&diff.join("satisfied-after.json"), SATISFIED_AFTER),
        (&diff.join("acl-delete-before.json"), ACL_DELETE_BEFORE),
        (&diff.join("acl-delete-after.json"), ACL_DELETE_AFTER),
        (&diff.join("dangling-before.json"), "{}"),
        (&diff.join("dangling-after.json"), DANGLING_AFTER),
        (
            &diff.join("blocked-delete-before.json"),
            BLOCKED_DELETE_BEFORE,
        ),
        (
            &diff.join("blocked-delete-after.json"),
            BLOCKED_DELETE_AFTER,
        ),
    ];
    for (path, text) in files {
        write(path, text.as_bytes())?;
    }
    write(&config.join("large-12k.json"), large().as_bytes())?;
    Ok(files.len().saturating_add(1))
}

/// Checks every snapshot byte for byte.
pub fn check(root: &Path) -> Result<usize, FixtureError> {
    let config = config_db_dir(root);
    let diff = diff_dir(root);
    let files: &[(&Path, &str)] = &[
        (&config.join("clean.json"), CLEAN),
        (&config.join("faults.json"), FAULTS),
        (&config.join("acl-orphan.json"), ACL_ORPHAN),
        (&config.join("vlan-broken.json"), VLAN_BROKEN),
        (&config.join("mac-fault.json"), MAC_FAULT),
        (
            &diff.join("create-target-before.json"),
            CREATE_TARGET_BEFORE,
        ),
        (&diff.join("create-target-after.json"), CREATE_TARGET_AFTER),
        (&diff.join("delete-ref-before.json"), DELETE_REF_BEFORE),
        (&diff.join("delete-ref-after.json"), DELETE_REF_AFTER),
        (&diff.join("detach-before.json"), DETACH_BEFORE),
        (&diff.join("detach-after.json"), DETACH_AFTER),
        (&diff.join("satisfied-before.json"), SATISFIED_BEFORE),
        (&diff.join("satisfied-after.json"), SATISFIED_AFTER),
        (&diff.join("acl-delete-before.json"), ACL_DELETE_BEFORE),
        (&diff.join("acl-delete-after.json"), ACL_DELETE_AFTER),
        (&diff.join("dangling-before.json"), "{}"),
        (&diff.join("dangling-after.json"), DANGLING_AFTER),
        (
            &diff.join("blocked-delete-before.json"),
            BLOCKED_DELETE_BEFORE,
        ),
        (
            &diff.join("blocked-delete-after.json"),
            BLOCKED_DELETE_AFTER,
        ),
    ];
    let mut problems = Vec::new();
    for (path, text) in files {
        match read(path) {
            Ok(actual) => {
                if actual != text.as_bytes() {
                    problems.push(format!("{}: bytes differ", path.display()));
                }
            }
            Err(error) => problems.push(error.to_string()),
        }
    }
    let large = large();
    match read(&config.join("large-12k.json")) {
        Ok(actual) => {
            if actual != large.as_bytes() {
                problems.push("large-12k.json: bytes differ".to_string());
            }
        }
        Err(error) => problems.push(error.to_string()),
    }
    if problems.is_empty() {
        Ok(files.len().saturating_add(1))
    } else {
        Err(FixtureError::Mismatch(problems.join("\n")))
    }
}
