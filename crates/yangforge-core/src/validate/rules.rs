//! The validation rule engine.

use crate::binding::manifest::{Binding, ConstraintSpec, FieldKind, RefKind, RefSpec};
use crate::binding::{BindingSet, find_leaf_under};
use crate::configdb::Projected;
use crate::configdb::import::ProjectionKind;
use crate::error::Severity;
use crate::instance::value::FieldValue;
use crate::schema::node::{NodeKind, flags};
use crate::schema::pattern::{Match, Pattern};
use crate::schema::types::{BaseType, TypeDef, TypeError, UnsupportedKind};
use crate::schema::xpath;
use crate::schema::xpath::XPathSupport;
use crate::schema::{Constraint, Schema};
use crate::span::Span;
use crate::validate::cidr::parse_cidr;
use crate::validate::findings::{
    ConstraintSource, Finding, FindingBuilder, FindingClass, Findings,
};
use crate::validate::mac::parse_mac;
use crate::validate::report::ValidationReport;
use crate::validate::xpath_context::ValidationXPath;
use std::collections::{BTreeMap, BTreeSet};

/// Validates one projected snapshot.
pub fn validate(
    schema: &Schema,
    bindings: &BindingSet,
    projected: &Projected,
    strict: bool,
) -> ValidationReport {
    let mut findings = Findings::new();
    let text = projected.doc.text.as_str();
    for issue in &projected.issues {
        let class = match issue.kind {
            ProjectionKind::KeyShape => FindingClass::KeyShape,
            ProjectionKind::MissingKey => FindingClass::MissingKey,
            ProjectionKind::DuplicateKey => FindingClass::DuplicateKey,
            ProjectionKind::InvalidType => FindingClass::InvalidType,
            ProjectionKind::UnmappedTable => FindingClass::UnmappedTable,
            ProjectionKind::UnknownField => FindingClass::UnknownField,
        };
        let severity = if strict
            && matches!(
                class,
                FindingClass::UnmappedTable | FindingClass::UnknownField
            ) {
            Some(Severity::Error)
        } else {
            None
        };
        findings.push(
            FindingBuilder {
                class,
                severity,
                pointer: issue.pointer.clone(),
                table: &issue.table,
                key: &issue.key,
                field: issue.field.as_deref(),
                value: None,
                schema_path: None,
                module: None,
                span: issue.span,
                message: issue.message.clone(),
                source: Some(
                    if matches!(
                        class,
                        FindingClass::UnmappedTable | FindingClass::UnknownField
                    ) {
                        ConstraintSource::Binding
                    } else {
                        ConstraintSource::Yang
                    },
                ),
            }
            .build(text),
        );
    }

    let context = ValidationContext::new(schema, bindings, projected);
    let mut checked_containers = BTreeSet::new();
    for binding in bindings.iter() {
        validate_binding(&context, binding, &mut findings, &mut checked_containers);
    }
    crate::validate::sonic::validate_vlan_conflicts(projected, &mut findings, text);
    ValidationReport::from_findings(&findings, projected.coverage.clone(), strict)
}

/// Schema, instance, XPath adapter, and the list-to-binding index shared by one
/// validation run.
struct ValidationContext<'a> {
    schema: &'a Schema,
    projected: &'a Projected,
    list_bindings: BTreeMap<u32, &'a Binding>,
    xpath: ValidationXPath<'a>,
}

impl<'a> ValidationContext<'a> {
    fn new(schema: &'a Schema, bindings: &'a BindingSet, projected: &'a Projected) -> Self {
        let mut list_bindings = BTreeMap::new();
        for binding in bindings.iter() {
            if let Ok(list) = schema.find_display(&binding.schema_path) {
                list_bindings.insert(list, binding);
            }
        }
        Self {
            schema,
            projected,
            list_bindings,
            xpath: ValidationXPath::new(schema, bindings, &projected.instance),
        }
    }
}

