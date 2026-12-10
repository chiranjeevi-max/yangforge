//! Leafref target resolution and target-type inheritance.

use crate::error::DiagCode;
use crate::resolve::{Arena, Program};
use crate::schema::node::{NodeKind, flags};
use crate::schema::path::{
    LeafrefScope, LeafrefStep, Leafrefs, ResolvedLeafref, parse_leafref_path,
};
use crate::schema::types::{BaseType, TypeDef};
use crate::schema::{Schema, Unverifiable};
use crate::span::Span;

/// Maximum leafref chain depth.
pub const MAX_LEAFREF_DEPTH: u32 = 16;

/// Resolves paths before inheriting types, keeping each reference's immediate target.
pub(crate) fn resolve(program: &mut Program<'_>, schema: &mut Schema, arena: &Arena<'_>) {
    for index in 0..schema.nodes.len() {
        let Ok(source) = u32::try_from(index) else {
            continue;
        };
        let Some(type_def) = schema.type_of(source) else {
            continue;
        };
        let leafrefs = if let Some(path) = &type_def.leafref_path {
            match resolve_target(program, schema, source, type_def, path) {
                Ok(target) => Leafrefs::Direct(target),
                Err((code, message)) => {
                    program.error(
                        code,
                        unit_of(schema, arena, source),
                        span_of(schema, source),
                        message,
                    );
                    continue;
                }
            }
        } else if !type_def.members.is_empty() {
            let mut targets = Vec::new();
            union_targets(program, schema, source, type_def, &mut targets);
            if targets.is_empty() {
                continue;
            }
            Leafrefs::Union(targets.into_boxed_slice())
        } else {
            continue;
        };
        schema.leafrefs.insert(source, leafrefs);
    }
    inherit_target_types(program, schema, arena);
    validate_defaults(program, schema, arena);
}

fn resolve_target(
    program: &Program<'_>,
    schema: &Schema,
    source: u32,
    type_def: &TypeDef,
    text: &str,
) -> Result<ResolvedLeafref, (DiagCode, String)> {
    let path = parse_leafref_path(text).map_err(|error| {
        (
            DiagCode::InvalidArgument,
            format!("leafref path `{text}`: {}", error.message),
        )
    })?;
    let mut current = (!path.absolute).then_some(source);
    let mut scope = LeafrefScope::Global;
    let mut first_child = true;
    for step in &path.steps {
        match step {
            LeafrefStep::Parent => {
                let from = current.ok_or_else(|| {
                    (
                        DiagCode::LeafrefTargetMissing,
                        format!("leafref path `{text}` climbs above the schema root"),
                    )
                })?;
                current = schema.data_parent(from);
                if !first_child {
                    scope = LeafrefScope::Contextual;
                }
            }
            LeafrefStep::Child {
                prefix,
                name,
                predicates,
            } => {
                if first_child
                    && !path.absolute
                    && let Some(list) = current.and_then(|node| schema.enclosing_list(node))
                {
                    scope = if schema.enclosing_list(source) == Some(list) {
                        LeafrefScope::WithinList(list)
                    } else {
                        LeafrefScope::Contextual
                    };
                }
                first_child = false;
                let module = match prefix {
                    Some(prefix) => program
                        .resolve_prefix(type_def.path_unit, prefix)
                        .map(|unit| program.module_name(unit))
                        .ok_or_else(|| {
                            (
                                DiagCode::UnknownPrefix,
                                format!("leafref path uses unknown prefix `{prefix}`"),
                            )
                        })?,
                    None => schema.module(source).map_or_else(
                        || program.module_name(type_def.path_unit),
                        |module| module.name.as_str(),
                    ),
                };
                let found = match current {
                    Some(parent) => schema
                        .children(parent)
                        .find_map(child_in(schema, module, name)),
                    None => schema
                        .roots
                        .iter()
                        .copied()
                        .find_map(child_in(schema, module, name)),
                }
                .ok_or_else(|| {
                    (
                        DiagCode::LeafrefTargetMissing,
                        format!("leafref path `{text}` has no node `{module}:{name}`"),
                    )
                })?;
                if !predicates.is_empty() {
                    scope = LeafrefScope::Contextual;
                    if schema.kind(found) != Some(NodeKind::List) {
                        return Err((
                            DiagCode::LeafrefTargetKind,
                            format!("leafref predicate applies to non-list `{name}`"),
                        ));
                    }
                    let keys = schema.key_ids(found);
                    for predicate in predicates {
                        let (prefix, key) = predicate
                            .key
                            .split_once(':')
                            .map_or((None, predicate.key.as_str()), |(prefix, key)| {
                                (Some(prefix), key)
                            });
                        let key_module = prefix
                            .map(|prefix| {
                                program
                                    .resolve_prefix(type_def.path_unit, prefix)
                                    .map(|unit| program.module_name(unit))
                                    .ok_or_else(|| {
                                        (
                                            DiagCode::UnknownPrefix,
                                            format!(
                                                "leafref predicate uses unknown prefix `{prefix}`"
                                            ),
                                        )
                                    })
                            })
                            .transpose()?;
                        if !keys.iter().any(|&id| {
                            schema.name(id) == Some(key)
                                && key_module.is_none_or(|name| {
                                    schema.module(id).is_some_and(|module| module.name == name)
                                })
                        }) {
                            return Err((
                                DiagCode::LeafrefTargetMissing,
                                format!(
                                    "leafref predicate key `{}` is not a key of `{name}`",
                                    predicate.key
                                ),
                            ));
                        }
                    }
                }
                current = Some(found);
            }
        }
    }
    let target = current.ok_or_else(|| {
        (
            DiagCode::LeafrefTargetMissing,
            format!("leafref path `{text}` resolves to no node"),
        )
    })?;
    if !matches!(
        schema.kind(target),
        Some(NodeKind::Leaf | NodeKind::LeafList)
    ) {
        return Err((
            DiagCode::LeafrefTargetKind,
            format!(
                "leafref target `{}` is not a leaf or leaf-list",
                schema.display_path(target)
            ),
        ));
    }
    if target == source {
        return Err((
            DiagCode::LeafrefCycle,
            format!("leafref `{}` targets itself", schema.display_path(source)),
        ));
    }
    Ok(ResolvedLeafref {
        target,
        scope,
        required: type_def.require_instance,
    })
}

