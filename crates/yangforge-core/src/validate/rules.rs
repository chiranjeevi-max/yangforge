//! The validation rule engine.

use crate::binding::manifest::{Binding, ConstraintSpec, FieldKind, RefKind, RefSpec};
use crate::binding::{BindingSet, find_leaf_under};
use crate::configdb::Projected;
use crate::configdb::import::ProjectionKind;
use crate::error::Severity;
use crate::instance::value::FieldValue;
use crate::schema::node::{NodeKind, flags};
use crate::schema::pattern::{Match, Pattern};
use crate::schema::types::{BaseType, TypeDef, TypeError};
use crate::schema::xpath;
use crate::schema::xpath::XPathSupport;
use crate::schema::{Constraint, Schema};
use crate::span::Span;
use crate::validate::cidr::parse_cidr;
use crate::validate::findings::{ConstraintSource, FindingBuilder, FindingClass, Findings};
use crate::validate::mac::parse_mac;
use crate::validate::report::ValidationReport;
use crate::validate::xpath_context::ValidationXPath;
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

    let xpath = ValidationXPath::new(schema, bindings, &projected.instance);
    let mut checked_containers = BTreeSet::new();
    for binding in bindings.iter() {
        validate_binding(
            schema,
            projected,
            binding,
            &xpath,
            &mut findings,
            &mut checked_containers,
        );
    }
    validate_vlan_conflicts(projected, &mut findings, text);
    ValidationReport::from_findings(&findings, projected.coverage.clone(), strict)
}