fn validate_binding(
    context: &ValidationContext<'_>,
    binding: &Binding,
    findings: &mut Findings,
    checked_containers: &mut BTreeSet<u32>,
) {
    let schema = context.schema;
    let projected = context.projected;
    let text = projected.doc.text.as_str();
    let Some(table) = projected.instance.table(&binding.table) else {
        return;
    };
    let list = match schema.find_display(&binding.schema_path) {
        Ok(list) => list,
        Err(_) => {
            if schema
                .excluded
                .iter()
                .any(|excluded| excluded.path.ends_with(&last_segment(&binding.schema_path)))
            {
                for row in table.rows.values() {
                    findings.push(
                        FindingBuilder {
                            class: FindingClass::NodeNotEnabled,
                            severity: None,
                            pointer: row.pointer.clone(),
                            table: &binding.table,
                            key: &row.key_text,
                            field: None,
                            value: None,
                            schema_path: Some(binding.schema_path.clone()),
                            module: Some(binding.module.clone()),
                            span: row.span,
                            message: format!(
                                "row targets `{}`, which a disabled feature excludes",
                                binding.schema_path
                            ),
                            source: None,
                        }
                        .build(text),
                    );
                }
            }
            return;
        }
    };
    let module = schema.module(list).map(|module| module.name.clone());
    let containers = constrained_containers(schema, list);
    for row in table.rows.values() {
        for_each_row_value(
            schema,
            text,
            binding,
            row,
            list,
            module.as_deref(),
            |site| {
                check_value(&site, &context.xpath, findings);
            },
        );
        for (config_field, schema_leaf) in &binding.fields {
            if row.fields.contains_key(config_field) {
                continue;
            }
            let Some(node) = find_leaf_under(schema, list, schema_leaf) else {
                continue;
            };
            if schema.mandatory_effective.contains(&node) && !schema.defaults.contains_key(&node) {
                findings.push(
                    FindingBuilder {
                        class: FindingClass::MissingMandatory,
                        severity: None,
                        pointer: row.pointer.clone(),
                        table: &binding.table,
                        key: &row.key_text,
                        field: Some(config_field),
                        value: None,
                        schema_path: Some(schema.display_path(node)),
                        module: module.clone(),
                        span: row.span,
                        message: format!("mandatory leaf `{schema_leaf}` is absent from the row"),
                        source: None,
                    }
                    .build(text),
                );
            }
        }
        {
            let mut check = XPathCheck {
                schema,
                xpath: &context.xpath,
                findings,
                text,
                table: &binding.table,
                key: &row.key_text,
                pointer: &row.pointer,
                span: row.span,
                node: list,
                module: module.as_deref(),
                field: None,
                value: None,
                containers: Some(&containers),
            };
            check.run();
        }
        for reference in &binding.refs {
            check_reference(context, binding, list, row, reference, findings);
        }
        check_leafrefs(context, binding, list, row, findings);
    }
    if let Some(row) = table.rows.values().next() {
        let mut check = XPathCheck {
            schema,
            xpath: &context.xpath,
            findings,
            text,
            table: &binding.table,
            key: &row.key_text,
            pointer: &row.pointer,
            span: row.span,
            node: list,
            module: module.as_deref(),
            field: None,
            value: None,
            containers: None,
        };
        check.check_above_list_containers(checked_containers);
    }
}

struct ValueSite<'a> {
    schema: &'a Schema,
    text: &'a str,
    table: &'a str,
    key: &'a str,
    field: &'a str,
    value: &'a str,
    pointer: String,
    span: Span,
    node: u32,
    module: Option<&'a str>,
    constraint: Option<&'a ConstraintSpec>,
    reference_covered: bool,
}

impl<'a> ValueSite<'a> {
    /// A finding whose evidence is this site.
    fn finding(&self, class: FindingClass, message: impl Into<String>) -> Finding {
        self.finding_with(class, message, None)
    }

