//! Manifest parsing and validation.

use crate::json::{JsonError, JsonKind, JsonValue, parse};
use crate::schema::Schema;
use crate::schema::node::NodeKind;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// Format identifier for a binding manifest.
pub const FORMAT: &str = "yangforge.binding.v1";

/// A constraint kind a manifest may impose on a field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldKind {
    /// An IPv4 or IPv6 address, optionally with a prefix length.
    Cidr,
    /// Six colon- or hyphen-separated hex octets.
    Mac,
    /// An IPv4 address without a prefix length.
    Ipv4,
    /// An IPv6 address without a prefix length.
    Ipv6,
}

impl FieldKind {
    /// Stable lower-case name.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Cidr => "cidr",
            Self::Mac => "mac",
            Self::Ipv4 => "ipv4",
            Self::Ipv6 => "ipv6",
        }
    }

    fn from_name(name: &str) -> Option<Self> {
        match name {
            "cidr" => Some(Self::Cidr),
            "mac" => Some(Self::Mac),
            "ipv4" => Some(Self::Ipv4),
            "ipv6" => Some(Self::Ipv6),
            _ => None,
        }
    }
}

/// A per-field constraint overlay.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConstraintSpec {
    /// Inclusive range expression, such as `1..4094`.
    pub range: Option<String>,
    /// Pattern expression in the documented subset.
    pub pattern: Option<String>,
    /// Address or MAC parser.
    pub kind: Option<FieldKind>,
    /// Whether a prefix must have host bits clear.
    pub canonical: bool,
    /// Whether a MAC must be unicast.
    pub unicast: bool,
}

/// The key shape of a table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeySpec {
    /// Separator between key tokens.
    pub separator: String,
    /// Leaf names in left-to-right order.
    pub leaves: Vec<String>,
    /// Defaults for leading leaves, keyed by leaf name.
    pub defaults: BTreeMap<String, String>,
}

/// A reference from one table to another.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefSpec {
    /// Key leaf or field name in the source table.
    pub leaf: String,
    /// Target table names.
    pub tables: Vec<String>,
    /// Identity (one key) or member (an array element).
    pub kind: RefKind,
}

/// How a reference is stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefKind {
    /// The field names one target key.
    Identity,
    /// The field is an array whose elements name target keys.
    Member,
}

impl RefKind {
    /// Stable lower-case name.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Identity => "identity",
            Self::Member => "member",
        }
    }
}

/// One table binding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Binding {
    /// Format identifier.
    pub format: String,
    /// Module that defines the schema path.
    pub module: String,
    /// config_db table name.
    pub table: String,
    /// Display path of the YANG list.
    pub schema_path: String,
    /// Key shape.
    pub key: KeySpec,
    /// config_db field to YANG leaf.
    pub fields: BTreeMap<String, String>,
    /// Constraint overlays by config_db field.
    pub constraints: BTreeMap<String, ConstraintSpec>,
    /// References.
    pub refs: Vec<RefSpec>,
    /// Tie-break rank.
    pub rank: u32,
}

/// A manifest parse or check failure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BindingError {
    /// Table or file being read.
    pub table: String,
    /// RFC 6901 pointer into the manifest when the failure is JSON-shaped.
    pub pointer: String,
    /// Human-readable reason.
    pub message: String,
}

impl BindingError {
    fn new(table: &str, pointer: &str, message: impl Into<String>) -> Self {
        Self {
            table: table.to_string(),
            pointer: pointer.to_string(),
            message: message.into(),
        }
    }
}

impl fmt::Display for BindingError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "binding `{}`: {} (pointer `{}`)",
            self.table, self.message, self.pointer
        )
    }
}

impl std::error::Error for BindingError {}

/// A set of bindings indexed by table.
#[derive(Debug, Clone, Default)]
pub struct BindingSet {
    /// Bindings by table name.
    pub bindings: BTreeMap<String, Binding>,
}

impl BindingSet {
    /// Builds a set, refusing duplicate table names.
    pub fn new(bindings: Vec<Binding>) -> Result<Self, BindingError> {
        let mut map = BTreeMap::new();
        for mut binding in bindings {
            // Count distinct targets while keeping the manifest order in diagnostics.
            for reference in &mut binding.refs {
                if reference.tables.len() > 1 {
                    let mut seen = BTreeSet::new();
                    reference.tables.retain(|table| seen.insert(table.clone()));
                }
            }
            if let Some(existing) = map.insert(binding.table.clone(), binding) {
                return Err(BindingError::new(
                    &existing.table,
                    "",
                    format!("table is bound twice (first rank {})", existing.rank),
                ));
            }
        }
        Ok(Self { bindings: map })
    }

