//! Identity definitions, base resolution, cycle detection, and derivation.

use crate::error::DiagCode;
use crate::resolve::{DefKind, Program};
use crate::schema::{IdentityDef, ModuleInfo, Schema};
use std::collections::BTreeMap;

/// Collects features and identities, then resolves every identity base.
pub(crate) fn collect(program: &mut Program<'_>) {
    let modules = program.main_modules.clone();
    let mut feature_defs: BTreeMap<(u16, String), crate::schema::FeatureDef> = BTreeMap::new();
    let mut identity_defs: BTreeMap<(u16, String), IdentityDef> = BTreeMap::new();
    for module in modules {
        let Some(scope_id) = program.top_scope.get(usize::from(module)).copied() else {
            continue;
        };
        let Some(scope) = program
            .scopes
            .get(usize::try_from(scope_id).unwrap_or(usize::MAX))
        else {
            continue;
        };
        for ((kind, name), def) in &scope.defs {
            match kind {
                DefKind::Feature => {
                    feature_defs.insert(
                        (module, name.clone()),
                        crate::schema::FeatureDef {
                            module,
                            name: name.clone(),
                            span: def.span,
                        },
                    );
                }
                DefKind::Identity => {
                    identity_defs.insert(
                        (module, name.clone()),
                        IdentityDef {
                            module,
                            name: name.clone(),
                            bases: Vec::new(),
                            span: def.span,
                        },
                    );
                }
                _ => {}
            }
        }
    }

    let identity_list: Vec<(u16, String, u16, crate::span::Span)> = identity_defs
        .values()
        .filter_map(|identity| {
            let scope_id = program
                .top_scope
                .get(usize::from(identity.module))
                .copied()?;
            let scope = program.scopes.get(usize::try_from(scope_id).ok()?)?;
            let def = scope
                .defs
                .get(&(DefKind::Identity, identity.name.clone()))?;
            Some((
                identity.module,
                identity.name.clone(),
                def.unit,
                identity.span,
            ))
        })
        .collect();

    for (module, name, unit, span) in identity_list {
        let bases: Vec<String> = program
            .ast(unit)
            .and_then(|ast| {
                ast.root.children.iter().find(|statement| {
                    statement.keyword == crate::syntax::Keyword::Identity
                        && statement.argument() == Some(name.as_str())
                })
            })
            .map(|statement| {
                statement
                    .children_of(crate::syntax::Keyword::Base)
                    .filter_map(|base| base.argument().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        let mut resolved = Vec::new();
        for base in bases {
            match resolve_identity(program, unit, &base) {
                Ok(key) => resolved.push(key),
                Err(diagnostic) => program.diagnostics.push(diagnostic),
            }
        }
        if let Some(identity) = identity_defs.get_mut(&(module, name)) {
            identity.bases = resolved;
        }
        let _ = span;
    }

    program.features = feature_defs;
    program.identities = identity_defs;
}

/// Resolves one identity name in a unit's import scope.
pub(crate) fn resolve_identity(
    program: &Program<'_>,
    unit: u16,
    name: &str,
) -> Result<(u16, String), crate::error::Diagnostic> {
    let (target, local) = match name.split_once(':') {
        Some((prefix, local)) => {
            let Some(target) = program.resolve_prefix(unit, prefix) else {
                return Err(crate::error::Diagnostic::error(
                    DiagCode::UnknownPrefix,
                    program.filename(unit),
                    program
                        .ast(unit)
                        .map_or(crate::span::Span::new(0, 0, 1, 1), |ast| ast.root.span),
                    format!("unknown prefix `{prefix}`"),
                ));
            };
            (program.module_of(target), local)
        }
        None => (program.module_of(unit), name),
    };
    let Some(scope_id) = program.top_scope.get(usize::from(target)).copied() else {
        return Err(crate::error::Diagnostic::error(
            DiagCode::IdentityNotFound,
            program.filename(unit),
            program
                .ast(unit)
                .map_or(crate::span::Span::new(0, 0, 1, 1), |ast| ast.root.span),
            format!("identity `{local}` is not defined"),
        ));
    };
    let Some(scope) = program
        .scopes
        .get(usize::try_from(scope_id).unwrap_or(usize::MAX))
    else {
        return Err(crate::error::Diagnostic::error(
            DiagCode::IdentityNotFound,
            program.filename(unit),
            program
                .ast(unit)
                .map_or(crate::span::Span::new(0, 0, 1, 1), |ast| ast.root.span),
            format!("identity `{local}` is not defined"),
        ));
    };
    if scope
        .defs
        .contains_key(&(DefKind::Identity, local.to_string()))
    {
        Ok((target, local.to_string()))
    } else {
        Err(crate::error::Diagnostic::error(
            DiagCode::IdentityNotFound,
            program.filename(unit),
            program
                .ast(unit)
                .map_or(crate::span::Span::new(0, 0, 1, 1), |ast| ast.root.span),
            format!("identity `{name}` is not defined"),
        ))
    }
}

/// Checks every identity base chain for a cycle and the 32-level bound.
pub(crate) fn check(program: &mut Program<'_>) {
    let keys: Vec<(u16, String)> = program.identities.keys().cloned().collect();
    for key in keys {
        let mut stack: Vec<(u16, String)> = Vec::new();
        visit(program, &key, &mut stack);
    }
}

fn visit(program: &mut Program<'_>, key: &(u16, String), stack: &mut Vec<(u16, String)>) {
    if stack.contains(key) {
        let mut chain: Vec<String> = stack
            .iter()
            .map(|(module, name)| format!("{}:{name}", program.module_name(*module)))
            .collect();
        chain.push(format!("{}:{}", program.module_name(key.0), key.1));
        let span = program
            .identities
            .get(key)
            .map_or(crate::span::Span::new(0, 0, 1, 1), |identity| identity.span);
        program.error(
            DiagCode::IdentityCycle,
            key.0,
            span,
            format!("identity cycle: {}", chain.join(" -> ")),
        );
        return;
    }
    if stack.len() >= 32 {
        let span = program
            .identities
            .get(key)
            .map_or(crate::span::Span::new(0, 0, 1, 1), |identity| identity.span);
        program.error(
            DiagCode::IdentityDepth,
            key.0,
            span,
            "identity base chain exceeds the 32-level limit",
        );
        return;
    }
    let bases = match program.identities.get(key) {
        Some(identity) => identity.bases.clone(),
        None => return,
    };
    stack.push(key.clone());
    for base in bases {
        visit(program, &base, stack);
    }
    stack.pop();
}

/// Whether `value` names an identity derived from one of `bases`.
pub fn is_derived(schema: &Schema, value: &str, leaf_module: u16, bases: &[String]) -> bool {
    let Some(target) = resolve_value(schema, value, leaf_module) else {
        return false;
    };
    let Some(target_key) = schema
        .identities
        .get(target)
        .map(|identity| identity.key(&schema.modules))
    else {
        return false;
    };
    for base in bases {
        if derived_from(schema, &target_key, base, 0) {
            return true;
        }
    }
    false
}

fn resolve_value(schema: &Schema, value: &str, leaf_module: u16) -> Option<usize> {
    let (module, name) = match value.split_once(':') {
        Some((prefix, name)) => {
            let module = schema
                .modules
                .iter()
                .position(|module| module.name == prefix || module.prefix == prefix)?;
            (u16::try_from(module).ok()?, name)
        }
        None => (leaf_module, value),
    };
    schema
        .identities
        .iter()
        .position(|identity| identity.module == module && identity.name == name)
}

fn derived_from(schema: &Schema, target: &str, base: &str, depth: u32) -> bool {
    if depth > 32 {
        return false;
    }
    if target == base {
        return true;
    }
    let Some(identity) = schema
        .identities
        .iter()
        .find(|identity| identity.key(&schema.modules) == target)
    else {
        return false;
    };
    let modules: &[ModuleInfo] = &schema.modules;
    identity.bases.iter().any(|(module, name)| {
        let key = modules
            .get(usize::from(*module))
            .map(|module| format!("{}:{name}", module.name))
            .unwrap_or_default();
        derived_from(schema, &key, base, depth.saturating_add(1))
    })
}