    /// A finding whose evidence is this site and whose source is explicit.
    fn finding_with(
        &self,
        class: FindingClass,
        message: impl Into<String>,
        source: Option<ConstraintSource>,
    ) -> Finding {
        self.finding_at(self.node, class, message, source)
    }

    /// A finding at another schema node, reusing this site's value evidence.
    fn finding_at(
        &self,
        node: u32,
        class: FindingClass,
        message: impl Into<String>,
        source: Option<ConstraintSource>,
    ) -> Finding {
        FindingBuilder {
            class,
            severity: None,
            pointer: self.pointer.clone(),
            table: self.table,
            key: self.key,
            field: Some(self.field),
            value: Some(self.value.to_string()),
            schema_path: Some(self.schema.display_path(node)),
            module: self.module.map(str::to_string),
            span: self.span,
            message: message.into(),
            source,
        }
        .build(self.text)
    }
}

/// Visits every key, mapped scalar field, and array element in one row.
///
/// A key comes from `normalized`, a field from `fields`, and an array element
/// points at its own RFC 6901 member. Keeping this walk in one place means the
/// validator, the reference check, and the leafref check cannot disagree about
/// which values a row carries.
fn for_each_row_value<'a>(
    schema: &'a Schema,
    text: &'a str,
    binding: &'a Binding,
    row: &'a crate::instance::tree::Row,
    list: u32,
    module: Option<&'a str>,
    mut visit: impl FnMut(ValueSite<'a>),
) {
    for key_leaf in &binding.key.leaves {
        let Some(value) = row.normalized.get(key_leaf) else {
            continue;
        };
        let Some(node) = schema.child(list, key_leaf) else {
            continue;
        };
        visit(ValueSite {
            schema,
            text,
            table: &binding.table,
            key: &row.key_text,
            field: key_leaf,
            value,
            pointer: row.pointer.clone(),
            span: row.span,
            node,
            module,
            constraint: binding.constraints.get(key_leaf),
            reference_covered: binding
                .refs
                .iter()
                .any(|reference| reference.leaf == *key_leaf),
        });
    }
    for (config_field, schema_leaf) in &binding.fields {
        let Some(node) = find_leaf_under(schema, list, schema_leaf) else {
            continue;
        };
        let span = row
            .field_spans
            .get(config_field)
            .copied()
            .unwrap_or(row.span);
        let pointer =
            crate::configdb::import::field_pointer(&binding.table, &row.key_text, config_field);
        let constraint = binding.constraints.get(config_field);
        let reference_covered = binding
            .refs
            .iter()
            .any(|reference| reference.leaf == *config_field);
        match row.fields.get(config_field) {
            Some(FieldValue::Scalar(value)) => visit(ValueSite {
                schema,
                text,
                table: &binding.table,
                key: &row.key_text,
                field: config_field,
                value,
                pointer,
                span,
                node,
                module,
                constraint,
                reference_covered,
            }),
            Some(FieldValue::Array(values)) => {
                for (index, value) in values.iter().enumerate() {
                    visit(ValueSite {
                        schema,
                        text,
                        table: &binding.table,
                        key: &row.key_text,
                        field: config_field,
                        value,
                        pointer: format!("{pointer}/{index}"),
                        span,
                        node,
                        module,
                        constraint,
                        reference_covered,
                    });
                }
            }
            None => {}
        }
    }
}

