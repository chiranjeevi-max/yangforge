//! Builds the node slab and type slab from the expanded tree.

use crate::error::DiagCode;
use crate::resolve::refine;
use crate::resolve::{Arena, ExpandedNode, Program};
use crate::schema::node::{NO_NODE, NO_TYPE, Node, NodeKind, flags};
use crate::schema::xpath::{self, XPathSupport};
use crate::schema::{Constraint, ConstraintKind, ModuleInfo, Schema, Unverifiable};
use crate::syntax::{Keyword, Statement};
use std::collections::BTreeMap;

/// Builds the schema from the expanded arena.
pub(crate) fn build(program: &mut Program<'_>, arena: &Arena<'_>) -> Schema {
    let mut schema = Schema::new();
    let mut module_index: BTreeMap<u16, u16> = BTreeMap::new();
    for (index, unit) in program.main_modules.iter().enumerate() {
        let Ok(index) = u16::try_from(index) else {
            continue;
        };
        module_index.insert(*unit, index);
        let Some(ast) = program.ast(*unit) else {
            continue;
        };
        schema.modules.push(ModuleInfo {
            name: ast.name.clone(),
            namespace: ast.namespace.clone().unwrap_or_default(),
            prefix: ast.prefix.clone().unwrap_or_default(),
            revision: ast.revisions.first().map(|revision| revision.date.clone()),
            source: program
                .units
                .get(usize::from(*unit))
                .map(|unit| unit.text.clone())
                .unwrap_or_default(),
        });
    }
    let mut names: BTreeMap<String, u32> = BTreeMap::new();
    for root in &arena.roots {
        if let Some(id) = build_node(
            program,
            &mut schema,
            arena,
            *root,
            NO_NODE,
            true,
            &module_index,
            &mut names,
        ) {
            schema.roots.push(id);
        }
    }
    finish_mandatory(&mut schema);
    schema.features = program.features.values().cloned().collect();
    schema.identities = program.identities.values().cloned().collect();
    schema.excluded = program.excluded.clone();
    schema.index();
    schema
}

