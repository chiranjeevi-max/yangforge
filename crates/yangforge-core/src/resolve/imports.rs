//! Module index, revision selection, import/include graphs, and merge order.

use crate::error::DiagCode;
use crate::resolve::Program;
use crate::syntax::{Module, ModuleKind};
use std::collections::BTreeMap;

/// Builds the module index, prefix maps, and merged unit lists.
pub(crate) fn build(program: &mut Program<'_>) -> Result<(), crate::resolve::CompileError> {
    let units = program.units;
    let mut modules: BTreeMap<String, Vec<u16>> = BTreeMap::new();
    let mut submodules: BTreeMap<String, Vec<u16>> = BTreeMap::new();
    for (index, unit) in units.iter().enumerate() {
        let Ok(id) = u16::try_from(index) else {
            continue;
        };
        check_filename(program, id, unit);
        match unit.ast.kind {
            ModuleKind::Module => modules.entry(unit.ast.name.clone()).or_default().push(id),
            ModuleKind::Submodule => submodules
                .entry(unit.ast.name.clone())
                .or_default()
                .push(id),
        }
    }

    // Every import and include request narrows the revision selected for a
    // name. Two different requested revisions are a conflict, because one
    // compile carries one revision of each module.
    let mut module_requests: BTreeMap<String, Option<String>> = BTreeMap::new();
    let mut submodule_requests: BTreeMap<String, Option<String>> = BTreeMap::new();
    for unit in units {
        for import in &unit.ast.imports {
            merge_request(
                &mut module_requests,
                &import.module,
                import.revision.as_deref(),
            );
        }
        for include in &unit.ast.includes {
            merge_request(
                &mut submodule_requests,
                &include.submodule,
                include.revision.as_deref(),
            );
        }
    }

    let mut selected_modules: BTreeMap<String, u16> = BTreeMap::new();
    for (name, candidates) in &modules {
        let requested = module_requests.get(name).and_then(Option::as_deref);
        match select_revision(program, candidates, requested, name) {
            Some(id) => {
                selected_modules.insert(name.clone(), id);
            }
            None => {
                let unit = candidates.first().copied().unwrap_or(0);
                program.error(
                    DiagCode::RevisionNotFound,
                    unit,
                    root_span(program, unit),
                    format!(
                        "module `{name}` has no revision `{}`",
                        requested.unwrap_or("")
                    ),
                );
            }
        }
    }
    let mut selected_submodules: BTreeMap<String, u16> = BTreeMap::new();
    for (name, candidates) in &submodules {
        let requested = submodule_requests.get(name).and_then(Option::as_deref);
        match select_revision(program, candidates, requested, name) {
            Some(id) => {
                selected_submodules.insert(name.clone(), id);
            }
            None => {
                let unit = candidates.first().copied().unwrap_or(0);
                program.error(
                    DiagCode::RevisionNotFound,
                    unit,
                    root_span(program, unit),
                    format!(
                        "submodule `{name}` has no revision `{}`",
                        requested.unwrap_or("")
                    ),
                );
            }
        }
    }

    // Duplicate namespaces make an unprefixed identity or top-level name
    // ambiguous, so they are refused before any schema exists.
    let mut namespaces: BTreeMap<String, u16> = BTreeMap::new();
    for (name, unit) in &selected_modules {
        let Some(ast) = program.ast(*unit) else {
            continue;
        };
        let Some(namespace) = ast.namespace.as_deref() else {
            continue;
        };
        if let Some(first) = namespaces.insert(namespace.to_string(), *unit) {
            let first_name = program
                .ast(first)
                .map_or("", |module| module.name.as_str())
                .to_string();
            program.error(
                DiagCode::DuplicateNamespace,
                *unit,
                ast.root.span,
                format!("namespace `{namespace}` is already used by module `{first_name}`"),
            );
        }
        let _ = name;
    }

    program.selected_modules = selected_modules;
    program.selected_submodules = selected_submodules;
    program.imports = vec![BTreeMap::new(); units.len()];
    program.module_of = vec![0; units.len()];
    program.namespace = vec![None; units.len()];

    // Resolve `belongs-to` before prefixes so a submodule can map its parent's
    // prefix to the parent unit.
    for (index, unit) in units.iter().enumerate() {
        let Ok(id) = u16::try_from(index) else {
            continue;
        };
        if unit.ast.kind == ModuleKind::Submodule {
            let Some(parent_name) = unit.ast.belongs_to.as_deref() else {
                continue;
            };
            match program.selected_modules.get(parent_name).copied() {
                Some(parent) => {
                    program.module_of[usize::from(id)] = parent;
                }
                None => {
                    program.error(
                        DiagCode::SubmoduleNotFound,
                        id,
                        unit.ast.root.span,
                        format!("submodule belongs to unknown module `{parent_name}`"),
                    );
                }
            }
        } else {
            program.module_of[usize::from(id)] = id;
            program.namespace[usize::from(id)] = unit.ast.namespace.clone();
        }
    }

    build_prefixes(program);
    if program.has_errors() {
        return Err(crate::resolve::CompileError::from_diagnostics(
            std::mem::take(&mut program.diagnostics),
        ));
    }
    check_import_cycles(program);
    build_merged(program);
    order_modules(program);
    Ok(())
}

