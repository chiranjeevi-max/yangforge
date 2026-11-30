//! Lexical definition scopes.
//!
//! A definition is visible from the statement that introduces it and every
//! descendant, including inside a grouping body. Each statement with a body
//! opens a child scope; a definition records the scope its body opened, so a
//! grouping copied by `uses` resolves names in its original scope.

use crate::error::DiagCode;
use crate::resolve::{Def, DefKind, NO_SCOPE, Program, Scope};
use crate::syntax::{Keyword, Statement};

/// Builds every module's scope tree.
pub(crate) fn build(program: &mut Program<'_>) {
    let units = program.units;
    let count = units.len();
    program.scopes = Vec::new();
    program.top_scope = vec![NO_SCOPE; count];
    program.body_scope_of = vec![Vec::new(); count];
    for (index, unit) in units.iter().enumerate() {
        let max_id = unit
            .ast
            .root
            .walk()
            .map(|(_, statement)| statement.id)
            .max()
            .unwrap_or(0);
        program.body_scope_of[index] =
            vec![NO_SCOPE; usize::try_from(max_id).unwrap_or(0).saturating_add(1)];
    }
    let merged = program.merged.clone();
    let modules = program.main_modules.clone();
    for module in modules {
        let top = push_scope(program, None);
        program.top_scope[usize::from(module)] = top;
        if let Some(unit_list) = merged.get(&module) {
            for unit in unit_list {
                program.top_scope[usize::from(*unit)] = top;
            }
        }
        if let Some(unit_list) = merged.get(&module) {
            for unit in unit_list {
                let Some(ast) = program.ast(*unit) else {
                    continue;
                };
                walk(program, *unit, &ast.root, top);
            }
        }
    }
    let _ = units;
}

fn walk<'a>(program: &mut Program<'a>, unit: u16, parent: &'a Statement, scope: u32) {
    for child in &parent.children {
        let kind = def_kind(child.keyword);
        let body_scope = if child.children.is_empty() {
            NO_SCOPE
        } else {
            let scope_id = push_scope(program, Some(scope));
            if let Some(slots) = program.body_scope_of.get_mut(usize::from(unit))
                && let Some(slot) = slots.get_mut(usize::try_from(child.id).unwrap_or(usize::MAX))
            {
                *slot = scope_id;
            }
            scope_id
        };
        if let Some(kind) = kind {
            let name = child.argument().unwrap_or("").to_string();
            if name.is_empty() {
                continue;
            }
            let def = Def {
                unit,
                stmt: child,
                body_scope,
                span: child.span,
            };
            if let Some(scope_data) = program
                .scopes
                .get_mut(usize::try_from(scope).unwrap_or(usize::MAX))
            {
                if let Some(existing) = scope_data.defs.get(&(kind, name.clone())) {
                    let related = existing.span;
                    program.error_with_related(
                        DiagCode::DuplicateDefinition,
                        unit,
                        child.span,
                        format!(
                            "{} `{name}` is already defined in this scope",
                            kind_name(kind)
                        ),
                        related,
                    );
                } else {
                    scope_data.defs.insert((kind, name), def);
                }
            }
        }
        if body_scope != NO_SCOPE {
            walk(program, unit, child, body_scope);
        }
    }
}

fn push_scope(program: &mut Program<'_>, parent: Option<u32>) -> u32 {
    let id = u32::try_from(program.scopes.len()).unwrap_or(NO_SCOPE);
    program.scopes.push(Scope {
        parent,
        defs: Default::default(),
    });
    id
}

fn def_kind(keyword: Keyword) -> Option<DefKind> {
    match keyword {
        Keyword::Typedef => Some(DefKind::Typedef),
        Keyword::Grouping => Some(DefKind::Grouping),
        Keyword::Identity => Some(DefKind::Identity),
        Keyword::Feature => Some(DefKind::Feature),
        _ => None,
    }
}

fn kind_name(kind: DefKind) -> &'static str {
    match kind {
        DefKind::Typedef => "typedef",
        DefKind::Grouping => "grouping",
        DefKind::Identity => "identity",
        DefKind::Feature => "feature",
    }
}