// The slab builder cursor (program, schema, arena, module index, names) is one pass.
#[allow(clippy::too_many_arguments)]
fn build_node(
    program: &mut Program<'_>,
    schema: &mut Schema,
    arena: &Arena<'_>,
    expanded_id: u32,
    parent: u32,
    parent_config: bool,
    module_index: &BTreeMap<u16, u16>,
    names: &mut BTreeMap<String, u32>,
) -> Option<u32> {
    let node = arena
        .nodes
        .get(usize::try_from(expanded_id).unwrap_or(usize::MAX))?;
    let module = module_index.get(&node.module).copied()?;
    let mut flags_value = 0u8;
    if node.kind.is_operation() {
        flags_value |= flags::OPERATION;
    }
    let own_config = property(node, Keyword::Config)
        .and_then(Statement::argument)
        .map(|value| value == "true");
    let config = if node.kind.is_operation() {
        false
    } else {
        match own_config {
            Some(true) if !parent_config => {
                program.error(
                    DiagCode::ConfigUnderState,
                    node.unit,
                    property(node, Keyword::Config).map_or(node.span, |statement| statement.span),
                    format!("`config true` node `{}` is under `config false`", node.name),
                );
                false
            }
            Some(value) => value,
            None => parent_config,
        }
    };
    if config {
        flags_value |= flags::CONFIG;
    }
    if node.kind == NodeKind::Container && property(node, Keyword::Presence).is_some() {
        flags_value |= flags::PRESENCE;
    }
    if matches!(
        node.kind,
        NodeKind::Leaf | NodeKind::Choice | NodeKind::Anydata | NodeKind::Anyxml
    ) && property(node, Keyword::Mandatory).and_then(Statement::argument) == Some("true")
    {
        flags_value |= flags::MANDATORY;
    }
    let type_id = if matches!(node.kind, NodeKind::Leaf | NodeKind::LeafList) {
        match crate::resolve::typedef::resolve_leaf_type(
            program, schema, node.unit, node.scope, node.stmt,
        ) {
            Some(id) => id,
            None => NO_TYPE,
        }
    } else {
        NO_TYPE
    };
    let unsupported_type = schema
        .types
        .get(usize::try_from(type_id).unwrap_or(usize::MAX))
        .and_then(|type_def| type_def.is_unverifiable().map(str::to_string));
    if unsupported_type.is_some() {
        flags_value |= flags::UNVERIFIABLE;
    }
    if matches!(node.kind, NodeKind::Anydata | NodeKind::Anyxml) {
        flags_value |= flags::UNVERIFIABLE;
    }
    let name_id = if let Some(existing) = names.get(&node.name) {
        *existing
    } else {
        let id = u32::try_from(schema.names.len()).ok()?;
        schema.names.push(node.name.clone());
        names.insert(node.name.clone(), id);
        id
    };
    let id = u32::try_from(schema.nodes.len()).ok()?;
    schema.nodes.push(Node {
        name: name_id,
        module,
        kind: node.kind as u8,
        flags: flags_value,
        parent,
        first_child: NO_NODE,
        next_sibling: NO_NODE,
        type_id,
        first_key: NO_NODE,
        line: node.span.line,
        column: u16::try_from(node.span.column).unwrap_or(u16::MAX),
        key_count: 0,
        path_hash: 0,
    });
    schema.spans.push(node.span);
    schema.expanded.push(expanded_id);
    if let Some(reason) = unsupported_type {
        schema.unverifiable.push(Unverifiable {
            node: id,
            reason,
            span: node.span,
        });
    }
    let mut children = Vec::new();
    for child in &node.children {
        if let Some(child_id) = build_node(
            program,
            schema,
            arena,
            *child,
            id,
            config,
            module_index,
            names,
        ) {
            children.push(child_id);
        }
    }
    let mut seen: Vec<(String, crate::span::Span)> = Vec::new();
    for child in &children {
        let Some(child_node) = schema
            .nodes
            .get(usize::try_from(*child).unwrap_or(usize::MAX))
        else {
            continue;
        };
        let child_name = schema
            .names
            .get(usize::try_from(child_node.name).unwrap_or(usize::MAX))
            .cloned()
            .unwrap_or_default();
        if let Some((_, first)) = seen.iter().find(|(name, _)| *name == child_name) {
            program.error_with_related(
                DiagCode::DuplicateChild,
                node.unit,
                schema
                    .spans
                    .get(usize::try_from(*child).unwrap_or(usize::MAX))
                    .copied()
                    .unwrap_or(node.span),
                format!("duplicate child `{child_name}` under `{}`", node.name),
                *first,
            );
        } else {
            seen.push((
                child_name,
                schema
                    .spans
                    .get(usize::try_from(*child).unwrap_or(usize::MAX))
                    .copied()
                    .unwrap_or(node.span),
            ));
        }
    }
    if let Some(first) = children.first().copied() {
        if let Some(node_data) = schema
            .nodes
            .get_mut(usize::try_from(id).unwrap_or(usize::MAX))
        {
            node_data.first_child = first;
        }
        let mut previous = first;
        for child in children.iter().skip(1) {
            if let Some(previous_node) = schema
                .nodes
                .get_mut(usize::try_from(previous).unwrap_or(usize::MAX))
            {
                previous_node.next_sibling = *child;
            }
            previous = *child;
        }
    }
    if node.kind == NodeKind::List {
        build_keys(program, schema, node, id);
    }
    build_defaults(program, schema, node, id, type_id);
    build_cardinality(schema, node, id);
    build_constraints(program, schema, node, id);
    let path = schema.display_path(id);
    if let Some(node_data) = schema
        .nodes
        .get_mut(usize::try_from(id).unwrap_or(usize::MAX))
    {
        node_data.path_hash = fnv1a64(path.as_bytes());
    }
    Some(id)
}

fn build_keys(program: &mut Program<'_>, schema: &mut Schema, node: &ExpandedNode<'_>, id: u32) {
    let Some(key_statement) = property(node, Keyword::Key) else {
        return;
    };
    let Some(argument) = key_statement.argument() else {
        return;
    };
    let mut key_ids = Vec::new();
    for name in argument.split_whitespace() {
        let Some(child) = find_child(schema, id, name) else {
            program.error(
                DiagCode::InvalidArgument,
                node.unit,
                key_statement.span,
                format!("key `{name}` is not a child of `{}`", node.name),
            );
            continue;
        };
        if schema.kind(child) != Some(NodeKind::Leaf) {
            program.error(
                DiagCode::InvalidArgument,
                node.unit,
                key_statement.span,
                format!("key `{name}` is not a leaf"),
            );
            continue;
        }
        if let Some(child_node) = schema
            .nodes
            .get_mut(usize::try_from(child).unwrap_or(usize::MAX))
        {
            child_node.flags |= flags::KEY;
        }
        if schema.defaults.contains_key(&child) {
            program.error(
                DiagCode::KeyDefault,
                node.unit,
                key_statement.span,
                format!("key leaf `{name}` carries a default"),
            );
        }
        key_ids.push(child);
    }
    let first = u32::try_from(schema.keys.len()).unwrap_or(u32::MAX);
    let count = u8::try_from(key_ids.len()).unwrap_or(u8::MAX);
    schema.keys.extend(key_ids);
    if let Some(node_data) = schema
        .nodes
        .get_mut(usize::try_from(id).unwrap_or(usize::MAX))
    {
        node_data.first_key = first;
        node_data.key_count = count;
    }
}