fn check_filename(program: &mut Program<'_>, unit: u16, unit_data: &crate::resolve::Unit) {
    let Some(stem) = unit_data.filename.strip_suffix(".yang") else {
        program.error(
            DiagCode::FilenameMismatch,
            unit,
            unit_data.ast.root.span,
            format!("file `{}` does not end in `.yang`", unit_data.filename),
        );
        return;
    };
    let name = stem.split('@').next().unwrap_or(stem);
    if name != unit_data.ast.name {
        program.error(
            DiagCode::FilenameMismatch,
            unit,
            unit_data.ast.root.span,
            format!(
                "file `{}` declares module `{}`",
                unit_data.filename, unit_data.ast.name
            ),
        );
    }
}

fn merge_request(
    requests: &mut BTreeMap<String, Option<String>>,
    name: &str,
    revision: Option<&str>,
) {
    match requests.get(name) {
        Some(Some(existing)) => {
            if let Some(revision) = revision
                && revision != existing
            {
                requests.insert(name.to_string(), None);
            }
        }
        Some(None) => {}
        None => {
            requests.insert(name.to_string(), revision.map(str::to_string));
        }
    }
}

fn select_revision(
    program: &mut Program<'_>,
    candidates: &[u16],
    requested: Option<&str>,
    name: &str,
) -> Option<u16> {
    let mut matching: Vec<u16> = candidates
        .iter()
        .copied()
        .filter(|unit| {
            program.ast(*unit).is_some_and(|ast| {
                requested.is_none_or(|requested| {
                    ast.revisions
                        .iter()
                        .any(|revision| revision.date == requested)
                })
            })
        })
        .collect();
    if matching.is_empty() {
        return None;
    }
    matching.sort_by_key(|unit| {
        let revision = program
            .ast(*unit)
            .and_then(|ast| ast.revisions.first())
            .map_or("", |revision| revision.date.as_str());
        (std::cmp::Reverse(revision.to_string()), *unit)
    });
    if matching.len() > 1 {
        let first = matching.first().copied().unwrap_or(0);
        let second = matching.get(1).copied().unwrap_or(0);
        let first_revision = program
            .ast(first)
            .and_then(|ast| ast.revisions.first())
            .map_or("", |revision| revision.date.as_str())
            .to_string();
        let second_revision = program
            .ast(second)
            .and_then(|ast| ast.revisions.first())
            .map_or("", |revision| revision.date.as_str())
            .to_string();
        if first_revision == second_revision {
            program.error_with_related(
                DiagCode::ModuleConflict,
                second,
                root_span(program, second),
                format!("module `{name}` revision `{second_revision}` is loaded twice"),
                root_span(program, first),
            );
        }
    }
    matching.first().copied()
}

fn root_span(program: &Program<'_>, unit: u16) -> crate::span::Span {
    program
        .ast(unit)
        .map_or(crate::span::Span::new(0, 0, 1, 1), |ast| ast.root.span)
}

fn build_prefixes(program: &mut Program<'_>) {
    let units = program.units;
    for (index, unit_data) in units.iter().enumerate() {
        let Ok(unit) = u16::try_from(index) else {
            continue;
        };
        let mut prefixes: BTreeMap<String, u16> = BTreeMap::new();
        match unit_data.ast.kind {
            ModuleKind::Module => {
                if let Some(prefix) = unit_data.ast.prefix.as_ref() {
                    prefixes.insert(prefix.clone(), unit);
                }
            }
            ModuleKind::Submodule => {
                let parent = program.module_of(unit);
                if let Some(belongs) = unit_data.ast.child_belongs_to() {
                    prefixes.insert(belongs, parent);
                }
            }
        }
        for import in &unit_data.ast.imports {
            let Some(prefix) = import.prefix.as_deref() else {
                continue;
            };
            let Some(target) = program.selected_modules.get(&import.module).copied() else {
                program.error(
                    DiagCode::ImportNotFound,
                    unit,
                    import.span,
                    format!("imported module `{}` is not in the load", import.module),
                );
                continue;
            };
            if let Some(existing) = prefixes.insert(prefix.to_string(), target)
                && existing != target
            {
                program.error(
                    DiagCode::DuplicatePrefix,
                    unit,
                    import.span,
                    format!("prefix `{prefix}` is already bound to another module"),
                );
            }
        }
        program.imports[usize::from(unit)] = prefixes;
    }
}

fn check_import_cycles(program: &mut Program<'_>) {
    let count = program.units.len();
    let mut color = vec![0u8; count];
    let mut stack: Vec<u16> = Vec::new();
    for start in 0..count {
        let Ok(start) = u16::try_from(start) else {
            continue;
        };
        if color.get(start as usize).copied().unwrap_or(2) == 0 {
            visit_imports(program, start, &mut color, &mut stack);
        }
    }
}