    /// Looks up a table.
    pub fn get(&self, table: &str) -> Option<&Binding> {
        self.bindings.get(table)
    }

    /// Iterates bindings by table name.
    pub fn iter(&self) -> impl Iterator<Item = &Binding> {
        self.bindings.values()
    }

    /// Checks every binding against a compiled schema.
    pub fn check(&self, schema: &Schema) -> Vec<BindingError> {
        let mut errors = Vec::new();
        for binding in self.bindings.values() {
            let list = match schema.find_display(&binding.schema_path) {
                Ok(id) => id,
                Err(_) => {
                    errors.push(BindingError::new(
                        &binding.table,
                        "/schema_path",
                        format!("schema path `{}` does not resolve", binding.schema_path),
                    ));
                    continue;
                }
            };
            if schema.kind(list) != Some(NodeKind::List) {
                errors.push(BindingError::new(
                    &binding.table,
                    "/schema_path",
                    "schema path is not a list",
                ));
                continue;
            }
            if let Some(module) = schema.module(list)
                && module.name != binding.module
            {
                errors.push(BindingError::new(
                    &binding.table,
                    "/module",
                    format!("schema path belongs to module `{}`", module.name),
                ));
            }
            let mut key_leaves = BTreeSet::new();
            for leaf in &binding.key.leaves {
                let Some(child) = schema.child(list, leaf) else {
                    errors.push(BindingError::new(
                        &binding.table,
                        "/key/leaves",
                        format!("key leaf `{leaf}` is not a child of the list"),
                    ));
                    continue;
                };
                if schema.kind(child) != Some(NodeKind::Leaf) {
                    errors.push(BindingError::new(
                        &binding.table,
                        "/key/leaves",
                        format!("key leaf `{leaf}` is not a leaf"),
                    ));
                }
                key_leaves.insert(leaf.clone());
            }
            for default in binding.key.defaults.keys() {
                if !key_leaves.contains(default) {
                    errors.push(BindingError::new(
                        &binding.table,
                        "/key/defaults",
                        format!("default names non-key leaf `{default}`"),
                    ));
                }
            }
            for (field, leaf) in &binding.fields {
                match find_leaf_under(schema, list, leaf) {
                    Some(_) => {}
                    None => errors.push(BindingError::new(
                        &binding.table,
                        "/fields",
                        format!("field `{field}` maps to unknown leaf `{leaf}`"),
                    )),
                }
            }
            for field in binding.constraints.keys() {
                if !binding.fields.contains_key(field) && !key_leaves.contains(field) {
                    errors.push(BindingError::new(
                        &binding.table,
                        "/constraints",
                        format!("constraint names unmapped field `{field}`"),
                    ));
                }
            }
            for reference in &binding.refs {
                if !binding.fields.contains_key(&reference.leaf)
                    && !key_leaves.contains(&reference.leaf)
                {
                    errors.push(BindingError::new(
                        &binding.table,
                        "/refs",
                        format!("reference names unmapped leaf `{}`", reference.leaf),
                    ));
                }
                for target in &reference.tables {
                    if !self.bindings.contains_key(target) {
                        errors.push(BindingError::new(
                            &binding.table,
                            "/refs",
                            format!("reference names unknown table `{target}`"),
                        ));
                    }
                }
            }
        }
        errors
    }
}

/// Finds a leaf by local name anywhere below a list, through choice and case.
pub fn find_leaf_under(schema: &Schema, root: u32, name: &str) -> Option<u32> {
    leaves_under(schema, root).find(|&node| schema.name(node) == Some(name))
}

pub(super) fn leaves_under(schema: &Schema, root: u32) -> impl Iterator<Item = u32> + '_ {
    let mut stack = vec![root];
    std::iter::from_fn(move || {
        let node = stack.pop()?;
        stack.extend(schema.children(node));
        Some(node)
    })
    .take(crate::limits::MAX_SCHEMA_NODES)
    .skip(1)
    .filter(|&node| matches!(schema.kind(node), Some(NodeKind::Leaf | NodeKind::LeafList)))
}

