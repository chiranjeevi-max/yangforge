//! Leafref target resolution and target-type inheritance.

use crate::error::DiagCode;
use crate::resolve::{Arena, Program};
use crate::schema::node::{NO_TYPE, NodeKind, flags};
use crate::schema::path::{LeafrefStep, parse_leafref_path};
use crate::schema::types::BaseType;
use crate::schema::{Schema, Unverifiable};

/// Maximum leafref chain depth.
pub const MAX_LEAFREF_DEPTH: u32 = 16;

/// Resolves every leafref placeholder against the built schema.
pub(crate) fn resolve(program: &mut Program<'_>, schema: &mut Schema, arena: &Arena<'_>) {
    let count = schema.nodes.len();
    for index in 0..count {
        let Ok(node_id) = u32::try_from(index) else {
            continue;
        };
        let Some(node) = schema.nodes.get(index) else {
            continue;
        };
        if !matches!(node.kind(), Some(NodeKind::Leaf | NodeKind::LeafList)) {
            continue;
        }
        let type_id = node.type_id;
        if type_id == NO_TYPE {
            continue;
        }
        let is_placeholder = schema
            .types
            .get(usize::try_from(type_id).unwrap_or(usize::MAX))
            .is_some_and(|type_def| {
                type_def.base == BaseType::Leafref && type_def.leafref_path.is_some()
            });
        if !is_placeholder {
            continue;
        }
        let mut stack = Vec::new();
        if resolve_one(program, schema, arena, node_id, &mut stack, 0).is_some()
            && let Some(type_def) = schema
                .types
                .get(usize::try_from(type_id).unwrap_or(usize::MAX))
            && let Some(reason) = type_def.is_unverifiable().map(|item| item.reason.clone())
        {
            if let Some(node_data) = schema.nodes.get_mut(index) {
                node_data.flags |= flags::UNVERIFIABLE;
            }
            schema.unverifiable.push(Unverifiable {
                node: node_id,
                reason,
                span: schema
                    .span(node_id)
                    .unwrap_or(crate::span::Span::new(0, 0, 1, 1)),
            });
        }
    }
    validate_defaults(program, schema, arena);
}