fn visit_imports(program: &mut Program<'_>, unit: u16, color: &mut [u8], stack: &mut Vec<u16>) {
    let Some(slot) = color.get_mut(usize::from(unit)) else {
        return;
    };
    *slot = 1;
    stack.push(unit);
    let imports: Vec<(u16, String, crate::span::Span)> = program
        .units
        .get(usize::from(unit))
        .map(|unit_data| {
            unit_data
                .ast
                .imports
                .iter()
                .filter_map(|import| {
                    let target = program.selected_modules.get(&import.module).copied()?;
                    Some((target, import.module.clone(), import.span))
                })
                .collect()
        })
        .unwrap_or_default();
    for (target, name, span) in imports {
        match color.get(usize::from(target)).copied().unwrap_or(2) {
            0 => visit_imports(program, target, color, stack),
            1 => {
                let chain = chain_names(program, stack, target);
                program.error(
                    DiagCode::ImportCycle,
                    unit,
                    span,
                    format!("import cycle through `{name}`: {chain}"),
                );
            }
            _ => {}
        }
    }
    stack.pop();
    if let Some(slot) = color.get_mut(usize::from(unit)) {
        *slot = 2;
    }
}

fn chain_names(program: &Program<'_>, stack: &[u16], target: u16) -> String {
    let mut names = Vec::new();
    let mut started = false;
    for unit in stack {
        if *unit == target {
            started = true;
        }
        if started {
            names.push(program.module_name(*unit).to_string());
        }
    }
    names.push(program.module_name(target).to_string());
    names.join(" -> ")
}

fn build_merged(program: &mut Program<'_>) {
    let module_units: Vec<u16> = program.selected_modules.values().copied().collect();
    for module in module_units {
        let mut merged = Vec::new();
        let mut stack = Vec::new();
        collect_includes(program, module, &mut merged, &mut stack);
        program.merged.insert(module, merged);
    }
}

fn collect_includes(
    program: &mut Program<'_>,
    module: u16,
    merged: &mut Vec<u16>,
    stack: &mut Vec<u16>,
) {
    if stack.contains(&module) {
        let chain = stack
            .iter()
            .map(|unit| program.module_name(*unit).to_string())
            .collect::<Vec<_>>()
            .join(" -> ");
        program.error(
            DiagCode::SubmoduleCycle,
            module,
            root_span(program, module),
            format!("include cycle: {chain}"),
        );
        return;
    }
    if merged.contains(&module) {
        return;
    }
    stack.push(module);
    merged.push(module);
    let includes: Vec<(String, Option<String>, crate::span::Span)> = program
        .ast(module)
        .map(|ast| {
            ast.includes
                .iter()
                .map(|include| {
                    (
                        include.submodule.clone(),
                        include.revision.clone(),
                        include.span,
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    for (name, revision, span) in includes {
        let Some(submodule) = program.selected_submodules.get(&name).copied() else {
            program.error(
                DiagCode::SubmoduleNotFound,
                module,
                span,
                format!("included submodule `{name}` is not in the load"),
            );
            continue;
        };
        let expected = program
            .ast(module)
            .map(|ast| ast.name.as_str())
            .unwrap_or("");
        let belongs = program
            .ast(submodule)
            .and_then(|ast| ast.belongs_to.as_deref())
            .unwrap_or("");
        if belongs != expected {
            program.error(
                DiagCode::BelongsToMismatch,
                submodule,
                root_span(program, submodule),
                format!("submodule `{name}` belongs to `{belongs}`, not `{expected}`"),
            );
            continue;
        }
        let _ = revision;
        collect_includes(program, submodule, merged, stack);
    }
    stack.pop();
}

fn order_modules(program: &mut Program<'_>) {
    let mut order = Vec::new();
    let mut visited: BTreeMap<u16, bool> = BTreeMap::new();
    let mut names: Vec<(String, u16)> = program
        .selected_modules
        .iter()
        .map(|(name, unit)| (name.clone(), *unit))
        .collect();
    names.sort();
    for (_, unit) in names {
        visit_order(program, unit, &mut visited, &mut order);
    }
    program.main_modules = order;
}

fn visit_order(
    program: &Program<'_>,
    unit: u16,
    visited: &mut BTreeMap<u16, bool>,
    order: &mut Vec<u16>,
) {
    if visited.get(&unit).copied().unwrap_or(false) {
        return;
    }
    visited.insert(unit, true);
    let mut imports: Vec<(String, u16)> = program
        .ast(unit)
        .map(|ast| {
            ast.imports
                .iter()
                .filter_map(|import| {
                    let target = program.selected_modules.get(&import.module).copied()?;
                    Some((import.module.clone(), target))
                })
                .collect()
        })
        .unwrap_or_default();
    imports.sort();
    for (_, target) in imports {
        visit_order(program, target, visited, order);
    }
    order.push(unit);
}

trait BelongsTo {
    fn child_belongs_to(&self) -> Option<String>;
}

impl BelongsTo for Module {
    fn child_belongs_to(&self) -> Option<String> {
        self.root
            .child(crate::syntax::Keyword::BelongsTo)
            .and_then(|statement| {
                statement
                    .child(crate::syntax::Keyword::Prefix)
                    .and_then(crate::syntax::Statement::argument)
                    .map(str::to_string)
            })
    }
}
