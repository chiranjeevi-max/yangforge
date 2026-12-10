//! Type resolution: built-ins, typedef chains, restrictions, unions, and
//! identityref bases.

use crate::error::DiagCode;
use crate::resolve::{DefKind, Program};
use crate::schema::Schema;
use crate::schema::path::parse_leafref_path;
use crate::schema::pattern::Pattern;
use crate::schema::types::{BaseType, BitItem, EnumItem, TypeDef, parse_decimal, parse_intervals};
use crate::syntax::{Keyword, Statement};

/// Maximum typedef chain depth.
pub const MAX_TYPEDEF_DEPTH: u32 = 32;

/// Resolves the type of a leaf or leaf-list statement.
pub(crate) fn resolve_leaf_type(
    program: &mut Program<'_>,
    schema: &mut Schema,
    unit: u16,
    scope: u32,
    statement: &Statement,
) -> Option<u32> {
    let type_statement = statement.child(Keyword::Type)?;
    let mut stack = Vec::new();
    resolve_type(
        program,
        schema,
        TypeCursor {
            unit,
            scope,
            statement: type_statement,
            depth: 0,
        },
        &mut stack,
    )
}

/// One typedef-chain position: the statement, its scope, and its depth.
struct TypeCursor<'a> {
    unit: u16,
    scope: u32,
    statement: &'a Statement,
    depth: u32,
}

fn resolve_type(
    program: &mut Program<'_>,
    schema: &mut Schema,
    cursor: TypeCursor<'_>,
    stack: &mut Vec<(u16, u32)>,
) -> Option<u32> {
    if cursor.depth > MAX_TYPEDEF_DEPTH {
        program.error(
            DiagCode::TypedefDepth,
            cursor.unit,
            cursor.statement.span,
            format!("typedef chain exceeds the {MAX_TYPEDEF_DEPTH}-level limit"),
        );
        return None;
    }
    let name = cursor.statement.argument().unwrap_or("");
    let mut base = if let Some(base_type) = BaseType::from_name(name) {
        TypeDef::builtin(base_type, cursor.statement.span)
    } else {
        let def = match program.lookup_qualified(cursor.scope, cursor.unit, DefKind::Typedef, name)
        {
            Ok(Some(def)) => def.clone(),
            Ok(None) => {
                program.error(
                    DiagCode::TypedefNotFound,
                    cursor.unit,
                    cursor.statement.span,
                    format!("type `{name}` is not a built-in and no typedef is visible"),
                );
                return None;
            }
            Err(diagnostic) => {
                program.diagnostics.push(diagnostic);
                return None;
            }
        };
        let key = (def.unit, def.stmt.id);
        if stack.contains(&key) {
            let mut chain: Vec<String> = stack
                .iter()
                .map(|(unit, _)| program.module_name(*unit).to_string())
                .collect();
            chain.push(name.to_string());
            program.error(
                DiagCode::TypedefCycle,
                cursor.unit,
                cursor.statement.span,
                format!("typedef cycle: {}", chain.join(" -> ")),
            );
            return None;
        }
        if stack.len() >= MAX_TYPEDEF_DEPTH as usize {
            program.error(
                DiagCode::TypedefDepth,
                cursor.unit,
                cursor.statement.span,
                format!("typedef chain exceeds the {MAX_TYPEDEF_DEPTH}-level limit"),
            );
            return None;
        }
        let inner = def.stmt.child(Keyword::Type)?;
        stack.push(key);
        let resolved = resolve_type(
            program,
            schema,
            TypeCursor {
                unit: def.unit,
                scope: def.body_scope,
                statement: inner,
                depth: cursor.depth.saturating_add(1),
            },
            stack,
        );
        stack.pop();
        let mut resolved = schema.types.get(usize::try_from(resolved?).ok()?)?.clone();
        if let Some(default) = def
            .stmt
            .child(Keyword::Default)
            .and_then(Statement::argument)
        {
            resolved.default = Some(default.to_string());
        }
        resolved.span = cursor.statement.span;
        resolved
    };

    apply_restrictions(program, schema, cursor, &mut base, stack)?;

    let id = u32::try_from(schema.types.len()).ok()?;
    schema.types.push(base);
    Some(id)
}