fn validate_binding(
    schema: &Schema,
    projected: &Projected,
    binding: &Binding,
    xpath: &ValidationXPath<'_>,
    findings: &mut Findings,
    checked_containers: &mut BTreeSet<u32>,
) {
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
        for key_leaf in &binding.key.leaves {
            let Some(value) = row.normalized.get(key_leaf) else {
                continue;
            };
            let Some(node) = schema.child(list, key_leaf) else {
                continue;
            };
            let site = ValueSite {
                schema,
                text,
                table: &binding.table,
                key: &row.key_text,
                field: key_leaf,
                value,
                pointer: &row.pointer,
                span: row.span,
                node,
                module: module.as_deref(),
                constraint: binding.constraints.get(key_leaf),
                reference_covered: binding
                    .refs
                    .iter()
                    .any(|reference| reference.leaf == *key_leaf),
            };
            check_value(&site, xpath, findings);
        }
        for (config_field, schema_leaf) in &binding.fields {
            let Some(node) = find_leaf_under(schema, list, schema_leaf) else {
                continue;
            };
            let value = row.fields.get(config_field);
            match value {
                Some(FieldValue::Scalar(text_value)) => {
                    let pointer = crate::configdb::import::field_pointer(
                        &binding.table,
                        &row.key_text,
                        config_field,
                    );
                    let span = row
                        .field_spans
                        .get(config_field)
                        .copied()
                        .unwrap_or(row.span);
                    let site = ValueSite {
                        schema,
                        text,
                        table: &binding.table,
                        key: &row.key_text,
                        field: config_field,
                        value: text_value,
                        pointer: &pointer,
                        span,
                        node,
                        module: module.as_deref(),
                        constraint: binding.constraints.get(config_field),
                        reference_covered: binding
                            .refs
                            .iter()
                            .any(|reference| reference.leaf == *config_field),
                    };
                    check_value(&site, xpath, findings);
                }
                Some(FieldValue::Array(values)) => {
                    for (index, text_value) in values.iter().enumerate() {
                        let pointer = format!(
                            "{}/{index}",
                            crate::configdb::import::field_pointer(
                                &binding.table,
                                &row.key_text,
                                config_field
                            )
                        );
                        let span = row
                            .field_spans
                            .get(config_field)
                            .copied()
                            .unwrap_or(row.span);
                        let site = ValueSite {
                            schema,
                            text,
                            table: &binding.table,
                            key: &row.key_text,
                            field: config_field,
                            value: text_value,
                            pointer: &pointer,
                            span,
                            node,
                            module: module.as_deref(),
                            constraint: binding.constraints.get(config_field),
                            reference_covered: binding
                                .refs
                                .iter()
                                .any(|reference| reference.leaf == *config_field),
                        };
                        check_value(&site, xpath, findings);
                    }
                }
                None => {
                    if schema.mandatory_effective.contains(&node)
                        && !schema.defaults.contains_key(&node)
                    {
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
                                message: format!(
                                    "mandatory leaf `{schema_leaf}` is absent from the row"
                                ),
                                source: None,
                            }
                            .build(text),
                        );
                    }
                }
            }
        }
        {
            let mut check = XPathCheck {
                schema,
                xpath,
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
            check_reference(
                schema,
                projected,
                binding,
                list,
                row,
                reference,
                findings,
                text,
                module.as_deref(),
            );
        }
        check_leafrefs(
            schema,
            projected,
            binding,
            list,
            row,
            findings,
            text,
            module.as_deref(),
        );
    }
    if let Some(row) = table.rows.values().next() {
        let mut check = XPathCheck {
            schema,
            xpath,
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
    pointer: &'a str,
    span: Span,
    node: u32,
    module: Option<&'a str>,
    constraint: Option<&'a ConstraintSpec>,
    reference_covered: bool,
}

fn check_value(site: &ValueSite<'_>, xpath: &ValidationXPath<'_>, findings: &mut Findings) {
    let Some(type_def) = site.schema.type_of(site.node) else {
        return;
    };
    let unsupported = type_def.is_unverifiable();
    if let Some(reason) = unsupported
        && type_def.leafref_path.is_none()
        && !(reason.contains("leafref") && site.reference_covered)
    {
        let class = if reason.contains("leafref") {
            FindingClass::LeafrefUnverifiable
        } else {
            FindingClass::PatternUnsupported
        };
        findings.push(
            FindingBuilder {
                class,
                severity: None,
                pointer: site.pointer.to_string(),
                table: site.table,
                key: site.key,
                field: Some(site.field),
                value: Some(site.value.to_string()),
                schema_path: Some(site.schema.display_path(site.node)),
                module: site.module.map(str::to_string),
                span: site.span,
                message: reason.to_string(),
                source: None,
            }
            .build(site.text),
        );
    }
    let mut type_class = None;
    if unsupported.is_none()
        && let Err(error) = type_def.parse(site.value, &site.schema.types)
    {
        type_class = Some(push_type_error(findings, site, &error, type_def));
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
            pointer: site.pointer,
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
        findings.push(
            FindingBuilder {
                class: FindingClass::DeviationUnapplied,
                severity: None,
                pointer: site.pointer.to_string(),
                table: site.table,
                key: site.key,
                field: Some(site.field),
                value: Some(site.value.to_string()),
                schema_path: Some(site.schema.display_path(site.node)),
                module: site.module.map(str::to_string),
                span: site.span,
                message: "a deviation on this node was not applied".to_string(),
                source: None,
            }
            .build(site.text),
        );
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
        self.findings.push(
            FindingBuilder {
                class,
                severity: None,
                pointer: self.pointer.to_string(),
                table: self.table,
                key: self.key,
                field: self.field,
                value: self.value.map(str::to_string),
                schema_path: Some(self.schema.display_path(constraint_node)),
                module: self.module.map(str::to_string),
                span: self.span,
                message: format!("{keyword} `{}` is false", constraint.expression),
                source: None,
            }
            .build(self.text),
        );
    }

    fn push_unsupported(&mut self, constraint_node: u32, constraint: &Constraint, reason: &str) {
        let keyword = match constraint.kind {
            crate::schema::ConstraintKind::Must => "must",
            crate::schema::ConstraintKind::When => "when",
        };
        self.findings.push(
            FindingBuilder {
                class: FindingClass::XPathUnsupported,
                severity: None,
                pointer: self.pointer.to_string(),
                table: self.table,
                key: self.key,
                field: self.field,
                value: self.value.map(str::to_string),
                schema_path: Some(self.schema.display_path(constraint_node)),
                module: self.module.map(str::to_string),
                span: self.span,
                message: format!("{keyword} `{}`: {reason}", constraint.expression),
                source: None,
            }
            .build(self.text),
        );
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
    type_def: &TypeDef,
) -> FindingClass {
    let (class, message) = match error {
        TypeError::InvalidLexical { expected } => {
            (FindingClass::InvalidType, format!("expected {expected}"))
        }
        TypeError::Range { intervals } => (
            FindingClass::RangeViolation,
            format!(
                "value is outside {}",
                intervals
                    .iter()
                    .map(|interval| format!("{}..{}", interval.min, interval.max))
                    .collect::<Vec<_>>()
                    .join(" | ")
            ),
        ),
        TypeError::Length { intervals, length } => (
            FindingClass::RangeViolation,
            format!(
                "length {length} is outside {}",
                intervals
                    .iter()
                    .map(|interval| format!("{}..{}", interval.min, interval.max))
                    .collect::<Vec<_>>()
                    .join(" | ")
            ),
        ),
        TypeError::Pattern {
            expression, offset, ..
        } => (
            FindingClass::PatternMismatch,
            format!(
                "value does not match `{expression}`{}",
                offset.map_or_else(String::new, |offset| format!(" at offset {offset}"))
            ),
        ),
        TypeError::Unsupported { reason } => (FindingClass::PatternUnsupported, reason.clone()),
    };
    let class = if class == FindingClass::PatternUnsupported
        && type_def
            .unsupported
            .iter()
            .any(|reason| reason.contains("leafref"))
    {
        FindingClass::LeafrefUnverifiable
    } else {
        class
    };
    findings.push(
        FindingBuilder {
            class,
            severity: None,
            pointer: site.pointer.to_string(),
            table: site.table,
            key: site.key,
            field: Some(site.field),
            value: Some(site.value.to_string()),
            schema_path: Some(site.schema.display_path(site.node)),
            module: site.module.map(str::to_string),
            span: site.span,
            message,
            source: None,
        }
        .build(site.text),
    );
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
            findings.push(
                FindingBuilder {
                    class: FindingClass::RangeViolation,
                    severity: None,
                    pointer: site.pointer.to_string(),
                    table: site.table,
                    key: site.key,
                    field: Some(site.field),
                    value: Some(site.value.to_string()),
                    schema_path: Some(site.schema.display_path(site.node)),
                    module: site.module.map(str::to_string),
                    span: site.span,
                    message: format!("value is outside the binding range `{range}`"),
                    source: Some(ConstraintSource::Binding),
                }
                .build(site.text),
            );
        }
    }
    if let Some(pattern) = &constraint.pattern
        && type_error != Some(FindingClass::PatternMismatch)
    {
        let compiled = Pattern::compile(pattern, false);
        if compiled.nfa.is_none() {
            findings.push(
                FindingBuilder {
                    class: FindingClass::PatternUnsupported,
                    severity: None,
                    pointer: site.pointer.to_string(),
                    table: site.table,
                    key: site.key,
                    field: Some(site.field),
                    value: Some(site.value.to_string()),
                    schema_path: Some(site.schema.display_path(site.node)),
                    module: site.module.map(str::to_string),
                    span: site.span,
                    message: compiled
                        .unsupported
                        .as_ref()
                        .map_or_else(|| "pattern is unsupported".to_string(), ToString::to_string),
                    source: Some(ConstraintSource::Binding),
                }
                .build(site.text),
            );
        } else if compiled.evaluate(site.value) == Match::No {
            findings.push(
                FindingBuilder {
                    class: FindingClass::PatternMismatch,
                    severity: None,
                    pointer: site.pointer.to_string(),
                    table: site.table,
                    key: site.key,
                    field: Some(site.field),
                    value: Some(site.value.to_string()),
                    schema_path: Some(site.schema.display_path(site.node)),
                    module: site.module.map(str::to_string),
                    span: site.span,
                    message: format!("value does not match `{pattern}`"),
                    source: Some(ConstraintSource::Binding),
                }
                .build(site.text),
            );
        }
    }
    match constraint.kind {
        Some(FieldKind::Cidr) => match parse_cidr(site.value, None) {
            Ok(cidr) => {
                if cidr.host_bits_set {
                    if constraint.canonical {
                        findings.push(
                            FindingBuilder {
                                class: FindingClass::InvalidCidr,
                                severity: None,
                                pointer: site.pointer.to_string(),
                                table: site.table,
                                key: site.key,
                                field: Some(site.field),
                                value: Some(site.value.to_string()),
                                schema_path: Some(site.schema.display_path(site.node)),
                                module: site.module.map(str::to_string),
                                span: site.span,
                                message: "prefix has host bits set".to_string(),
                                source: Some(ConstraintSource::Binding),
                            }
                            .build(site.text),
                        );
                    } else {
                        findings.push(
                            FindingBuilder {
                                class: FindingClass::NoncanonicalValue,
                                severity: None,
                                pointer: site.pointer.to_string(),
                                table: site.table,
                                key: site.key,
                                field: Some(site.field),
                                value: Some(site.value.to_string()),
                                schema_path: Some(site.schema.display_path(site.node)),
                                module: site.module.map(str::to_string),
                                span: site.span,
                                message: "prefix has host bits set".to_string(),
                                source: Some(ConstraintSource::Binding),
                            }
                            .build(site.text),
                        );
                    }
                }
            }
            Err(error) => {
                findings.push(
                    FindingBuilder {
                        class: FindingClass::InvalidCidr,
                        severity: None,
                        pointer: site.pointer.to_string(),
                        table: site.table,
                        key: site.key,
                        field: Some(site.field),
                        value: Some(site.value.to_string()),
                        schema_path: Some(site.schema.display_path(site.node)),
                        module: site.module.map(str::to_string),
                        span: site.span,
                        message: error.message,
                        source: Some(ConstraintSource::Binding),
                    }
                    .build(site.text),
                );
            }
        },
        Some(FieldKind::Ipv4 | FieldKind::Ipv6) => {
            let family = if constraint.kind == Some(FieldKind::Ipv4) {
                4
            } else {
                6
            };
            if site.value.contains('/') {
                findings.push(
                    FindingBuilder {
                        class: FindingClass::InvalidCidr,
                        severity: None,
                        pointer: site.pointer.to_string(),
                        table: site.table,
                        key: site.key,
                        field: Some(site.field),
                        value: Some(site.value.to_string()),
                        schema_path: Some(site.schema.display_path(site.node)),
                        module: site.module.map(str::to_string),
                        span: site.span,
                        message: "an address field must not carry a prefix length".to_string(),
                        source: Some(ConstraintSource::Binding),
                    }
                    .build(site.text),
                );
            } else if let Err(error) = parse_cidr(site.value, Some(family)) {
                findings.push(
                    FindingBuilder {
                        class: FindingClass::InvalidCidr,
                        severity: None,
                        pointer: site.pointer.to_string(),
                        table: site.table,
                        key: site.key,
                        field: Some(site.field),
                        value: Some(site.value.to_string()),
                        schema_path: Some(site.schema.display_path(site.node)),
                        module: site.module.map(str::to_string),
                        span: site.span,
                        message: error.message,
                        source: Some(ConstraintSource::Binding),
                    }
                    .build(site.text),
                );
            }
        }
        Some(FieldKind::Mac) => match parse_mac(site.value) {
            Ok(mac) => {
                if constraint.unicast && mac.is_multicast() {
                    findings.push(
                        FindingBuilder {
                            class: FindingClass::InvalidMac,
                            severity: None,
                            pointer: site.pointer.to_string(),
                            table: site.table,
                            key: site.key,
                            field: Some(site.field),
                            value: Some(site.value.to_string()),
                            schema_path: Some(site.schema.display_path(site.node)),
                            module: site.module.map(str::to_string),
                            span: site.span,
                            message: "MAC address has the group bit set".to_string(),
                            source: Some(ConstraintSource::Binding),
                        }
                        .build(site.text),
                    );
                }
                if mac.canonical() != site.value {
                    findings.push(
                        FindingBuilder {
                            class: FindingClass::NoncanonicalValue,
                            severity: None,
                            pointer: site.pointer.to_string(),
                            table: site.table,
                            key: site.key,
                            field: Some(site.field),
                            value: Some(site.value.to_string()),
                            schema_path: Some(site.schema.display_path(site.node)),
                            module: site.module.map(str::to_string),
                            span: site.span,
                            message: format!("canonical form is `{}`", mac.canonical()),
                            source: Some(ConstraintSource::Binding),
                        }
                        .build(site.text),
                    );
                }
            }
            Err(error) => {
                findings.push(
                    FindingBuilder {
                        class: FindingClass::InvalidMac,
                        severity: None,
                        pointer: site.pointer.to_string(),
                        table: site.table,
                        key: site.key,
                        field: Some(site.field),
                        value: Some(site.value.to_string()),
                        schema_path: Some(site.schema.display_path(site.node)),
                        module: site.module.map(str::to_string),
                        span: site.span,
                        message: error.message,
                        source: Some(ConstraintSource::Binding),
                    }
                    .build(site.text),
                );
            }
        },
        None => {}
    }
}