fn check_value(site: &ValueSite<'_>, xpath: &ValidationXPath<'_>, findings: &mut Findings) {
    let Some(type_def) = site.schema.type_of(site.node) else {
        return;
    };
    let unsupported = type_def.is_unverifiable();
    if let Some(unsupported) = unsupported
        && type_def.leafref_path.is_none()
        && !(unsupported.kind == UnsupportedKind::Leafref && site.reference_covered)
    {
        let class = if unsupported.kind == UnsupportedKind::Leafref {
            FindingClass::LeafrefUnverifiable
        } else {
            FindingClass::PatternUnsupported
        };
        findings.push(site.finding(class, unsupported.reason.clone()));
    }
    let mut type_class = None;
    if unsupported.is_none()
        && let Err(error) = type_def.parse(site.value, &site.schema.types)
    {
        type_class = Some(push_type_error(findings, site, &error));
    }
    if let Some(constraint) = site.constraint {
        check_constraint(findings, site, constraint, type_def, type_class);
    }
    {
        let mut check = XPathCheck {
            schema: site.schema,
            xpath,
            findings,
            text: site.text,
            table: site.table,
            key: site.key,
            pointer: &site.pointer,
            span: site.span,
            node: site.node,
            module: site.module,
            field: Some(site.field),
            value: Some(site.value),
            containers: None,
        };
        check.run();
    }
    if unsupported.is_some() {
        return;
    }
    if site
        .schema
        .node(site.node)
        .is_some_and(|node| node.has(flags::DEVIATION))
    {
        findings.push(site.finding(
            FindingClass::DeviationUnapplied,
            "a deviation on this node was not applied",
        ));
    }
}

struct XPathCheck<'a> {
    schema: &'a Schema,
    xpath: &'a ValidationXPath<'a>,
    findings: &'a mut Findings,
    text: &'a str,
    table: &'a str,
    key: &'a str,
    pointer: &'a str,
    span: Span,
    node: u32,
    module: Option<&'a str>,
    field: Option<&'a str>,
    value: Option<&'a str>,
    /// Containers below a bound list whose own constraints are checked once
    /// per row. `None` for a leaf site, whose container constraints are checked
    /// by the row's pass.
    containers: Option<&'a [u32]>,
}