fn apply_restrictions(
    program: &mut Program<'_>,
    schema: &mut Schema,
    cursor: TypeCursor<'_>,
    base: &mut TypeDef,
    stack: &mut Vec<(u16, u32)>,
) -> Option<()> {
    if base.base == BaseType::Decimal64 && base.fraction_digits == 0 {
        for child in cursor.statement.children_of(Keyword::FractionDigits) {
            let Some(text) = child.argument() else {
                continue;
            };
            let Ok(digits) = text.parse::<u8>() else {
                continue;
            };
            base.fraction_digits = digits;
            break;
        }
    } else if base.base == BaseType::Decimal64
        && let Some(child) = cursor.statement.child(Keyword::FractionDigits)
    {
        program.error(
            DiagCode::InvalidArgument,
            cursor.unit,
            child.span,
            "a derived decimal64 may not change fraction-digits",
        );
        return None;
    }
    if base.base == BaseType::Enumeration {
        apply_enums(program, cursor.unit, base, cursor.statement)?;
    }
    if base.base == BaseType::Bits {
        apply_bits(program, cursor.unit, base, cursor.statement)?;
    }
    for child in &cursor.statement.children {
        match child.keyword {
            Keyword::Range => {
                let Some(text) = child.argument() else {
                    continue;
                };
                let base_intervals = base.numeric_intervals();
                let decimal = if base.base == BaseType::Decimal64 {
                    Some(base.fraction_digits)
                } else {
                    None
                };
                match parse_intervals(text, &base_intervals, decimal) {
                    Ok(intervals) => {
                        if intervals.len() > 64 {
                            program.error(
                                DiagCode::LimitExceeded,
                                cursor.unit,
                                child.span,
                                "range has more than 64 intervals",
                            );
                            return None;
                        }
                        base.ranges = intervals;
                    }
                    Err(message) => {
                        program.error(
                            DiagCode::RangeOutOfBase,
                            cursor.unit,
                            child.span,
                            format!("invalid range `{text}`: {message}"),
                        );
                        return None;
                    }
                }
            }
            Keyword::Length => {
                let Some(text) = child.argument() else {
                    continue;
                };
                if !base.base.has_length() {
                    program.error(
                        DiagCode::StatementNotAllowed,
                        cursor.unit,
                        child.span,
                        "`length` applies only to string and binary",
                    );
                    return None;
                }
                let base_intervals = base.length_intervals();
                match parse_intervals(text, &base_intervals, None) {
                    Ok(intervals) => {
                        if intervals.len() > 64 {
                            program.error(
                                DiagCode::LimitExceeded,
                                cursor.unit,
                                child.span,
                                "length has more than 64 intervals",
                            );
                            return None;
                        }
                        base.lengths = intervals;
                    }
                    Err(message) => {
                        program.error(
                            DiagCode::LengthOutOfBase,
                            cursor.unit,
                            child.span,
                            format!("invalid length `{text}`: {message}"),
                        );
                        return None;
                    }
                }
            }
            Keyword::Pattern => {
                if base.base != BaseType::String {
                    program.error(
                        DiagCode::StatementNotAllowed,
                        cursor.unit,
                        child.span,
                        "`pattern` applies only to string",
                    );
                    return None;
                }
                let Some(source) = child.argument() else {
                    continue;
                };
                let invert = child.child(Keyword::Modifier).and_then(Statement::argument)
                    == Some("invert-match");
                let pattern = Pattern::compile(source, invert);
                if base.patterns.len() >= 32 {
                    program.error(
                        DiagCode::LimitExceeded,
                        cursor.unit,
                        child.span,
                        "type has more than 32 patterns",
                    );
                    return None;
                }
                if let Some(unsupported) = &pattern.unsupported {
                    base.unsupported
                        .push(crate::schema::types::TypeUnsupported {
                            kind: crate::schema::types::UnsupportedKind::Pattern,
                            reason: format!("pattern `{source}`: {unsupported}"),
                        });
                }
                base.patterns.push(pattern);
            }
            Keyword::FractionDigits => {
                // Already applied in the pre-scan so a range that appears
                // before fraction-digits is parsed at the right scale.
            }
            Keyword::Enum | Keyword::Bit => {
                // Applied once for the whole type statement above, so a
                // defining enumeration is not mistaken for a restriction.
            }
            Keyword::Path => {
                let Some(text) = child.argument() else {
                    continue;
                };
                if base.base != BaseType::Leafref {
                    program.error(
                        DiagCode::StatementNotAllowed,
                        cursor.unit,
                        child.span,
                        "`path` applies only to leafref",
                    );
                    return None;
                }
                if parse_leafref_path(text).is_err() {
                    program.error(
                        DiagCode::InvalidArgument,
                        cursor.unit,
                        child.span,
                        format!("invalid leafref path `{text}`"),
                    );
                    return None;
                }
                base.leafref_path = Some(text.to_string());
                base.path_unit = cursor.unit;
            }
            Keyword::RequireInstance => {
                let Some(text) = child.argument() else {
                    continue;
                };
                if !matches!(base.base, BaseType::Leafref | BaseType::InstanceIdentifier) {
                    program.error(
                        DiagCode::StatementNotAllowed,
                        cursor.unit,
                        child.span,
                        "`require-instance` applies only to leafref and instance-identifier",
                    );
                    return None;
                }
                base.require_instance = text == "true";
            }
            Keyword::Base => {
                if base.base != BaseType::Identityref {
                    continue;
                }
                let Some(name) = child.argument() else {
                    continue;
                };
                match crate::resolve::identity::resolve_identity(program, cursor.unit, name) {
                    Ok((module, local)) => {
                        let key = format!("{}:{local}", program.module_name(module));
                        if !base.bases.contains(&key) {
                            base.bases.push(key);
                        }
                    }
                    Err(diagnostic) => {
                        program.diagnostics.push(diagnostic);
                        return None;
                    }
                }
            }
            Keyword::Type => {
                if base.base != BaseType::Union {
                    continue;
                }
                let member = resolve_type(
                    program,
                    schema,
                    TypeCursor {
                        unit: cursor.unit,
                        scope: cursor.scope,
                        statement: child,
                        depth: cursor.depth.saturating_add(1),
                    },
                    stack,
                )?;
                if let Some(member_type) = schema.types.get(usize::try_from(member).ok()?)
                    && member_type.leafref_path.is_some()
                {
                    base.unsupported
                        .push(crate::schema::types::TypeUnsupported {
                            kind: crate::schema::types::UnsupportedKind::Leafref,
                            reason: "a leafref union member has no single target".to_string(),
                        });
                }
                base.members.push(member);
            }
            _ => {}
        }
    }
    if base.base == BaseType::Union {
        if base.members.len() > 64 {
            program.error(
                DiagCode::LimitExceeded,
                cursor.unit,
                cursor.statement.span,
                "union has more than 64 members",
            );
            return None;
        }
        if base.members.len() == 1
            && let Some(member) = base.members.first().copied()
            && let Some(member_type) = schema.types.get(usize::try_from(member).ok()?)
            && member_type.leafref_path.is_some()
        {
            let mut flattened = member_type.clone();
            flattened.name = "leafref".to_string();
            *base = flattened;
        }
        if base
            .members
            .iter()
            .filter_map(|member| schema.types.get(usize::try_from(*member).ok()?))
            .any(|member| member.leafref_path.is_some())
            && base.members.len() > 1
        {
            base.unsupported
                .push(crate::schema::types::TypeUnsupported {
                    kind: crate::schema::types::UnsupportedKind::Leafref,
                    reason: "a leafref union member is supported only when it is the sole member"
                        .to_string(),
                });
        }
    }
    Some(())
}

