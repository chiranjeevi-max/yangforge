//! The seven SONiC table bindings.
//!
//! The leaf names are those of the vendored `sonic-port`, `sonic-portchannel`,
//! `sonic-vlan`, `sonic-acl`, and `sonic-bgp-neighbor` modules. Ranks are the
//! tie-break order from `ARCHITECTURE.md` section 7.3; they never override a
//! dependency edge.

use crate::binding::manifest::{
    Binding, ConstraintSpec, FORMAT, FieldKind, KeySpec, RefKind, RefSpec,
};
use std::collections::BTreeMap;

/// Table ranks used as a deterministic tie-break.
pub const TABLE_RANKS: &[(&str, u32)] = &[
    ("PORT", 10),
    ("PORTCHANNEL", 11),
    ("VLAN", 20),
    ("VLAN_MEMBER", 30),
    ("ACL_TABLE", 40),
    ("ACL_RULE", 50),
    ("BGP_NEIGHBOR", 60),
];

fn key(separator: &str, leaves: &[&str], defaults: &[(&str, &str)]) -> KeySpec {
    KeySpec {
        separator: separator.to_string(),
        leaves: leaves.iter().map(|leaf| (*leaf).to_string()).collect(),
        defaults: defaults
            .iter()
            .map(|(name, value)| ((*name).to_string(), (*value).to_string()))
            .collect(),
    }
}

fn fields(entries: &[(&str, &str)]) -> BTreeMap<String, String> {
    entries
        .iter()
        .map(|(field, leaf)| ((*field).to_string(), (*leaf).to_string()))
        .collect()
}

fn constraint(
    range: Option<&str>,
    pattern: Option<&str>,
    kind: Option<FieldKind>,
    canonical: bool,
    unicast: bool,
) -> ConstraintSpec {
    ConstraintSpec {
        range: range.map(str::to_string),
        pattern: pattern.map(str::to_string),
        kind,
        canonical,
        unicast,
    }
}

fn constraints(entries: &[(&str, ConstraintSpec)]) -> BTreeMap<String, ConstraintSpec> {
    entries
        .iter()
        .map(|(field, value)| ((*field).to_string(), value.clone()))
        .collect()
}