impl XPathCheck<'_> {
    fn run(&mut self) {
        let own = self
            .schema
            .constraints
            .get(&self.node)
            .cloned()
            .unwrap_or_default();
        for constraint in &own {
            self.check(self.node, constraint);
        }
        for ancestor in self.ancestors() {
            let constraints = self
                .schema
                .constraints
                .get(&ancestor)
                .cloned()
                .unwrap_or_default();
            for constraint in &constraints {
                self.check(ancestor, constraint);
            }
        }
        let containers = self.containers;
        if let Some(containers) = containers {
            for &container in containers {
                let constraints = self
                    .schema
                    .constraints
                    .get(&container)
                    .cloned()
                    .unwrap_or_default();
                for constraint in &constraints {
                    self.check(container, constraint);
                }
            }
        }
    }

    /// Checks the constraints on containers above the bound list once for the
    /// container instance. That instance is shared by every row, so a per-row
    /// pass would report one violation once per row and inflate the totals.
    fn check_above_list_containers(&mut self, checked: &mut BTreeSet<u32>) {
        let mut current = self
            .schema
            .node(self.node)
            .map(|node| node.parent)
            .filter(|parent| *parent != crate::schema::node::NO_NODE);
        while let Some(id) = current {
            if self.schema.kind(id) == Some(NodeKind::Container) && checked.insert(id) {
                let constraints = self
                    .schema
                    .constraints
                    .get(&id)
                    .cloned()
                    .unwrap_or_default();
                for constraint in &constraints {
                    self.check(id, constraint);
                }
            }
            current = self
                .schema
                .node(id)
                .map(|node| node.parent)
                .filter(|parent| *parent != crate::schema::node::NO_NODE);
        }
    }

    fn ancestors(&self) -> Vec<u32> {
        let mut ancestors = Vec::new();
        let mut current = self
            .schema
            .node(self.node)
            .map(|node| node.parent)
            .filter(|parent| *parent != crate::schema::node::NO_NODE);
        while let Some(id) = current {
            if matches!(
                self.schema.kind(id),
                Some(NodeKind::Choice | NodeKind::Case)
            ) {
                ancestors.push(id);
            }
            current = self
                .schema
                .node(id)
                .map(|node| node.parent)
                .filter(|parent| *parent != crate::schema::node::NO_NODE);
        }
        ancestors
    }

    fn check(&mut self, constraint_node: u32, constraint: &Constraint) {
        let xpath = self.xpath;
        if let XPathSupport::Unsupported(error) = &constraint.support {
            self.push_unsupported(constraint_node, constraint, &error.to_string());
            return;
        }
        let Ok(expression) = xpath::parse(&constraint.expression) else {
            self.push_unsupported(constraint_node, constraint, "the expression is unsupported");
            return;
        };
        if let Err(reason) = xpath.decidable(&expression, constraint_node) {
            self.push_unsupported(constraint_node, constraint, &reason);
            return;
        }
        let Some(context) = xpath.node_for(self.table, self.key, constraint_node, self.value)
        else {
            return;
        };
        match xpath::evaluate_at(&expression, xpath, context) {
            Ok(true) => {}
            Ok(false) => self.push_violation(constraint_node, constraint),
            Err(error) => {
                self.push_unsupported(constraint_node, constraint, &error.reason);
            }
        }
    }

    fn push_violation(&mut self, constraint_node: u32, constraint: &Constraint) {
        let (class, keyword) = match constraint.kind {
            crate::schema::ConstraintKind::Must => (FindingClass::MustViolation, "must"),
            crate::schema::ConstraintKind::When => (FindingClass::WhenViolation, "when"),
        };
        let finding = self.finding(
            class,
            constraint_node,
            format!("{keyword} `{}` is false", constraint.expression),
        );
        self.findings.push(finding);
    }

    fn push_unsupported(&mut self, constraint_node: u32, constraint: &Constraint, reason: &str) {
        let keyword = match constraint.kind {
            crate::schema::ConstraintKind::Must => "must",
            crate::schema::ConstraintKind::When => "when",
        };
        let finding = self.finding(
            FindingClass::XPathUnsupported,
            constraint_node,
            format!("{keyword} `{}`: {reason}", constraint.expression),
        );
        self.findings.push(finding);
    }

    fn finding(&self, class: FindingClass, node: u32, message: String) -> Finding {
        FindingBuilder {
            class,
            severity: None,
            pointer: self.pointer.to_string(),
            table: self.table,
            key: self.key,
            field: self.field,
            value: self.value.map(str::to_string),
            schema_path: Some(self.schema.display_path(node)),
            module: self.module.map(str::to_string),
            span: self.span,
            message,
            source: None,
        }
        .build(self.text)
    }
}

fn constrained_containers(schema: &Schema, list: u32) -> Vec<u32> {
    let mut found = Vec::new();
    let mut stack: Vec<u32> = schema.children(list).collect();
    while let Some(id) = stack.pop() {
        match schema.kind(id) {
            Some(NodeKind::Choice | NodeKind::Case) => stack.extend(schema.children(id)),
            Some(NodeKind::Container) => {
                if schema.constraints.contains_key(&id) {
                    found.push(id);
                }
                stack.extend(schema.children(id));
            }
            _ => {}
        }
    }
    found.sort_unstable();
    found
}

fn push_type_error(
    findings: &mut Findings,
    site: &ValueSite<'_>,
    error: &TypeError,
) -> FindingClass {
    let (class, message) = match error {
        TypeError::InvalidLexical { .. } => (FindingClass::InvalidType, error.to_string()),
        TypeError::Range { .. } | TypeError::Length { .. } => {
            (FindingClass::RangeViolation, error.to_string())
        }
        TypeError::Pattern { .. } => (FindingClass::PatternMismatch, error.to_string()),
        TypeError::Unsupported { kind, .. } => {
            let class = if *kind == UnsupportedKind::Leafref {
                FindingClass::LeafrefUnverifiable
            } else {
                FindingClass::PatternUnsupported
            };
            (class, error.to_string())
        }
    };
    findings.push(site.finding(class, message));
    class
}

