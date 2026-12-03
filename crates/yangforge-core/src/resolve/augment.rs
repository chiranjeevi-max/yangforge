//! `augment` application and deviation indexing.

use crate::error::DiagCode;
use crate::resolve::{Arena, AugmentRecord, Program, StmtRef};
use crate::schema::node::flags;
use crate::schema::{DeviationRecord, Schema};
use crate::syntax::{Keyword, Statement};

/// Records one top-level augment in application order.
pub(crate) fn collect_top_level<'a>(
    program: &mut Program<'a>,
    module: u16,
    unit: u16,
    stmt: &'a Statement,
    scope: u32,
) {
    let depth = stmt
        .argument()
        .map(|path| {
            path.split('/')
                .filter(|segment| !segment.is_empty())
                .count()
        })
        .unwrap_or(0);
    if depth > 32 {
        program.error(
            DiagCode::AugmentDepth,
            unit,
            stmt.span,
            "augment path exceeds the 32-level limit",
        );
        return;
    }
    program.augments.push(AugmentRecord {
        module,
        unit,
        stmt,
        scope,
    });
}

/// Applies every top-level augment after all modules expanded.
pub(crate) fn apply<'a>(program: &mut Program<'a>, arena: &mut Arena<'a>) {
    let augments = program.augments.clone();
    for (index, record) in augments.iter().enumerate() {
        if arena.overflow {
            break;
        }
        let Some(path) = record.stmt.argument() else {
            continue;
        };
        let allowed = match crate::resolve::feature::evaluate_all(program, record.unit, record.stmt)
        {
            Ok(value) => value,
            Err(diagnostic) => {
                program.diagnostics.push(diagnostic);
                false
            }
        };
        if !allowed {
            continue;
        }
        match find_absolute(program, arena, record.unit, path) {
            Some(target) => {
                let target_scope = arena
                    .nodes
                    .get(usize::try_from(target).unwrap_or(usize::MAX))
                    .map_or(record.scope, |node| node.scope);
                let mut whens: Vec<StmtRef<'a>> = Vec::new();
                for when in record.stmt.children_of(Keyword::When) {
                    whens.push(StmtRef { stmt: when });
                }
                let children =
                    expand_augment_children(program, arena, record, target_scope, &whens);
                let mut seen: Vec<(String, crate::span::Span)> = arena
                    .nodes
                    .get(usize::try_from(target).unwrap_or(usize::MAX))
                    .map(|node| node.children.clone())
                    .unwrap_or_default()
                    .into_iter()
                    .filter_map(|id| {
                        let node = arena.nodes.get(usize::try_from(id).ok()?)?;
                        Some((node.name.clone(), node.span))
                    })
                    .collect();
                for child in &children {
                    let Ok(child_id) = usize::try_from(*child) else {
                        continue;
                    };
                    let Some(node) = arena.nodes.get(child_id) else {
                        continue;
                    };
                    if let Some((_, first)) = seen.iter().find(|(name, _)| *name == node.name) {
                        program.error_with_related(
                            DiagCode::DuplicateChild,
                            record.unit,
                            node.span,
                            format!("augment adds duplicate child `{}`", node.name),
                            *first,
                        );
                    } else {
                        seen.push((node.name.clone(), node.span));
                    }
                }
                for child in &children {
                    if let Some(node) = arena
                        .nodes
                        .get_mut(usize::try_from(*child).unwrap_or(usize::MAX))
                    {
                        node.parent = Some(target);
                    }
                }
                if let Some(node) = arena
                    .nodes
                    .get_mut(usize::try_from(target).unwrap_or(usize::MAX))
                {
                    node.children.extend(children);
                }
            }
            None => {
                if is_late(program, arena, &augments, index, path) {
                    program.error(
                        DiagCode::AugmentLateTarget,
                        record.unit,
                        record.stmt.span,
                        format!("augment target `{path}` is added by a later augment"),
                    );
                } else if disabled(program, path) {
                    program.error(
                        DiagCode::AugmentTargetDisabled,
                        record.unit,
                        record.stmt.span,
                        format!("augment target `{path}` is disabled by a feature"),
                    );
                } else {
                    program.error(
                        DiagCode::AugmentTargetMissing,
                        record.unit,
                        record.stmt.span,
                        format!("augment target `{path}` does not exist"),
                    );
                }
            }
        }
    }
}

fn expand_augment_children<'a>(
    program: &mut Program<'a>,
    arena: &mut Arena<'a>,
    record: &AugmentRecord<'a>,
    scope: u32,
    whens: &[StmtRef<'a>],
) -> Vec<u32> {
    let body_scope = program
        .body_scope_of
        .get(usize::from(record.unit))
        .and_then(|slots| slots.get(usize::try_from(record.stmt.id).unwrap_or(usize::MAX)))
        .copied()
        .unwrap_or(scope);
    let mut stack = Vec::new();
    let mut path = Vec::new();
    crate::resolve::uses::expand_children(
        program,
        arena,
        record.module,
        record.unit,
        record.stmt,
        body_scope,
        whens,
        &mut stack,
        0,
        &mut path,
        false,
    )
}

