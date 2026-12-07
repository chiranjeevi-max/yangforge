//! `uses` expansion, including `refine` and relative `augment`.

use crate::error::DiagCode;
use crate::resolve::augment::collect_top_level;
use crate::resolve::refine;
use crate::resolve::{Arena, DefKind, ExpandedNode, NO_SCOPE, Program, StmtRef};
use crate::schema::node::NodeKind;
use crate::syntax::{Keyword, Statement};

/// Maximum open `uses` expansions.
pub const MAX_GROUPING_DEPTH: usize = 64;

/// Expands every main module into one arena.
pub(crate) fn expand<'a>(program: &mut Program<'a>) -> Arena<'a> {
    let mut arena = Arena::default();
    let modules = program.main_modules.clone();
    for module in modules {
        if arena.overflow {
            break;
        }
        let Some(units) = program.merged.get(&module).cloned() else {
            continue;
        };
        for unit in units {
            if arena.overflow {
                break;
            }
            let Some(ast) = program.ast(unit) else {
                continue;
            };
            let scope = program
                .top_scope
                .get(usize::from(unit))
                .copied()
                .unwrap_or(NO_SCOPE);
            let mut stack = Vec::new();
            let children = expand_children(
                program,
                &mut arena,
                module,
                unit,
                &ast.root,
                scope,
                &[],
                &mut stack,
                0,
                &mut Vec::new(),
                true,
            );
            arena.roots.extend(children);
        }
    }
    arena
}

// The expansion cursor (module, unit, scope, whens, stack, depth, path) travels as one unit.
#[allow(clippy::too_many_arguments)]
pub(crate) fn expand_children<'a>(
    program: &mut Program<'a>,
    arena: &mut Arena<'a>,
    module: u16,
    unit: u16,
    parent: &'a Statement,
    scope: u32,
    inherited_whens: &[StmtRef<'a>],
    stack: &mut Vec<(u16, u32)>,
    depth: u32,
    path: &mut Vec<String>,
    top_level: bool,
) -> Vec<u32> {
    let mut out = Vec::new();
    for child in &parent.children {
        if arena.overflow {
            break;
        }
        if child.keyword == Keyword::Augment {
            if top_level {
                collect_top_level(program, module, unit, child, scope);
            }
            continue;
        }
        if child.keyword == Keyword::Deviation {
            if top_level {
                program.deviations.push(crate::resolve::DeviationDecl {
                    module,
                    unit,
                    stmt: child,
                });
            }
            continue;
        }
        if child.keyword == Keyword::Uses {
            let expanded = expand_uses(
                program,
                arena,
                module,
                unit,
                child,
                scope,
                inherited_whens,
                stack,
                depth,
                path,
            );
            out.extend(expanded);
            continue;
        }
        let Some(kind) = node_kind(child.keyword) else {
            continue;
        };
        let name = node_name(child);
        if name.is_empty() {
            continue;
        }
        let allowed = match crate::resolve::feature::evaluate_all(program, unit, child) {
            Ok(value) => value,
            Err(diagnostic) => {
                program.diagnostics.push(diagnostic);
                false
            }
        };
        if !allowed {
            let expression = child
                .children_of(Keyword::IfFeature)
                .filter_map(Statement::argument)
                .collect::<Vec<_>>()
                .join(" and ");
            let mut display = path.clone();
            display.push(name.clone());
            program.excluded.push(crate::schema::ExcludedPath {
                path: format!("/{}", display.join("/")),
                expression,
                span: child.span,
            });
            continue;
        }
        let body_scope = program
            .body_scope_of
            .get(usize::from(unit))
            .and_then(|slots| slots.get(usize::try_from(child.id).unwrap_or(usize::MAX)))
            .copied()
            .unwrap_or(NO_SCOPE);
        let mut whens: Vec<StmtRef<'a>> = inherited_whens.to_vec();
        for when in child.children_of(Keyword::When) {
            whens.push(StmtRef { stmt: when });
        }
        let Some(node_index) = arena.push_node(ExpandedNode {
            module,
            unit,
            stmt: child,
            scope,
            kind,
            name: name.clone(),
            overrides: Vec::new(),
            whens,
            children: Vec::new(),
            parent: None,
            span: child.span,
        }) else {
            continue;
        };
        path.push(name);
        let children = if child.children.is_empty() {
            Vec::new()
        } else {
            let child_scope = if body_scope == NO_SCOPE {
                scope
            } else {
                body_scope
            };
            expand_children(
                program,
                arena,
                module,
                unit,
                child,
                child_scope,
                &[],
                stack,
                depth.saturating_add(1),
                path,
                false,
            )
        };
        path.pop();
        if let Some(node) = arena
            .nodes
            .get_mut(usize::try_from(node_index).unwrap_or(usize::MAX))
        {
            node.children = children;
        }
        for child_index in arena
            .nodes
            .get(usize::try_from(node_index).unwrap_or(usize::MAX))
            .map(|node| node.children.clone())
            .unwrap_or_default()
        {
            if let Some(node) = arena
                .nodes
                .get_mut(usize::try_from(child_index).unwrap_or(usize::MAX))
            {
                node.parent = Some(node_index);
            }
        }
        out.push(node_index);
    }
    out
}