// A row reference needs the row, its schema node, and the finding sink; the row is the unit.
#[allow(clippy::too_many_arguments)]
fn check_reference(
    schema: &Schema,
    projected: &Projected,
    binding: &Binding,
    list: u32,
    row: &crate::instance::tree::Row,
    reference: &RefSpec,
    findings: &mut Findings,
    text: &str,
    module: Option<&str>,
) {
    let node = if binding.key.leaves.contains(&reference.leaf) {
        schema.child(list, &reference.leaf)
    } else {
        binding
            .fields
            .get(&reference.leaf)
            .and_then(|leaf| find_leaf_under(schema, list, leaf))
    };
    let type_def = node.and_then(|node| schema.type_of(node));
    let is_leafref = type_def.is_some_and(|type_def| {
        type_def.leafref_path.is_some()
            || type_def
                .unsupported
                .iter()
                .any(|reason| reason.contains("leafref"))
    });
    let single_leafref = type_def.is_some_and(|type_def| type_def.leafref_path.is_some());
    if single_leafref {
        // The YANG leafref check reports this reference with its target path.
        return;
    }
    let values: Vec<(String, String)> = match reference.kind {
        RefKind::Identity => {
            let value = if binding.key.leaves.contains(&reference.leaf) {
                row.normalized.get(&reference.leaf).cloned()
            } else {
                row.fields
                    .get(&reference.leaf)
                    .and_then(FieldValue::scalar)
                    .map(str::to_string)
            };
            value
                .map(|value| vec![(value, row.pointer.clone())])
                .unwrap_or_default()
        }
        RefKind::Member => {
            let Some(field) = row.fields.get(&reference.leaf) else {
                return;
            };
            field
                .elements()
                .into_iter()
                .enumerate()
                .map(|(index, value)| {
                    (
                        value.to_string(),
                        format!(
                            "{}/{index}",
                            crate::configdb::import::field_pointer(
                                &binding.table,
                                &row.key_text,
                                &reference.leaf
                            )
                        ),
                    )
                })
                .collect()
        }
    };
    for (value, pointer) in values {
        let mut matches = 0u32;
        for target in &reference.tables {
            if projected.instance.row(target, &value).is_some() {
                matches = matches.saturating_add(1);
            }
        }
        let (class, message) = if matches > 1 {
            (
                FindingClass::RefAmbiguous,
                format!("`{value}` matches rows in more than one target table"),
            )
        } else if matches == 0 {
            (
                if is_leafref && reference.kind == RefKind::Identity {
                    FindingClass::BrokenLeafref
                } else {
                    FindingClass::UnreferencedBinding
                },
                format!(
                    "`{value}` names no row in {}",
                    reference.tables.join(" or ")
                ),
            )
        } else {
            continue;
        };
        findings.push(
            FindingBuilder {
                class,
                severity: None,
                pointer,
                table: &binding.table,
                key: &row.key_text,
                field: Some(&reference.leaf),
                value: Some(value),
                schema_path: node.map(|node| schema.display_path(node)),
                module: module.map(str::to_string),
                span: row
                    .field_spans
                    .get(&reference.leaf)
                    .copied()
                    .unwrap_or(row.span),
                message,
                source: Some(if is_leafref {
                    ConstraintSource::Yang
                } else {
                    ConstraintSource::Binding
                }),
            }
            .build(text),
        );
    }
}

