//! The validation rule engine.

use crate::binding::BindingSet;
use crate::binding::manifest::{Binding, ConstraintSpec, FieldKind};
use crate::binding::references::{BoundLists, reference_values};
use crate::configdb::Projected;
use crate::configdb::import::{ProjectionKind, row_field_pointer};
use crate::error::Severity;
use crate::instance::tree::Row;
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
use crate::validate::references::{ReferenceChecks, RowTargets};
use crate::validate::report::ValidationReport;
use crate::validate::xpath_context::ValidationXPath;
use std::borrow::Cow;
use std::collections::BTreeSet;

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

    let lists = BoundLists::new(schema, bindings);
    let mut context = ValidationContext {
        schema,
        projected,
        xpath: ValidationXPath::new(schema, bindings, &projected.instance, &lists),
        references: ReferenceChecks::new(schema, &lists, projected),
    };
    let mut checked_containers = BTreeSet::new();
    for binding in bindings.iter() {
        validate_binding(
            &mut context,
            binding,
            &mut findings,
            &mut checked_containers,
        );
    }
    crate::validate::sonic::validate_vlan_conflicts(projected, &mut findings, text);
    ValidationReport::from_findings(&findings, projected.coverage.clone(), strict)
}

struct ValidationContext<'a> {
    schema: &'a Schema,
    projected: &'a Projected,
    xpath: ValidationXPath<'a>,
    references: ReferenceChecks<'a>,
}

fn validate_binding<'a>(
    context: &mut ValidationContext<'a>,
    binding: &'a Binding,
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
            let excluded = schema
                .excluded
                .iter()
                .any(|excluded| excluded.path.ends_with(last_segment(&binding.schema_path)));
            for row in table.rows.values() {
                context.references.manifest(binding, None, row, findings);
                if excluded {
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
    let module = schema.module(list).map(|module| module.name.as_str());
    let containers = constrained_containers(schema, list);
    for row in table.rows.values() {
        check_row_values(context, binding, row, list, module, findings);
        for (config_field, schema_leaf) in &binding.fields {
            if row.fields.contains_key(config_field) {
                continue;
            }
            let Some(node) = context.references.lists.field(&binding.table, config_field) else {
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
                        module: module.map(str::to_string),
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
                module,
                field: None,
                value: None,
                containers: Some(&containers),
            };
            check.run();
        }
        context
            .references
            .manifest(binding, Some(list), row, findings);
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
            module,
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
    pointer: Cow<'a, str>,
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
        FindingBuilder {
            class,
            severity: None,
            pointer: self.pointer.to_string(),
            table: self.table,
            key: self.key,
            field: Some(self.field),
            value: Some(self.value.to_string()),
            schema_path: Some(self.schema.display_path(self.node)),
            module: self.module.map(str::to_string),
            span: self.span,
            message: message.into(),
            source,
        }
        .build(self.text)
    }
}

fn check_row_values<'a>(
    context: &mut ValidationContext<'a>,
    binding: &'a Binding,
    row: &'a Row,
    list: u32,
    module: Option<&str>,
    findings: &mut Findings,
) {
    let schema = context.schema;
    let text = context.projected.doc.text.as_str();
    let lists = context.references.lists;
    let mut row_targets = RowTargets::default();
    let mut check = |site: ValueSite<'_>| {
        check_value(&site, &context.xpath, findings);
        if let Some((class, message)) =
            context
                .references
                .leafref(binding, site.node, row, site.value, &mut row_targets)
        {
            findings.push(site.finding(class, message));
        }
    };
    let reference_covered = |field: &str| {
        binding.refs.iter().any(|reference| {
            reference.leaf == field
                && reference_values(binding, row, field, reference.kind).is_some()
        })
    };
    for key in &binding.key.leaves {
        let (Some(value), Some(node)) = (row.normalized.get(key), schema.child(list, key)) else {
            continue;
        };
        check(ValueSite {
            schema,
            text,
            table: &binding.table,
            key: &row.key_text,
            field: key,
            value,
            pointer: Cow::Borrowed(&row.pointer),
            span: row.span,
            node,
            module,
            constraint: binding.constraints.get(key),
            reference_covered: reference_covered(key),
        });
    }
    for field in binding.fields.keys() {
        let (Some(value), Some(node)) = (row.fields.get(field), lists.field(&binding.table, field))
        else {
            continue;
        };
        let (values, array) = match value {
            FieldValue::Scalar(value) => (std::slice::from_ref(value), false),
            FieldValue::Array(values) => (values.as_slice(), true),
        };
        let base = row_field_pointer(row, field);
        let span = row.field_spans.get(field).copied().unwrap_or(row.span);
        let constraint = binding.constraints.get(field);
        let reference_covered = reference_covered(field);
        for (index, value) in values.iter().enumerate() {
            let pointer = if array {
                Cow::Owned(format!("{base}/{index}"))
            } else {
                Cow::Borrowed(base.as_str())
            };
            check(ValueSite {
                schema,
                text,
                table: &binding.table,
                key: &row.key_text,
                field,
                value,
                pointer,
                span,
                node,
                module,
                constraint,
                reference_covered,
            });
        }
    }
}

fn check_value(site: &ValueSite<'_>, xpath: &ValidationXPath<'_>, findings: &mut Findings) {
    let Some(type_def) = site.schema.type_of(site.node) else {
        return;
    };
    let unsupported = type_def.is_unverifiable();
    if let Some(unsupported) = unsupported
        && (unsupported.kind != UnsupportedKind::Leafref
            || (type_def.leafref_path.is_none() && !site.reference_covered))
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
            pointer: site.pointer.as_ref(),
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