fn child_in<'a>(
    schema: &'a Schema,
    module: &'a str,
    name: &'a str,
) -> impl Fn(u32) -> Option<u32> + 'a {
    move |node| {
        if matches!(schema.kind(node), Some(NodeKind::Choice | NodeKind::Case)) {
            return schema
                .children(node)
                .find_map(child_in(schema, module, name));
        }
        (schema.name(node) == Some(name)
            && schema.module(node).is_some_and(|info| info.name == module))
        .then_some(node)
    }
}

fn union_targets(
    program: &Program<'_>,
    schema: &Schema,
    source: u32,
    type_def: &TypeDef,
    targets: &mut Vec<ResolvedLeafref>,
) {
    for &member in &type_def.members {
        let Some(member) = schema
            .types
            .get(usize::try_from(member).unwrap_or(usize::MAX))
        else {
            continue;
        };
        if let Some(path) = &member.leafref_path {
            // Union alternatives are outside instance validation. Keep the
            // resolvable dependencies for planning, even on partial schemas.
            if member.require_instance
                && let Ok(target) = resolve_target(program, schema, source, member, path)
            {
                targets.push(target);
            }
        } else {
            union_targets(program, schema, source, member, targets);
        }
    }
}

fn inherit_target_types(program: &mut Program<'_>, schema: &mut Schema, arena: &Arena<'_>) {
    let mut chain = Vec::with_capacity(MAX_LEAFREF_DEPTH as usize);
    for (&source, reference) in &schema.leafrefs {
        let Leafrefs::Direct(reference) = reference else {
            continue;
        };
        let unit = unit_of(schema, arena, source);
        let span = span_of(schema, source);
        chain.clear();
        chain.push(source);
        let terminal = match terminal_target(schema, reference.target, &mut chain) {
            Ok(terminal) => terminal,
            Err((code, message)) => {
                program.error(code, unit, span, message);
                continue;
            }
        };
        let Some(mut inherited) = schema
            .type_of(terminal)
            .filter(|type_def| type_def.base != BaseType::Leafref)
            .cloned()
        else {
            continue;
        };
        let Some(node) = schema
            .nodes
            .get_mut(usize::try_from(source).unwrap_or(usize::MAX))
        else {
            continue;
        };
        let Some(original) = schema
            .types
            .get_mut(usize::try_from(node.type_id).unwrap_or(usize::MAX))
        else {
            continue;
        };
        inherited.name = "leafref".to_string();
        inherited.leafref_path = original.leafref_path.take();
        inherited.path_unit = original.path_unit;
        inherited.require_instance = original.require_instance;
        inherited.default = original.default.take();
        if let Some(unsupported) = inherited.is_unverifiable() {
            node.flags |= flags::UNVERIFIABLE;
            schema.unverifiable.push(Unverifiable {
                node: source,
                reason: unsupported.reason.clone(),
                span,
            });
        }
        *original = inherited;
    }
}

fn terminal_target(
    schema: &Schema,
    mut target: u32,
    chain: &mut Vec<u32>,
) -> Result<u32, (DiagCode, String)> {
    while let Some(Leafrefs::Direct(next)) = schema.leafrefs.get(&target) {
        if chain.contains(&target) {
            let paths: Vec<_> = chain
                .iter()
                .chain(std::iter::once(&target))
                .map(|&node| schema.display_path(node))
                .collect();
            return Err((
                DiagCode::LeafrefCycle,
                format!("leafref cycle: {}", paths.join(" -> ")),
            ));
        }
        if chain.len() >= MAX_LEAFREF_DEPTH as usize {
            return Err((
                DiagCode::LeafrefDepth,
                format!("leafref chain exceeds the {MAX_LEAFREF_DEPTH}-level limit"),
            ));
        }
        chain.push(target);
        target = next.target;
    }
    Ok(target)
}

fn span_of(schema: &Schema, node: u32) -> Span {
    schema.span(node).unwrap_or(Span::new(0, 0, 1, 1))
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