/// Parses one manifest.
pub fn parse_binding(bytes: &[u8]) -> Result<Binding, BindingError> {
    let doc = parse("binding.json", bytes).map_err(binding_json_error)?;
    let root = &doc.root;
    let table = string(root, "table", "")?;
    let format = string(root, "format", "")?;
    if format != FORMAT {
        return Err(BindingError::new(
            &table,
            "/format",
            format!("expected `{FORMAT}`"),
        ));
    }
    let module = string(root, "module", "")?;
    let schema_path = string(root, "schema_path", "")?;
    let key_value = root
        .get("key")
        .ok_or_else(|| BindingError::new(&table, "/key", "manifest has no key object"))?;
    let separator = string(key_value, "separator", "/key")?;
    if separator.is_empty() {
        return Err(BindingError::new(
            &table,
            "/key/separator",
            "separator must not be empty",
        ));
    }
    let leaves = string_array(key_value, "leaves", "/key")?;
    if leaves.is_empty() {
        return Err(BindingError::new(
            &table,
            "/key/leaves",
            "key needs at least one leaf",
        ));
    }
    let mut defaults = BTreeMap::new();
    if let Some(default_value) = key_value.get("defaults") {
        let Some(members) = default_value.as_object() else {
            return Err(BindingError::new(
                &table,
                "/key/defaults",
                "defaults must be an object",
            ));
        };
        for member in members {
            let Some(value) = member.value.as_str() else {
                return Err(BindingError::new(
                    &table,
                    "/key/defaults",
                    "defaults must be strings",
                ));
            };
            defaults.insert(member.name.clone(), value.to_string());
        }
    }
    let mut fields = BTreeMap::new();
    if let Some(field_value) = root.get("fields") {
        let Some(members) = field_value.as_object() else {
            return Err(BindingError::new(
                &table,
                "/fields",
                "fields must be an object",
            ));
        };
        for member in members {
            let Some(value) = member.value.as_str() else {
                return Err(BindingError::new(
                    &table,
                    "/fields",
                    "field mappings must be strings",
                ));
            };
            fields.insert(member.name.clone(), value.to_string());
        }
    }
    let mut constraints = BTreeMap::new();
    if let Some(constraint_value) = root.get("constraints") {
        let Some(members) = constraint_value.as_object() else {
            return Err(BindingError::new(
                &table,
                "/constraints",
                "constraints must be an object",
            ));
        };
        for member in members {
            constraints.insert(
                member.name.clone(),
                parse_constraint(&table, &member.name, &member.value)?,
            );
        }
    }
    let mut refs = Vec::new();
    if let Some(ref_value) = root.get("refs") {
        let Some(items) = ref_value.as_array() else {
            return Err(BindingError::new(&table, "/refs", "refs must be an array"));
        };
        for (index, item) in items.iter().enumerate() {
            let pointer = format!("/refs/{index}");
            let leaf = string(item, "leaf", &pointer)?;
            let tables = string_array(item, "tables", &pointer)?;
            let kind = match string(item, "kind", &pointer)?.as_str() {
                "identity" => RefKind::Identity,
                "member" => RefKind::Member,
                other => {
                    return Err(BindingError::new(
                        &table,
                        &pointer,
                        format!("unknown reference kind `{other}`"),
                    ));
                }
            };
            refs.push(RefSpec { leaf, tables, kind });
        }
    }
    let rank = root
        .get("rank")
        .and_then(|value| match &value.kind {
            crate::json::JsonKind::Number(text) => text.parse::<u32>().ok(),
            _ => None,
        })
        .unwrap_or(0);
    Ok(Binding {
        format,
        module,
        table,
        schema_path,
        key: KeySpec {
            separator,
            leaves,
            defaults,
        },
        fields,
        constraints,
        refs,
        rank,
    })
}