fn check_constraint(
    findings: &mut Findings,
    site: &ValueSite<'_>,
    constraint: &ConstraintSpec,
    type_def: &TypeDef,
    type_error: Option<FindingClass>,
) {
    if let Some(range) = &constraint.range
        && type_error != Some(FindingClass::RangeViolation)
        && let Some((low, high)) = parse_range(range)
    {
        let parsed = if type_def.base == BaseType::Decimal64 {
            crate::resolve::typedef::decimal_value(site.value, type_def.fraction_digits)
        } else {
            crate::schema::types::parse_integer(site.value)
        };
        if let Some(parsed) = parsed
            && (parsed < low || parsed > high)
        {
            findings.push(site.finding_with(
                FindingClass::RangeViolation,
                format!("value is outside the binding range `{range}`"),
                Some(ConstraintSource::Binding),
            ));
        }
    }
    if let Some(pattern) = &constraint.pattern
        && type_error != Some(FindingClass::PatternMismatch)
    {
        let compiled = Pattern::compile(pattern, false);
        if compiled.nfa.is_none() {
            findings.push(
                site.finding_with(
                    FindingClass::PatternUnsupported,
                    compiled
                        .unsupported
                        .as_ref()
                        .map_or_else(|| "pattern is unsupported".to_string(), ToString::to_string),
                    Some(ConstraintSource::Binding),
                ),
            );
        } else if compiled.evaluate(site.value) == Match::No {
            findings.push(site.finding_with(
                FindingClass::PatternMismatch,
                format!("value does not match `{pattern}`"),
                Some(ConstraintSource::Binding),
            ));
        }
    }
    match constraint.kind {
        Some(FieldKind::Cidr) => match parse_cidr(site.value, None) {
            Ok(cidr) => {
                if cidr.host_bits_set {
                    if constraint.canonical {
                        findings.push(site.finding_with(
                            FindingClass::InvalidCidr,
                            "prefix has host bits set".to_string(),
                            Some(ConstraintSource::Binding),
                        ));
                    } else {
                        findings.push(site.finding_with(
                            FindingClass::NoncanonicalValue,
                            "prefix has host bits set".to_string(),
                            Some(ConstraintSource::Binding),
                        ));
                    }
                }
            }
            Err(error) => {
                findings.push(site.finding_with(
                    FindingClass::InvalidCidr,
                    error.message,
                    Some(ConstraintSource::Binding),
                ));
            }
        },
        Some(FieldKind::Ipv4 | FieldKind::Ipv6) => {
            let family = if constraint.kind == Some(FieldKind::Ipv4) {
                4
            } else {
                6
            };
            if site.value.contains('/') {
                findings.push(site.finding_with(
                    FindingClass::InvalidCidr,
                    "an address field must not carry a prefix length".to_string(),
                    Some(ConstraintSource::Binding),
                ));
            } else if let Err(error) = parse_cidr(site.value, Some(family)) {
                findings.push(site.finding_with(
                    FindingClass::InvalidCidr,
                    error.message,
                    Some(ConstraintSource::Binding),
                ));
            }
        }
        Some(FieldKind::Mac) => match parse_mac(site.value) {
            Ok(mac) => {
                if constraint.unicast && mac.is_multicast() {
                    findings.push(site.finding_with(
                        FindingClass::InvalidMac,
                        "MAC address has the group bit set".to_string(),
                        Some(ConstraintSource::Binding),
                    ));
                }
                if mac.canonical() != site.value {
                    findings.push(site.finding_with(
                        FindingClass::NoncanonicalValue,
                        format!("canonical form is `{}`", mac.canonical()),
                        Some(ConstraintSource::Binding),
                    ));
                }
            }
            Err(error) => {
                findings.push(site.finding_with(
                    FindingClass::InvalidMac,
                    error.message,
                    Some(ConstraintSource::Binding),
                ));
            }
        },
        None => {}
    }
}