fn apply_enums(
    program: &mut Program<'_>,
    unit: u16,
    base: &mut TypeDef,
    type_statement: &Statement,
) -> Option<()> {
    let children: Vec<&Statement> = type_statement.children_of(Keyword::Enum).collect();
    if children.is_empty() {
        return Some(());
    }
    let inherited = base.enums.clone();
    let mut items: Vec<EnumItem> = Vec::new();
    let mut next = 0i32;
    for statement in children {
        let Some(name) = statement.argument() else {
            continue;
        };
        let allowed = match crate::resolve::feature::evaluate_all(program, unit, statement) {
            Ok(value) => value,
            Err(diagnostic) => {
                program.diagnostics.push(diagnostic);
                continue;
            }
        };
        if !allowed {
            continue;
        }
        if let Some(existing) = items.iter().find(|item| item.name == name) {
            program.error_with_related(
                DiagCode::EnumNameDuplicate,
                unit,
                statement.span,
                format!("enum name `{name}` is already used"),
                existing.span,
            );
            return None;
        }
        let explicit = statement
            .child(Keyword::Value)
            .and_then(Statement::argument)
            .and_then(|text| text.parse::<i32>().ok());
        if inherited.is_empty() {
            let value = match explicit {
                Some(value) => value,
                None => next,
            };
            if items.iter().any(|item| item.value == value) {
                program.error(
                    DiagCode::EnumValueDuplicate,
                    unit,
                    statement.span,
                    format!("enum value {value} is already used"),
                );
                return None;
            }
            next = value.saturating_add(1);
            items.push(EnumItem {
                name: name.to_string(),
                value,
                span: statement.span,
            });
        } else {
            let Some(existing) = inherited.iter().find(|item| item.name == name) else {
                program.error(
                    DiagCode::InvalidArgument,
                    unit,
                    statement.span,
                    format!("enum `{name}` is not in the base enumeration"),
                );
                return None;
            };
            if let Some(explicit) = explicit
                && explicit != existing.value
            {
                program.error(
                    DiagCode::EnumValueDuplicate,
                    unit,
                    statement.span,
                    format!("enum `{name}` changes its inherited value"),
                );
                return None;
            }
            if items.iter().any(|item| item.value == existing.value) {
                program.error(
                    DiagCode::EnumValueDuplicate,
                    unit,
                    statement.span,
                    format!("enum value {} is repeated", existing.value),
                );
                return None;
            }
            items.push(existing.clone());
        }
        if items.len() > 4096 {
            program.error(
                DiagCode::LimitExceeded,
                unit,
                statement.span,
                "enumeration has more than 4096 items",
            );
            return None;
        }
    }
    base.enums = items;
    Some(())
}