fn parse_constraint(
    table: &str,
    field: &str,
    value: &JsonValue,
) -> Result<ConstraintSpec, BindingError> {
    let pointer = format!("/constraints/{field}");
    let mut constraint = ConstraintSpec::default();
    if let Some(range) = value.get("range") {
        let Some(text) = range.as_str() else {
            return Err(BindingError::new(table, &pointer, "range must be a string"));
        };
        constraint.range = Some(text.to_string());
    }
    if let Some(pattern) = value.get("pattern") {
        let Some(text) = pattern.as_str() else {
            return Err(BindingError::new(
                table,
                &pointer,
                "pattern must be a string",
            ));
        };
        constraint.pattern = Some(text.to_string());
    }
    if let Some(kind) = value.get("kind") {
        let Some(name) = kind.as_str() else {
            return Err(BindingError::new(table, &pointer, "kind must be a string"));
        };
        constraint.kind = FieldKind::from_name(name);
        if constraint.kind.is_none() {
            return Err(BindingError::new(
                table,
                &pointer,
                format!("unknown constraint kind `{name}`"),
            ));
        }
    }
    if let Some(canonical) = value.get("canonical") {
        constraint.canonical = parse_flag(table, field, "canonical", canonical)?;
    }
    if let Some(unicast) = value.get("unicast") {
        constraint.unicast = parse_flag(table, field, "unicast", unicast)?;
    }
    Ok(constraint)
}

fn parse_flag(
    table: &str,
    field: &str,
    name: &str,
    value: &JsonValue,
) -> Result<bool, BindingError> {
    match &value.kind {
        JsonKind::Bool(flag) => Ok(*flag),
        JsonKind::String(text) if text == "true" => Ok(true),
        JsonKind::String(text) if text == "false" => Ok(false),
        _ => Err(BindingError::new(
            table,
            &format!("/constraints/{field}/{name}"),
            format!("`{name}` must be a boolean"),
        )),
    }
}

fn string(value: &JsonValue, name: &str, pointer: &str) -> Result<String, BindingError> {
    let Some(member) = value.get(name) else {
        return Err(BindingError::new(
            pointer,
            pointer,
            format!("missing `{name}`"),
        ));
    };
    member
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| BindingError::new(pointer, pointer, format!("`{name}` must be a string")))
}

fn string_array(value: &JsonValue, name: &str, pointer: &str) -> Result<Vec<String>, BindingError> {
    let Some(member) = value.get(name) else {
        return Err(BindingError::new(
            pointer,
            pointer,
            format!("missing `{name}`"),
        ));
    };
    let Some(items) = member.as_array() else {
        return Err(BindingError::new(
            pointer,
            pointer,
            format!("`{name}` must be an array"),
        ));
    };
    let mut out = Vec::new();
    for item in items {
        let Some(text) = item.as_str() else {
            return Err(BindingError::new(
                pointer,
                pointer,
                format!("`{name}` must contain strings"),
            ));
        };
        out.push(text.to_string());
    }
    Ok(out)
}

fn binding_json_error(error: JsonError) -> BindingError {
    BindingError {
        table: "manifest".to_string(),
        pointer: error.pointer,
        message: format!("{}: {}", error.code, error.message),
    }
}