// The leafref walk shares the row and its binding; no caller varies them separately.
#[allow(clippy::too_many_arguments)]
fn check_leafrefs(
    schema: &Schema,
    projected: &Projected,
    binding: &Binding,
    list: u32,
    row: &crate::instance::tree::Row,
    findings: &mut Findings,
    text: &str,
    module: Option<&str>,
) {
    let mut checks: Vec<(&str, u32, String, String)> = Vec::new();
    for key_leaf in &binding.key.leaves {
        let Some(node) = schema.child(list, key_leaf) else {
            continue;
        };
        let Some(value) = row.normalized.get(key_leaf) else {
            continue;
        };
        checks.push((key_leaf, node, value.clone(), row.pointer.clone()));
    }
    for (config_field, schema_leaf) in &binding.fields {
        let Some(node) = find_leaf_under(schema, list, schema_leaf) else {
            continue;
        };
        let Some(field) = row.fields.get(config_field) else {
            continue;
        };
        match field {
            FieldValue::Scalar(value) => {
                checks.push((config_field, node, value.clone(), row.pointer.clone()));
            }
            FieldValue::Array(values) => {
                for (index, value) in values.iter().enumerate() {
                    checks.push((
                        config_field,
                        node,
                        value.clone(),
                        format!(
                            "{}/{index}",
                            crate::configdb::import::field_pointer(
                                &binding.table,
                                &row.key_text,
                                config_field
                            )
                        ),
                    ));
                }
            }
        }
    }
    for (config_field, node, value, pointer) in checks {
        let Some(type_def) = schema.type_of(node) else {
            continue;
        };
        let Some(path) = type_def.leafref_path.as_deref() else {
            continue;
        };
        if !type_def.require_instance {
            continue;
        }
        let Some((target_table, _target_leaf)) = leafref_target(path) else {
            findings.push(
                FindingBuilder {
                    class: FindingClass::LeafrefUnverifiable,
                    severity: None,
                    pointer,
                    table: &binding.table,
                    key: &row.key_text,
                    field: Some(config_field),
                    value: Some(value),
                    schema_path: Some(schema.display_path(node)),
                    module: module.map(str::to_string),
                    span: row.span,
                    message: format!(
                        "leafref target `{path}` is outside the four bound-table shapes"
                    ),
                    source: None,
                }
                .build(text),
            );
            continue;
        };
        if projected.instance.row(target_table, &value).is_none() {
            findings.push(
                FindingBuilder {
                    class: FindingClass::BrokenLeafref,
                    severity: None,
                    pointer,
                    table: &binding.table,
                    key: &row.key_text,
                    field: Some(config_field),
                    value: Some(value.clone()),
                    schema_path: Some(schema.display_path(node)),
                    module: module.map(str::to_string),
                    span: row.span,
                    message: format!("leafref `{path}` has no instance in `{target_table}`"),
                    source: None,
                }
                .build(text),
            );
        }
    }
}