// The expansion cursor (module, unit, scope, whens, stack, depth, path) travels as one unit.
#[allow(clippy::too_many_arguments)]
fn expand_uses<'a>(
    program: &mut Program<'a>,
    arena: &mut Arena<'a>,
    module: u16,
    unit: u16,
    uses: &'a Statement,
    scope: u32,
    inherited_whens: &[StmtRef<'a>],
    stack: &mut Vec<(u16, u32)>,
    depth: u32,
    path: &mut Vec<String>,
) -> Vec<u32> {
    let allowed = match crate::resolve::feature::evaluate_all(program, unit, uses) {
        Ok(value) => value,
        Err(diagnostic) => {
            program.diagnostics.push(diagnostic);
            false
        }
    };
    if !allowed {
        let expression = uses
            .children_of(Keyword::IfFeature)
            .filter_map(Statement::argument)
            .collect::<Vec<_>>()
            .join(" and ");
        program.excluded.push(crate::schema::ExcludedPath {
            path: format!("/{}", path.join("/")),
            expression,
            span: uses.span,
        });
        return Vec::new();
    }
    let Some(name) = uses.argument() else {
        return Vec::new();
    };
    let def = match program.lookup_qualified(scope, unit, DefKind::Grouping, name) {
        Ok(Some(def)) => def.clone(),
        Ok(None) => {
            program.error(
                DiagCode::GroupingNotFound,
                unit,
                uses.span,
                format!("grouping `{name}` is not visible here"),
            );
            return Vec::new();
        }
        Err(diagnostic) => {
            program.diagnostics.push(diagnostic);
            return Vec::new();
        }
    };
    let key = (def.unit, def.stmt.id);
    if stack.contains(&key) {
        let mut chain: Vec<String> = stack
            .iter()
            .map(|(unit, id)| {
                format!(
                    "{}:{}",
                    program.module_name(*unit),
                    program
                        .ast(*unit)
                        .and_then(|ast| find_statement(&ast.root, *id))
                        .and_then(Statement::argument)
                        .unwrap_or("grouping")
                )
            })
            .collect();
        chain.push(name.to_string());
        program.error(
            DiagCode::GroupingCycle,
            unit,
            uses.span,
            format!("grouping cycle: {}", chain.join(" -> ")),
        );
        return Vec::new();
    }
    if stack.len() >= MAX_GROUPING_DEPTH || depth >= MAX_GROUPING_DEPTH as u32 {
        program.error(
            DiagCode::GroupingDepth,
            unit,
            uses.span,
            format!("uses expansion exceeds the {MAX_GROUPING_DEPTH}-level limit"),
        );
        return Vec::new();
    }
    let mut whens = inherited_whens.to_vec();
    for when in uses.children_of(Keyword::When) {
        whens.push(StmtRef { stmt: when });
    }
    stack.push(key);
    let grouping_scope = if def.body_scope == NO_SCOPE {
        scope
    } else {
        def.body_scope
    };
    let nodes = expand_children(
        program,
        arena,
        module,
        def.unit,
        def.stmt,
        grouping_scope,
        &whens,
        stack,
        depth.saturating_add(1),
        path,
        false,
    );
    stack.pop();
    for refine_stmt in uses.children_of(Keyword::Refine) {
        refine::apply(program, arena, &nodes, refine_stmt, def.unit);
    }
    for augment_stmt in uses.children_of(Keyword::Augment) {
        apply_relative_augment(
            program,
            arena,
            module,
            def.unit,
            augment_stmt,
            &nodes,
            grouping_scope,
            &whens,
            stack,
            depth,
            path,
        );
    }
    nodes
}