fn resolve_one(
    program: &mut Program<'_>,
    schema: &mut Schema,
    arena: &Arena<'_>,
    node_id: u32,
    stack: &mut Vec<u32>,
    depth: u32,
) -> Option<()> {
    let unit = unit_of(schema, arena, node_id);
    let span = schema
        .span(node_id)
        .unwrap_or(crate::span::Span::new(0, 0, 1, 1));
    if stack.contains(&node_id) {
        let chain: Vec<String> = stack.iter().map(|id| schema.display_path(*id)).collect();
        program.error(
            DiagCode::LeafrefCycle,
            unit,
            span,
            format!("leafref cycle: {}", chain.join(" -> ")),
        );
        return None;
    }
    if depth >= MAX_LEAFREF_DEPTH {
        program.error(
            DiagCode::LeafrefDepth,
            unit,
            span,
            format!("leafref chain exceeds the {MAX_LEAFREF_DEPTH}-level limit"),
        );
        return None;
    }
    let type_id = schema.node(node_id)?.type_id;
    let type_def = schema
        .types
        .get(usize::try_from(type_id).unwrap_or(usize::MAX))?
        .clone();
    let path_text = type_def.leafref_path.clone()?;
    let path = match parse_leafref_path(&path_text) {
        Ok(path) => path,
        Err(error) => {
            program.error(
                DiagCode::InvalidArgument,
                unit,
                span,
                format!("leafref path `{path_text}`: {}", error.message),
            );
            return None;
        }
    };
    let path_unit = type_def.path_unit;
    let mut current: Option<u32> = if path.absolute { None } else { Some(node_id) };
    for step in &path.steps {
        match step {
            LeafrefStep::Parent => {
                let Some(from) = current else {
                    program.error(
                        DiagCode::LeafrefTargetMissing,
                        unit,
                        span,
                        format!("leafref path `{path_text}` climbs above the schema root"),
                    );
                    return None;
                };
                let parent = schema.node(from).and_then(|node| {
                    if node.parent == crate::schema::node::NO_NODE {
                        None
                    } else {
                        Some(node.parent)
                    }
                });
                current = parent;
            }
            LeafrefStep::Child {
                prefix,
                name,
                predicates,
            } => {
                let expected_module = match prefix {
                    Some(prefix) => match program.resolve_prefix(path_unit, prefix) {
                        Some(target) => program.module_name(program.module_of(target)).to_string(),
                        None => {
                            program.error(
                                DiagCode::UnknownPrefix,
                                unit,
                                span,
                                format!("leafref path uses unknown prefix `{prefix}`"),
                            );
                            return None;
                        }
                    },
                    None => schema
                        .module(node_id)
                        .map_or_else(
                            || program.module_name(program.module_of(path_unit)),
                            |module| module.name.as_str(),
                        )
                        .to_string(),
                };
                let candidates: Vec<u32> = match current {
                    None => schema.roots.clone(),
                    Some(parent) => schema.children(parent).collect(),
                };
                let found = candidates.into_iter().find(|id| {
                    schema.name(*id) == Some(name)
                        && schema
                            .module(*id)
                            .is_some_and(|module| module.name == expected_module)
                });
                let Some(found) = found else {
                    program.error(
                        DiagCode::LeafrefTargetMissing,
                        unit,
                        span,
                        format!(
                            "leafref path `{path_text}` has no node `{expected_module}:{name}`"
                        ),
                    );
                    return None;
                };
                if !predicates.is_empty() {
                    if schema.kind(found) != Some(NodeKind::List) {
                        program.error(
                            DiagCode::LeafrefTargetKind,
                            unit,
                            span,
                            format!("leafref predicate applies to non-list `{name}`"),
                        );
                        return None;
                    }
                    let keys = schema.key_ids(found);
                    let key_names: Vec<&str> =
                        keys.iter().filter_map(|key| schema.name(*key)).collect();
                    for predicate in predicates {
                        let key = predicate
                            .key
                            .split_once(':')
                            .map_or(predicate.key.as_str(), |(_, name)| name);
                        if !key_names.contains(&key) {
                            program.error(
                                DiagCode::LeafrefTargetMissing,
                                unit,
                                span,
                                format!(
                                    "leafref predicate key `{}` is not a key of `{name}`",
                                    predicate.key
                                ),
                            );
                            return None;
                        }
                    }
                }
                current = Some(found);
            }
        }
    }
    let Some(target) = current else {
        program.error(
            DiagCode::LeafrefTargetMissing,
            unit,
            span,
            format!("leafref path `{path_text}` resolves to no node"),
        );
        return None;
    };
    if !matches!(
        schema.kind(target),
        Some(NodeKind::Leaf | NodeKind::LeafList)
    ) {
        program.error(
            DiagCode::LeafrefTargetKind,
            unit,
            span,
            format!(
                "leafref target `{}` is not a leaf or leaf-list",
                schema.display_path(target)
            ),
        );
        return None;
    }
    if target == node_id {
        program.error(
            DiagCode::LeafrefCycle,
            unit,
            span,
            format!("leafref `{}` targets itself", schema.display_path(node_id)),
        );
        return None;
    }
    stack.push(node_id);
    let target_type_id = schema.node(target)?.type_id;
    if target_type_id == NO_TYPE {
        stack.pop();
        return None;
    }
    let target_is_leafref = schema
        .types
        .get(usize::try_from(target_type_id).unwrap_or(usize::MAX))
        .is_some_and(|type_def| {
            type_def.base == BaseType::Leafref && type_def.leafref_path.is_some()
        });
    if target_is_leafref {
        let resolved = resolve_one(
            program,
            schema,
            arena,
            target,
            stack,
            depth.saturating_add(1),
        );
        stack.pop();
        resolved?;
    } else {
        stack.pop();
    }
    let target_type = schema
        .types
        .get(usize::try_from(target_type_id).unwrap_or(usize::MAX))?
        .clone();
    let mut resolved = target_type;
    resolved.name = "leafref".to_string();
    resolved.leafref_path = Some(path_text);
    // A chain keeps the final target the recursive pass already recorded.
    if resolved.leafref_target.is_none() {
        resolved.leafref_target = Some(target);
    }
    resolved.path_unit = path_unit;
    resolved.require_instance = type_def.require_instance;
    resolved.default = type_def.default;
    if let Some(slot) = schema
        .types
        .get_mut(usize::try_from(type_id).unwrap_or(usize::MAX))
    {
        *slot = resolved;
    }
    Some(())
}

fn unit_of(schema: &Schema, arena: &Arena<'_>, node: u32) -> u16 {
    schema
        .expanded
        .get(usize::try_from(node).unwrap_or(usize::MAX))
        .and_then(|expanded| {
            arena
                .nodes
                .get(usize::try_from(*expanded).unwrap_or(usize::MAX))
        })
        .map_or(0, |node| node.unit)
}

fn validate_defaults(program: &mut Program<'_>, schema: &mut Schema, arena: &Arena<'_>) {
    let defaults: Vec<(u32, Vec<String>)> = schema
        .defaults
        .iter()
        .map(|(id, values)| (*id, values.clone()))
        .collect();
    for (node, values) in defaults {
        let Some(type_id) = schema.node(node).map(|node| node.type_id) else {
            continue;
        };
        let Some(type_def) = schema
            .types
            .get(usize::try_from(type_id).unwrap_or(usize::MAX))
            .cloned()
        else {
            continue;
        };
        if type_def.is_unverifiable().is_some() {
            continue;
        }
        for value in values {
            if let Err(error) = type_def.parse(&value, &schema.types) {
                program.error(
                    DiagCode::DefaultInvalid,
                    unit_of(schema, arena, node),
                    schema
                        .span(node)
                        .unwrap_or(crate::span::Span::new(0, 0, 1, 1)),
                    format!("default `{value}` does not satisfy the resolved type: {error:?}"),
                );
            }
        }
    }
}

/// A leafref target's display path, when the type has one.
pub fn target_path(schema: &Schema, node: u32) -> Option<String> {
    let type_def = schema.type_of(node)?;
    let path = type_def.leafref_path.as_deref()?;
    Some(path.to_string())
}