fn leafref_target(path: &str) -> Option<(&'static str, &'static str)> {
    let segments: Vec<&str> = path
        .split('/')
        .filter(|segment| !segment.is_empty())
        .map(|segment| segment.split_once(':').map_or(segment, |(_, name)| name))
        .collect();
    let has = |first: &str, second: &str| {
        segments
            .windows(2)
            .any(|window| window.first() == Some(&first) && window.get(1) == Some(&second))
    };
    if has("VLAN", "VLAN_LIST") {
        Some(("VLAN", "name"))
    } else if has("ACL_TABLE", "ACL_TABLE_LIST") {
        Some(("ACL_TABLE", "ACL_TABLE_NAME"))
    } else if has("PORT", "PORT_LIST") {
        Some(("PORT", "name"))
    } else if has("PORTCHANNEL", "PORTCHANNEL_LIST") {
        Some(("PORTCHANNEL", "name"))
    } else {
        None
    }
}

fn validate_vlan_conflicts(projected: &Projected, findings: &mut Findings, text: &str) {
    let Some(table) = projected.instance.table("VLAN") else {
        return;
    };
    let mut by_id: std::collections::BTreeMap<String, String> = std::collections::BTreeMap::new();
    for row in table.rows.values() {
        let Some(vlanid) = row.fields.get("vlanid").and_then(FieldValue::scalar) else {
            continue;
        };
        if let Some(first) = by_id.insert(vlanid.to_string(), row.key_text.clone()) {
            findings.push(
                FindingBuilder {
                    class: FindingClass::ValueConflict,
                    severity: None,
                    pointer: row.pointer.clone(),
                    table: "VLAN",
                    key: &row.key_text,
                    field: Some("vlanid"),
                    value: Some(vlanid.to_string()),
                    schema_path: None,
                    module: None,
                    span: row.field_spans.get("vlanid").copied().unwrap_or(row.span),
                    message: format!("VLAN id {vlanid} is also used by `{first}`"),
                    source: None,
                }
                .build(text),
            );
        }
        let name_number = row
            .key_text
            .strip_prefix("Vlan")
            .and_then(|digits| digits.parse::<u32>().ok());
        if let Some(number) = name_number
            && number.to_string() != vlanid
        {
            findings.push(
                FindingBuilder {
                    class: FindingClass::ValueConflict,
                    severity: None,
                    pointer: row.pointer.clone(),
                    table: "VLAN",
                    key: &row.key_text,
                    field: Some("vlanid"),
                    value: Some(vlanid.to_string()),
                    schema_path: None,
                    module: None,
                    span: row.span,
                    message: format!("key `{}` and vlanid `{vlanid}` disagree", row.key_text),
                    source: None,
                }
                .build(text),
            );
        }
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