fn find_absolute(program: &Program<'_>, arena: &Arena<'_>, unit: u16, path: &str) -> Option<u32> {
    let segments: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
    if segments.is_empty() {
        return None;
    }
    let mut current: Option<u32> = None;
    for segment in segments {
        let (prefix, name) = match segment.split_once(':') {
            Some((prefix, name)) => (Some(prefix), name),
            None => (None, segment),
        };
        let expected_module = match prefix {
            Some(prefix) => {
                let target = program.resolve_prefix(unit, prefix)?;
                program.module_of(target)
            }
            None => program.module_of(unit),
        };
        let candidates: Vec<u32> = match current {
            None => arena.roots.clone(),
            Some(parent) => arena
                .nodes
                .get(usize::try_from(parent).unwrap_or(usize::MAX))
                .map(|node| node.children.clone())
                .unwrap_or_default(),
        };
        current = candidates.into_iter().find(|id| {
            arena
                .nodes
                .get(usize::try_from(*id).unwrap_or(usize::MAX))
                .is_some_and(|node| node.name == name && node.module == expected_module)
        });
        current?;
    }
    current
}

fn is_late(
    program: &Program<'_>,
    arena: &Arena<'_>,
    augments: &[AugmentRecord<'_>],
    index: usize,
    path: &str,
) -> bool {
    let segments: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
    if segments.len() < 2 {
        return false;
    }
    let parent_path = format!(
        "/{}",
        segments.get(..segments.len() - 1).unwrap_or(&[]).join("/")
    );
    let missing = segments.last().map_or("", |segment| {
        segment.split_once(':').map_or(*segment, |(_, name)| name)
    });
    let Some(parent) = find_absolute(
        program,
        arena,
        augments.get(index).map_or(0, |record| record.unit),
        &parent_path,
    ) else {
        return false;
    };
    for later in augments.iter().skip(index.saturating_add(1)) {
        let Some(later_path) = later.stmt.argument() else {
            continue;
        };
        if let Some(target) = find_absolute(program, arena, later.unit, later_path)
            && target == parent
            && later.stmt.children.iter().any(|child| {
                child.argument() == Some(missing)
                    || matches!(child.keyword, Keyword::Input | Keyword::Output)
                        && child.keyword.as_str() == missing
            })
        {
            return true;
        }
        let later_segments: Vec<&str> = later_path
            .split('/')
            .filter(|part| !part.is_empty())
            .collect();
        if later_segments.len() < segments.len()
            && segments
                .iter()
                .zip(later_segments.iter())
                .all(|(left, right)| left == right)
        {
            return true;
        }
    }
    false
}

fn disabled(program: &Program<'_>, path: &str) -> bool {
    let last = path
        .rsplit('/')
        .find(|segment| !segment.is_empty())
        .map(|segment| segment.split_once(':').map_or(segment, |(_, name)| name));
    program.excluded.iter().any(|excluded| {
        let excluded_last = excluded.path.rsplit('/').next().unwrap_or("");
        excluded_last == last.unwrap_or("")
    })
}

/// Marks deviation targets and records that they were never applied.
pub(crate) fn apply_deviations(program: &mut Program<'_>, schema: &mut Schema) {
    let deviations = program.deviations.clone();
    for deviation in &deviations {
        let Some(target) = deviation.stmt.argument() else {
            continue;
        };
        match find_schema_path(program, schema, deviation.unit, target) {
            Some(node) => {
                if let Some(node_data) = schema
                    .nodes
                    .get_mut(usize::try_from(node).unwrap_or(usize::MAX))
                {
                    node_data.flags |= flags::DEVIATION | flags::UNVERIFIABLE;
                }
                schema.unverifiable.push(crate::schema::Unverifiable {
                    node,
                    reason: format!(
                        "deviation at {} is not applied",
                        program.filename(deviation.unit)
                    ),
                    span: deviation.stmt.span,
                });
                schema.deviations.push(DeviationRecord {
                    module: schema_module(program, deviation.module),
                    target: target.to_string(),
                    span: deviation.stmt.span,
                    applied: true,
                });
            }
            None => {
                program.error(
                    DiagCode::DeviationTargetMissing,
                    deviation.unit,
                    deviation.stmt.span,
                    format!("deviation target `{target}` does not exist"),
                );
                schema.deviations.push(DeviationRecord {
                    module: schema_module(program, deviation.module),
                    target: target.to_string(),
                    span: deviation.stmt.span,
                    applied: false,
                });
            }
        }
    }
}

fn find_schema_path(program: &Program<'_>, schema: &Schema, unit: u16, path: &str) -> Option<u32> {
    let segments: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
    if segments.is_empty() {
        return None;
    }
    let mut current: Option<u32> = None;
    for segment in segments {
        let (prefix, name) = match segment.split_once(':') {
            Some((prefix, name)) => (Some(prefix), name),
            None => (None, segment),
        };
        let expected_module = match prefix {
            Some(prefix) => {
                let target = program.resolve_prefix(unit, prefix)?;
                program.module_name(program.module_of(target))
            }
            None => program.module_name(program.module_of(unit)),
        };
        let candidates: Vec<u32> = match current {
            None => schema.roots.clone(),
            Some(parent) => schema.children(parent).collect(),
        };
        current = candidates.into_iter().find(|id| {
            schema.name(*id) == Some(name)
                && schema
                    .module(*id)
                    .is_some_and(|module| module.name == expected_module)
        });
        current?;
    }
    current
}

/// Maps a main-module unit id to its index in `Schema::modules`.
fn schema_module(program: &Program<'_>, unit: u16) -> u16 {
    program
        .main_modules
        .iter()
        .position(|candidate| *candidate == unit)
        .and_then(|index| u16::try_from(index).ok())
        .unwrap_or(u16::MAX)
}