fn build_defaults(
    _program: &mut Program<'_>,
    schema: &mut Schema,
    node: &ExpandedNode<'_>,
    id: u32,
    type_id: u32,
) {
    if !matches!(node.kind, NodeKind::Leaf | NodeKind::LeafList) {
        return;
    }
    let mut defaults: Vec<String> = property_children(node, Keyword::Default)
        .filter_map(Statement::argument)
        .map(str::to_string)
        .collect();
    if defaults.is_empty()
        && node.kind == NodeKind::Leaf
        && let Some(type_def) = schema
            .types
            .get(usize::try_from(type_id).unwrap_or(usize::MAX))
        && let Some(default) = type_def.default.clone()
    {
        defaults.push(default);
    }
    for default in &defaults {
        let _ = default;
    }
    if !defaults.is_empty() {
        schema.defaults.insert(id, defaults);
    }
}

fn build_cardinality(schema: &mut Schema, node: &ExpandedNode<'_>, id: u32) {
    if !matches!(node.kind, NodeKind::List | NodeKind::LeafList) {
        return;
    }
    if let Some(value) = property(node, Keyword::MinElements)
        .and_then(Statement::argument)
        .and_then(|text| text.parse::<u32>().ok())
    {
        schema.min_elements.insert(id, value);
    }
    if let Some(statement) = property(node, Keyword::MaxElements) {
        match statement.argument() {
            Some("unbounded") => {
                schema.max_elements.insert(id, None);
            }
            Some(text) => {
                if let Ok(value) = text.parse::<u32>() {
                    schema.max_elements.insert(id, Some(value));
                }
            }
            None => {}
        }
    }
}

fn build_constraints(
    program: &mut Program<'_>,
    schema: &mut Schema,
    node: &ExpandedNode<'_>,
    id: u32,
) {
    let mut constraints = Vec::new();
    for (kind, keyword) in [
        (ConstraintKind::Must, Keyword::Must),
        (ConstraintKind::When, Keyword::When),
    ] {
        let statements: Vec<&Statement> = if keyword == Keyword::When {
            node.whens.iter().map(|reference| reference.stmt).collect()
        } else {
            property_children(node, Keyword::Must).collect()
        };
        for statement in statements {
            let Some(expression) = statement.argument() else {
                continue;
            };
            let support = xpath::support(expression);
            if let XPathSupport::Unsupported(error) = &support {
                schema.unverifiable.push(Unverifiable {
                    node: id,
                    reason: format!("{}: {error}", keyword.as_str()),
                    span: statement.span,
                });
                if let Some(node_data) = schema
                    .nodes
                    .get_mut(usize::try_from(id).unwrap_or(usize::MAX))
                {
                    node_data.flags |= flags::UNVERIFIABLE;
                }
            } else if let Some(node_data) = schema
                .nodes
                .get_mut(usize::try_from(id).unwrap_or(usize::MAX))
            {
                node_data.flags |= flags::CONSTRAINED;
            }
            constraints.push(Constraint {
                kind,
                expression: expression.to_string(),
                span: statement.span,
                support,
            });
        }
    }
    if constraints
        .iter()
        .any(|constraint| matches!(constraint.support, XPathSupport::Unsupported(_)))
    {
        // The flag is already set; this keeps the report honest when a later
        // pass adds a supported constraint.
    }
    if !constraints.is_empty() {
        schema.constraints.insert(id, constraints);
    }
    let _ = program;
}

fn find_child(schema: &Schema, parent: u32, name: &str) -> Option<u32> {
    schema
        .children(parent)
        .find(|child| schema.name(*child) == Some(name))
}

fn finish_mandatory(schema: &mut Schema) {
    for (id, node) in schema.nodes.iter().enumerate() {
        let Ok(id) = u32::try_from(id) else {
            continue;
        };
        if node.has(flags::MANDATORY) {
            schema.mandatory_effective.insert(id);
        }
        if let Some(min) = schema.min_elements.get(&id)
            && *min > 0
        {
            schema.mandatory_effective.insert(id);
        }
    }
    for id in (0..schema.nodes.len()).rev() {
        let Ok(id) = u32::try_from(id) else {
            continue;
        };
        if !schema.mandatory_effective.contains(&id) {
            continue;
        }
        let Some(node) = schema.nodes.get(usize::try_from(id).unwrap_or(usize::MAX)) else {
            continue;
        };
        if node.parent == NO_NODE {
            continue;
        }
        let Some(parent) = schema
            .nodes
            .get(usize::try_from(node.parent).unwrap_or(usize::MAX))
        else {
            continue;
        };
        if parent.kind() == Some(NodeKind::Container) && !parent.has(flags::PRESENCE) {
            schema.mandatory_effective.insert(node.parent);
        }
    }
}

fn property<'a>(node: &'a ExpandedNode<'a>, keyword: Keyword) -> Option<&'a Statement> {
    refine::override_child(node, keyword).or_else(|| node.stmt.child(keyword))
}

fn property_children<'a>(
    node: &'a ExpandedNode<'a>,
    keyword: Keyword,
) -> Box<dyn Iterator<Item = &'a Statement> + 'a> {
    let overrides = refine::override_children(node, keyword);
    let own = node.stmt.children_of(keyword);
    Box::new(overrides.chain(own))
}

fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}