// The expansion cursor (module, unit, scope, whens, stack, depth, path) travels as one unit.
#[allow(clippy::too_many_arguments)]
fn apply_relative_augment<'a>(
    program: &mut Program<'a>,
    arena: &mut Arena<'a>,
    module: u16,
    unit: u16,
    augment: &'a Statement,
    nodes: &[u32],
    scope: u32,
    whens: &[StmtRef<'a>],
    stack: &mut Vec<(u16, u32)>,
    depth: u32,
    path: &mut Vec<String>,
) {
    let Some(target_path) = augment.argument() else {
        return;
    };
    let path_depth = target_path
        .split('/')
        .filter(|segment| !segment.is_empty())
        .count();
    if path_depth > 32 {
        program.error(
            DiagCode::AugmentDepth,
            unit,
            augment.span,
            "augment path exceeds the 32-level limit",
        );
        return;
    }
    let Some(target) = find_relative(program, arena, nodes, unit, target_path) else {
        program.error(
            DiagCode::AugmentTargetMissing,
            unit,
            augment.span,
            format!("relative augment target `{target_path}` is not in the used grouping"),
        );
        return;
    };
    let target_scope = arena
        .nodes
        .get(usize::try_from(target).unwrap_or(usize::MAX))
        .map_or(scope, |node| node.scope);
    let children = expand_children(
        program,
        arena,
        module,
        unit,
        augment,
        target_scope,
        whens,
        stack,
        depth.saturating_add(1),
        path,
        false,
    );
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

/// Finds a node by a relative path inside a slice of roots.
///
/// A prefixed step resolves through the unit's imports and must name a node in
/// that module. An unprefixed step keeps the historical local-name match.
pub(crate) fn find_relative(
    program: &Program<'_>,
    arena: &Arena<'_>,
    roots: &[u32],
    unit: u16,
    path: &str,
) -> Option<u32> {
    let mut current: Option<u32> = None;
    let segments: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
    if segments.is_empty() {
        return None;
    }
    for segment in segments {
        let (expected_module, name) = match segment.split_once(':') {
            Some((prefix, name)) => {
                let target = program.resolve_prefix(unit, prefix)?;
                (Some(program.module_of(target)), name)
            }
            None => (None, segment),
        };
        let matches = |id: &u32| {
            arena
                .nodes
                .get(usize::try_from(*id).unwrap_or(usize::MAX))
                .is_some_and(|node| {
                    node.name == name && expected_module.is_none_or(|module| node.module == module)
                })
        };
        match current {
            None => {
                current = roots.iter().copied().find(matches);
            }
            Some(parent) => {
                let children = arena
                    .nodes
                    .get(usize::try_from(parent).unwrap_or(usize::MAX))
                    .map(|node| node.children.clone())
                    .unwrap_or_default();
                current = children.iter().copied().find(matches);
            }
        }
        current?;
    }
    current
}

/// Finds a statement by id in a tree.
pub(crate) fn find_statement(root: &Statement, id: u32) -> Option<&Statement> {
    root.walk()
        .find(|(_, statement)| statement.id == id)
        .map(|(_, statement)| statement)
}

pub(crate) fn node_kind(keyword: Keyword) -> Option<NodeKind> {
    let kind = match keyword {
        Keyword::Container => NodeKind::Container,
        Keyword::Leaf => NodeKind::Leaf,
        Keyword::LeafList => NodeKind::LeafList,
        Keyword::List => NodeKind::List,
        Keyword::Choice => NodeKind::Choice,
        Keyword::Case => NodeKind::Case,
        Keyword::Anydata => NodeKind::Anydata,
        Keyword::Anyxml => NodeKind::Anyxml,
        Keyword::Rpc => NodeKind::Rpc,
        Keyword::Action => NodeKind::Action,
        Keyword::Input => NodeKind::Input,
        Keyword::Output => NodeKind::Output,
        Keyword::Notification => NodeKind::Notification,
        _ => return None,
    };
    Some(kind)
}

fn node_name(statement: &Statement) -> String {
    match statement.keyword {
        Keyword::Input => "input".to_string(),
        Keyword::Output => "output".to_string(),
        _ => statement.argument().unwrap_or("").to_string(),
    }
}