/// Builds the seven built-in bindings.
pub fn builtin() -> Vec<Binding> {
    vec![
        Binding {
            format: FORMAT.to_string(),
            module: "sonic-port".to_string(),
            table: "PORT".to_string(),
            schema_path: "/sonic-port:sonic-port/PORT/PORT_LIST".to_string(),
            key: key("|", &["name"], &[]),
            fields: fields(&[
                ("alias", "alias"),
                ("lanes", "lanes"),
                ("description", "description"),
                ("speed", "speed"),
                ("autoneg", "autoneg"),
                ("interface_type", "interface_type"),
                ("mtu", "mtu"),
                ("index", "index"),
                ("admin_status", "admin_status"),
                ("fec", "fec"),
                ("pfc_asym", "pfc_asym"),
                ("tpid", "tpid"),
            ]),
            constraints: constraints(&[
                (
                    "speed",
                    constraint(Some("1..400000"), None, None, false, false),
                ),
                ("mtu", constraint(Some("1..9216"), None, None, false, false)),
                (
                    "index",
                    constraint(Some("0..256"), None, None, false, false),
                ),
            ]),
            refs: Vec::new(),
            rank: 10,
        },
        Binding {
            format: FORMAT.to_string(),
            module: "sonic-portchannel".to_string(),
            table: "PORTCHANNEL".to_string(),
            schema_path: "/sonic-portchannel:sonic-portchannel/PORTCHANNEL/PORTCHANNEL_LIST"
                .to_string(),
            key: key("|", &["name"], &[]),
            fields: fields(&[
                ("min_links", "min_links"),
                ("description", "description"),
                ("mtu", "mtu"),
                ("admin_status", "admin_status"),
                ("lacp_key", "lacp_key"),
                ("tpid", "tpid"),
            ]),
            constraints: constraints(&[(
                "mtu",
                constraint(Some("1..9216"), None, None, false, false),
            )]),
            refs: Vec::new(),
            rank: 11,
        },
        Binding {
            format: FORMAT.to_string(),
            module: "sonic-vlan".to_string(),
            table: "VLAN".to_string(),
            schema_path: "/sonic-vlan:sonic-vlan/VLAN/VLAN_LIST".to_string(),
            key: key("|", &["name"], &[]),
            fields: fields(&[
                ("vlanid", "vlanid"),
                ("description", "description"),
                ("mtu", "mtu"),
                ("admin_status", "admin_status"),
            ]),
            constraints: constraints(&[
                (
                    "vlanid",
                    constraint(Some("1..4094"), None, None, false, false),
                ),
                ("mtu", constraint(Some("1..9216"), None, None, false, false)),
            ]),
            refs: Vec::new(),
            rank: 20,
        },
        Binding {
            format: FORMAT.to_string(),
            module: "sonic-vlan".to_string(),
            table: "VLAN_MEMBER".to_string(),
            schema_path: "/sonic-vlan:sonic-vlan/VLAN_MEMBER/VLAN_MEMBER_LIST".to_string(),
            key: key("|", &["name", "port"], &[]),
            fields: fields(&[("tagging_mode", "tagging_mode")]),
            constraints: BTreeMap::new(),
            refs: vec![
                RefSpec {
                    leaf: "name".to_string(),
                    tables: vec!["VLAN".to_string()],
                    kind: RefKind::Identity,
                },
                RefSpec {
                    leaf: "port".to_string(),
                    tables: vec!["PORT".to_string(), "PORTCHANNEL".to_string()],
                    kind: RefKind::Identity,
                },
            ],
            rank: 30,
        },
        Binding {
            format: FORMAT.to_string(),
            module: "sonic-acl".to_string(),
            table: "ACL_TABLE".to_string(),
            schema_path: "/sonic-acl:sonic-acl/ACL_TABLE/ACL_TABLE_LIST".to_string(),
            key: key("|", &["ACL_TABLE_NAME"], &[]),
            fields: fields(&[
                ("policy_desc", "policy_desc"),
                ("type", "type"),
                ("stage", "stage"),
                ("services", "services"),
                ("ports", "ports"),
            ]),
            constraints: BTreeMap::new(),
            refs: vec![RefSpec {
                leaf: "ports".to_string(),
                tables: vec!["PORT".to_string(), "PORTCHANNEL".to_string()],
                kind: RefKind::Member,
            }],
            rank: 40,
        },
        Binding {
            format: FORMAT.to_string(),
            module: "sonic-acl".to_string(),
            table: "ACL_RULE".to_string(),
            schema_path: "/sonic-acl:sonic-acl/ACL_RULE/ACL_RULE_LIST".to_string(),
            key: key("|", &["ACL_TABLE_NAME", "RULE_NAME"], &[]),
            fields: fields(&[
                ("PACKET_ACTION", "PACKET_ACTION"),
                ("IP_TYPE", "IP_TYPE"),
                ("PRIORITY", "PRIORITY"),
                ("SRC_IP", "SRC_IP"),
                ("DST_IP", "DST_IP"),
                ("SRC_IPV6", "SRC_IPV6"),
                ("DST_IPV6", "DST_IPV6"),
                ("L4_SRC_PORT", "L4_SRC_PORT"),
                ("L4_DST_PORT", "L4_DST_PORT"),
                ("ETHER_TYPE", "ETHER_TYPE"),
                ("IP_PROTOCOL", "IP_PROTOCOL"),
                ("TCP_FLAGS", "TCP_FLAGS"),
                ("DSCP", "DSCP"),
                ("TC", "TC"),
                ("IN_PORTS", "IN_PORTS"),
                ("OUT_PORTS", "OUT_PORTS"),
            ]),
            constraints: constraints(&[
                (
                    "PRIORITY",
                    constraint(Some("0..999999"), None, None, false, false),
                ),
                (
                    "L4_SRC_PORT",
                    constraint(Some("0..65535"), None, None, false, false),
                ),
                (
                    "L4_DST_PORT",
                    constraint(Some("0..65535"), None, None, false, false),
                ),
                (
                    "SRC_IP",
                    constraint(None, None, Some(FieldKind::Cidr), true, false),
                ),
                (
                    "DST_IP",
                    constraint(None, None, Some(FieldKind::Cidr), true, false),
                ),
                (
                    "SRC_IPV6",
                    constraint(None, None, Some(FieldKind::Cidr), true, false),
                ),
                (
                    "DST_IPV6",
                    constraint(None, None, Some(FieldKind::Cidr), true, false),
                ),
            ]),
            refs: vec![
                RefSpec {
                    leaf: "ACL_TABLE_NAME".to_string(),
                    tables: vec!["ACL_TABLE".to_string()],
                    kind: RefKind::Identity,
                },
                RefSpec {
                    leaf: "IN_PORTS".to_string(),
                    tables: vec!["PORT".to_string(), "PORTCHANNEL".to_string()],
                    kind: RefKind::Member,
                },
                RefSpec {
                    leaf: "OUT_PORTS".to_string(),
                    tables: vec!["PORT".to_string(), "PORTCHANNEL".to_string()],
                    kind: RefKind::Member,
                },
            ],
            rank: 50,
        },
        Binding {
            format: FORMAT.to_string(),
            module: "sonic-bgp-neighbor".to_string(),
            table: "BGP_NEIGHBOR".to_string(),
            schema_path: "/sonic-bgp-neighbor:sonic-bgp-neighbor/BGP_NEIGHBOR/BGP_NEIGHBOR_LIST"
                .to_string(),
            key: key("|", &["vrf_name", "neighbor"], &[("vrf_name", "default")]),
            fields: fields(&[
                ("asn", "asn"),
                ("holdtime", "holdtime"),
                ("keepalive", "keepalive"),
                ("local_addr", "local_addr"),
                ("name", "name"),
                ("peer_group_name", "peer_group_name"),
            ]),
            constraints: constraints(&[
                (
                    "neighbor",
                    constraint(None, None, Some(FieldKind::Cidr), true, false),
                ),
                (
                    "local_addr",
                    constraint(None, None, Some(FieldKind::Cidr), true, false),
                ),
                (
                    "asn",
                    constraint(Some("1..4294967295"), None, None, false, false),
                ),
            ]),
            refs: Vec::new(),
            rank: 60,
        },
    ]
}
