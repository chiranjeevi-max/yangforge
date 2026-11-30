//! `refine` application to an expanded `uses` copy.

use crate::error::DiagCode;
use crate::resolve::uses::find_relative;
use crate::resolve::{Arena, Program, StmtRef};
use crate::syntax::{Keyword, Statement};

/// Applies one `refine` statement to the expanded copy.
pub(crate) fn apply<'a>(
    program: &mut Program<'a>,
    arena: &mut Arena<'a>,
    roots: &[u32],
    refine: &'a Statement,
    unit: u16,
    fallback_scope: u32,
) {
    let Some(path) = refine.argument() else {
        return;
    };
    let allowed = match crate::resolve::feature::evaluate_all(program, unit, refine) {
        Ok(value) => value,
        Err(diagnostic) => {
            program.diagnostics.push(diagnostic);
            false
        }
    };
    if !allowed {
        return;
    }
    let Some(target) = find_relative(arena, roots, path) else {
        program.error(
            DiagCode::RefineTargetMissing,
            unit,
            refine.span,
            format!("refine target `{path}` is not in the expanded grouping"),
        );
        return;
    };
    let _ = fallback_scope;
    if let Some(node) = arena
        .nodes
        .get_mut(usize::try_from(target).unwrap_or(usize::MAX))
    {
        node.overrides.push(StmtRef { stmt: refine });
    }
}

/// Returns the first override with `keyword`.
pub(crate) fn override_child<'a>(
    node: &'a crate::resolve::ExpandedNode<'a>,
    keyword: Keyword,
) -> Option<&'a Statement> {
    node.overrides.iter().find_map(|overlay| {
        overlay
            .stmt
            .children_of(keyword)
            .next()
            .filter(|_| overlay.stmt.keyword == Keyword::Refine)
    })
}

/// Every override child with `keyword`.
pub(crate) fn override_children<'a>(
    node: &'a crate::resolve::ExpandedNode<'a>,
    keyword: Keyword,
) -> impl Iterator<Item = &'a Statement> + 'a {
    node.overrides
        .iter()
        .filter(move |overlay| overlay.stmt.keyword == Keyword::Refine)
        .flat_map(move |overlay| overlay.stmt.children_of(keyword))
}