/// Serializes a binding as pretty JSON, used by the fixture generator.
pub fn binding_json(binding: &Binding) -> Result<String, BindingError> {
    let mut out = String::new();
    out.push_str("{\n");
    out.push_str(&format!("  \"format\": \"{}\",\n", binding.format));
    out.push_str(&format!("  \"module\": \"{}\",\n", binding.module));
    out.push_str(&format!("  \"table\": \"{}\",\n", binding.table));
    out.push_str(&format!(
        "  \"schema_path\": \"{}\",\n",
        binding.schema_path
    ));
    out.push_str("  \"key\": {\n");
    out.push_str(&format!(
        "    \"separator\": \"{}\",\n",
        binding.key.separator
    ));
    out.push_str("    \"leaves\": [");
    for (index, leaf) in binding.key.leaves.iter().enumerate() {
        if index > 0 {
            out.push_str(", ");
        }
        out.push_str(&format!("\"{leaf}\""));
    }
    out.push_str("],\n");
    out.push_str("    \"defaults\": {");
    for (index, (name, value)) in binding.key.defaults.iter().enumerate() {
        if index > 0 {
            out.push_str(", ");
        }
        out.push_str(&format!("\"{name}\": \"{value}\""));
    }
    out.push_str("}\n  },\n");
    out.push_str("  \"fields\": {");
    for (index, (name, leaf)) in binding.fields.iter().enumerate() {
        if index > 0 {
            out.push_str(", ");
        }
        out.push_str(&format!("\"{name}\": \"{leaf}\""));
    }
    out.push_str("},\n");
    out.push_str("  \"constraints\": {");
    for (index, (name, constraint)) in binding.constraints.iter().enumerate() {
        if index > 0 {
            out.push_str(", ");
        }
        out.push_str(&format!("\"{name}\": {{"));
        let mut parts = Vec::new();
        if let Some(range) = &constraint.range {
            parts.push(format!("\"range\": \"{range}\""));
        }
        if let Some(pattern) = &constraint.pattern {
            parts.push(format!("\"pattern\": \"{pattern}\""));
        }
        if let Some(kind) = constraint.kind {
            parts.push(format!("\"kind\": \"{}\"", kind.as_str()));
        }
        if constraint.canonical {
            parts.push("\"canonical\": true".to_string());
        }
        if constraint.unicast {
            parts.push("\"unicast\": true".to_string());
        }
        out.push_str(&parts.join(", "));
        out.push('}');
    }
    out.push_str("},\n");
    out.push_str("  \"refs\": [");
    for (index, reference) in binding.refs.iter().enumerate() {
        if index > 0 {
            out.push_str(", ");
        }
        out.push_str(&format!(
            "{{\"leaf\": \"{}\", \"tables\": [{}], \"kind\": \"{}\"}}",
            reference.leaf,
            reference
                .tables
                .iter()
                .map(|table| format!("\"{table}\""))
                .collect::<Vec<_>>()
                .join(", "),
            reference.kind.as_str()
        ));
    }
    out.push_str("],\n");
    out.push_str(&format!("  \"rank\": {}\n", binding.rank));
    out.push_str("}\n");
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::{FORMAT, RefKind, binding_json, parse_binding};

    const MANIFEST: &str = r#"{
      "format": "yangforge.binding.v1",
      "module": "sonic-port",
      "table": "PORT",
      "schema_path": "/sonic-port:sonic-port/PORT/PORT_LIST",
      "key": {"separator": "|", "leaves": ["name"], "defaults": {}},
      "fields": {"mtu": "mtu"},
      "constraints": {"mtu": {"range": "68..9216"}},
      "refs": [],
      "rank": 10
    }"#;

    #[test]
    fn a_manifest_parses_with_its_key_and_constraints() {
        let result = parse_binding(MANIFEST.as_bytes());
        assert!(result.is_ok());
        let Ok(binding) = result else { return };
        assert_eq!(binding.format, FORMAT);
        assert_eq!(binding.table, "PORT");
        assert_eq!(binding.key.leaves, vec!["name"]);
        assert_eq!(
            binding
                .constraints
                .get("mtu")
                .and_then(|c| c.range.as_deref()),
            Some("68..9216")
        );
        assert_eq!(binding.rank, 10);
    }

    #[test]
    fn a_json_boolean_constraint_survives_a_round_trip() {
        let manifest = MANIFEST.replace(
            "\"constraints\": {\"mtu\": {\"range\": \"68..9216\"}}",
            "\"constraints\": {\"name\": {\"kind\": \"mac\", \"canonical\": true, \"unicast\": true}}",
        );
        let parsed = parse_binding(manifest.as_bytes()).expect("parse");
        let constraint = parsed.constraints.get("name").expect("constraint");
        assert!(constraint.canonical);
        assert!(constraint.unicast);
        let rendered = binding_json(&parsed).expect("render");
        let reparsed = parse_binding(rendered.as_bytes()).expect("reparse");
        let constraint = reparsed.constraints.get("name").expect("constraint");
        assert!(constraint.canonical);
        assert!(constraint.unicast);
    }

    #[test]
    fn a_constraint_flag_rejects_a_non_boolean() {
        let manifest = MANIFEST.replace(
            "\"constraints\": {\"mtu\": {\"range\": \"68..9216\"}}",
            "\"constraints\": {\"mtu\": {\"range\": \"68..9216\", \"canonical\": 1}}",
        );
        let error = parse_binding(manifest.as_bytes()).expect_err("flag type");
        assert!(error.message.contains("canonical"), "{}", error.message);
    }

    #[test]
    fn a_reference_keeps_its_kind() {
        let manifest = MANIFEST.replace(
            "\"refs\": []",
            "\"refs\": [{\"leaf\": \"name\", \"tables\": [\"VLAN\"], \"kind\": \"identity\"}]",
        );
        let result = parse_binding(manifest.as_bytes());
        assert!(result.is_ok());
        let Ok(binding) = result else { return };
        assert_eq!(binding.refs.len(), 1);
        assert_eq!(
            binding.refs.first().map(|reference| reference.kind),
            Some(RefKind::Identity)
        );
    }
}