fn check_reference(
    context: &ValidationContext<'_>,
    binding: &Binding,
    list: u32,
    row: &crate::instance::tree::Row,
    reference: &RefSpec,
    findings: &mut Findings,
) {
    let schema = context.schema;
    let projected = context.projected;
    let text = projected.doc.text.as_str();
    let module = schema.module(list).map(|module| module.name.as_str());
    for_each_row_value(schema, text, binding, row, list, module, |site| {
        if site.field != reference.leaf.as_str() {
            return;
        }
        let type_def = schema.type_of(site.node);
        if type_def.is_some_and(|type_def| type_def.leafref_path.is_some()) {
            // The YANG leafref check reports this reference with its target path.
            return;
        }
        let is_leafref = type_def.is_some_and(|type_def| {
            type_def
                .unsupported
                .iter()
                .any(|unsupported| unsupported.kind == UnsupportedKind::Leafref)
        });
        let matches = reference
            .tables
            .iter()
            .filter(|target| projected.instance.row(target, site.value).is_some())
            .count();
        let (class, message) = if matches > 1 {
            (
                FindingClass::RefAmbiguous,
                format!(
                    "`{}` matches rows in more than one target table",
                    site.value
                ),
            )
        } else if matches == 0 {
            (
                if is_leafref && reference.kind == RefKind::Identity {
                    FindingClass::BrokenLeafref
                } else {
                    FindingClass::UnreferencedBinding
                },
                format!(
                    "`{}` names no row in {}",
                    site.value,
                    reference.tables.join(" or ")
                ),
            )
        } else {
            return;
        };
        let source = if is_leafref {
            ConstraintSource::Yang
        } else {
            ConstraintSource::Binding
        };
        findings.push(site.finding_with(class, message, Some(source)));
    });
}

fn check_leafrefs(
    context: &ValidationContext<'_>,
    binding: &Binding,
    list: u32,
    row: &crate::instance::tree::Row,
    findings: &mut Findings,
) {
    let schema = context.schema;
    let projected = context.projected;
    let text = projected.doc.text.as_str();
    let module = schema.module(list).map(|module| module.name.as_str());
    for_each_row_value(schema, text, binding, row, list, module, |site| {
        let Some(type_def) = schema.type_of(site.node) else {
            return;
        };
        let Some(path) = type_def.leafref_path.as_deref() else {
            return;
        };
        if !type_def.require_instance {
            return;
        }
        let Some(target) = type_def.leafref_target else {
            findings.push(site.finding(
                FindingClass::LeafrefUnverifiable,
                format!("leafref target `{path}` is not a bound table"),
            ));
            return;
        };
        let Some(target_table) = binding_table(schema, target, &context.list_bindings) else {
            findings.push(site.finding(
                FindingClass::LeafrefUnverifiable,
                format!("leafref target `{path}` is not a bound table"),
            ));
            return;
        };
        if projected.instance.row(target_table, site.value).is_none() {
            findings.push(site.finding(
                FindingClass::BrokenLeafref,
                format!("leafref `{path}` has no instance in `{target_table}`"),
            ));
        }
    });
}

/// The binding table whose list contains a resolved leafref target.
fn binding_table<'a>(
    schema: &Schema,
    target: u32,
    list_bindings: &'a BTreeMap<u32, &'a Binding>,
) -> Option<&'a str> {
    let mut current = Some(target);
    while let Some(id) = current {
        if schema.kind(id) == Some(NodeKind::List) {
            return list_bindings.get(&id).map(|binding| binding.table.as_str());
        }
        current = schema.data_parent(id);
    }
    None
}

fn parse_range(text: &str) -> Option<(i128, i128)> {
    let (low, high) = match text.split_once("..") {
        Some((low, high)) => (low.trim(), high.trim()),
        None => (text.trim(), text.trim()),
    };
    let low = crate::schema::types::parse_integer(low)?;
    let high = crate::schema::types::parse_integer(high)?;
    Some((low, high))
}

fn last_segment(path: &str) -> &str {
    path.rsplit('/')
        .find(|segment| !segment.is_empty())
        .unwrap_or("")
}