fn apply_bits(
    program: &mut Program<'_>,
    unit: u16,
    base: &mut TypeDef,
    type_statement: &Statement,
) -> Option<()> {
    let children: Vec<&Statement> = type_statement.children_of(Keyword::Bit).collect();
    if children.is_empty() {
        return Some(());
    }
    let inherited = base.bits.clone();
    let mut items: Vec<BitItem> = Vec::new();
    let mut next = 0u32;
    for statement in children {
        let Some(name) = statement.argument() else {
            continue;
        };
        let allowed = match crate::resolve::feature::evaluate_all(program, unit, statement) {
            Ok(value) => value,
            Err(diagnostic) => {
                program.diagnostics.push(diagnostic);
                continue;
            }
        };
        if !allowed {
            continue;
        }
        if let Some(existing) = items.iter().find(|item| item.name == name) {
            program.error_with_related(
                DiagCode::BitNameDuplicate,
                unit,
                statement.span,
                format!("bit name `{name}` is already used"),
                existing.span,
            );
            return None;
        }
        let explicit = statement
            .child(Keyword::Position)
            .and_then(Statement::argument)
            .and_then(|text| text.parse::<u32>().ok());
        if inherited.is_empty() {
            let position = match explicit {
                Some(position) => position,
                None => next,
            };
            if items.iter().any(|item| item.position == position) {
                program.error(
                    DiagCode::BitPositionDuplicate,
                    unit,
                    statement.span,
                    format!("bit position {position} is already used"),
                );
                return None;
            }
            next = position.saturating_add(1);
            items.push(BitItem {
                name: name.to_string(),
                position,
                span: statement.span,
            });
        } else {
            let Some(existing) = inherited.iter().find(|item| item.name == name) else {
                program.error(
                    DiagCode::InvalidArgument,
                    unit,
                    statement.span,
                    format!("bit `{name}` is not in the base bits"),
                );
                return None;
            };
            if let Some(explicit) = explicit
                && explicit != existing.position
            {
                program.error(
                    DiagCode::BitPositionDuplicate,
                    unit,
                    statement.span,
                    format!("bit `{name}` changes its inherited position"),
                );
                return None;
            }
            if items.iter().any(|item| item.position == existing.position) {
                program.error(
                    DiagCode::BitPositionDuplicate,
                    unit,
                    statement.span,
                    format!("bit position {} is repeated", existing.position),
                );
                return None;
            }
            items.push(existing.clone());
        }
        if items.len() > 1024 {
            program.error(
                DiagCode::LimitExceeded,
                unit,
                statement.span,
                "bits has more than 1024 items",
            );
            return None;
        }
    }
    base.bits = items;
    Some(())
}

/// Parses a decimal64 value, used by the validator.
pub(crate) fn decimal_value(text: &str, digits: u8) -> Option<i128> {
    parse_decimal(text, digits)
}
