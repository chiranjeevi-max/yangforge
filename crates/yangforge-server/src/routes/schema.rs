//! Schema endpoints: summary, compile, paged tree, node details, search.

use crate::error::ApiError;
use crate::json_body::JsonBody;
use crate::state::AppState;
use axum::Json;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;
use yangforge_core::gnmi::{UnresolvedPaths, parse_path};
use yangforge_core::schema::node::NodeKind;
use yangforge_core::{LoadUnit, TypeError};

/// `GET /api/schema`.
pub async fn summary(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let generation = state.generation();
    let schema = &generation.compiled.schema;
    if headers
        .get(header::IF_NONE_MATCH)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| {
            value
                .split(',')
                .any(|candidate| candidate.trim() == generation.etag || candidate.trim() == "*")
        })
    {
        let mut response = StatusCode::NOT_MODIFIED.into_response();
        if let Ok(value) = header::HeaderValue::from_str(&generation.etag) {
            response.headers_mut().insert(header::ETAG, value);
        }
        return response;
    }
    let modules: Vec<Value> = schema
        .modules
        .iter()
        .map(|module| {
            json!({
                "name": module.name,
                "namespace": module.namespace,
                "prefix": module.prefix,
                "revision": module.revision,
                "provenance": state.inner.module_manifest.get(&module.name),
            })
        })
        .collect();
    let excluded: Vec<Value> = schema
        .excluded
        .iter()
        .map(|path| {
            json!({
                "path": path.path,
                "expression": path.expression,
                "line": path.span.line,
                "column": path.span.column,
            })
        })
        .collect();
    let deviations: Vec<Value> = schema
        .deviations
        .iter()
        .map(|deviation| {
            json!({
                "module": schema.modules.get(usize::from(deviation.module)).map(|module| module.name.clone()),
                "target": deviation.target,
                "applied": deviation.applied,
                "line": deviation.span.line,
                "column": deviation.span.column,
            })
        })
        .collect();
    let mut response = (
        StatusCode::OK,
        Json(json!({
            "schema_id": generation.id,
            "digest": format!("{:016x}", generation.digest),
            "etag": generation.etag,
            "modules": modules,
            "module_count": schema.modules.len(),
            "node_count": schema.nodes.len(),
            "type_count": schema.types.len(),
            "key_count": schema.keys.len(),
            "features": schema.features.iter().map(|feature| {
                let module = schema.modules.get(usize::from(feature.module));
                format!("{}:{}", module.map_or("", |module| module.name.as_str()), feature.name)
            }).collect::<Vec<_>>(),
            "enabled_features": generation.features.iter().cloned().collect::<Vec<_>>(),
            "excluded": excluded,
            "deviations": deviations,
            "unverifiable": schema.unverifiable.iter().map(|item| json!({
                "node": schema.name(item.node).unwrap_or(""),
                "path": schema.display_path(item.node),
                "reason": item.reason,
                "line": item.span.line,
                "column": item.span.column,
            })).collect::<Vec<_>>(),
            "diagnostics": generation.compiled.diagnostics.iter().map(|diagnostic| json!({
                "code": diagnostic.code.as_str(),
                "severity": diagnostic.severity.as_str(),
                "message": diagnostic.message,
                "module": diagnostic.source,
                "line": diagnostic.span.line,
                "column": diagnostic.span.column,
            })).collect::<Vec<_>>(),
            "transport": "sse-sim",
        })),
    )
        .into_response();
    if let Ok(value) = header::HeaderValue::from_str(&generation.etag) {
        response.headers_mut().insert(header::ETAG, value);
    }
    response
}

/// `POST /api/schema/replace` and the original `POST /api/schema/compile`.
pub async fn compile(
    State(state): State<AppState>,
    body: JsonBody,
) -> Result<Json<Value>, ApiError> {
    compile_inner(state, body.0).await.map(Json)
}

async fn compile_inner(state: AppState, body: Value) -> Result<Value, ApiError> {
    let unresolved = match body.get("discard_unresolved") {
        None | Some(Value::Bool(false)) => UnresolvedPaths::Reject,
        Some(Value::Bool(true)) => UnresolvedPaths::Discard,
        Some(_) => return Err(ApiError::invalid("`discard_unresolved` must be a boolean")),
    };
    let mut features: BTreeSet<String> = BTreeSet::new();
    if let Some(array) = body.get("features").and_then(Value::as_array) {
        for item in array {
            let Some(text) = item.as_str() else {
                return Err(ApiError::invalid("`features` must contain strings"));
            };
            features.insert(text.to_string());
        }
    }
    let modules = body.get("modules").and_then(Value::as_array);
    let mut units: Vec<LoadUnit> = Vec::new();
    if let Some(modules) = modules {
        for (index, module) in modules.iter().enumerate() {
            let map = module
                .as_object()
                .ok_or_else(|| ApiError::invalid(format!("module {index} must be an object")))?;
            let name = map.get("name").and_then(Value::as_str).map(str::to_string);
            let source = map.get("source").and_then(Value::as_str);
            let path = map.get("path").and_then(Value::as_str);
            if source.is_some() && path.is_some() {
                return Err(ApiError::invalid(format!(
                    "module {index} supplies both `source` and `path`"
                )));
            }
            match (source, path) {
                (Some(source), None) => {
                    if source.len() > 1024 * 1024 {
                        return Err(ApiError::limit(format!(
                            "module {index} exceeds the 1 MiB inline limit"
                        )));
                    }
                    let name = name.ok_or_else(|| {
                        ApiError::invalid(format!("inline module {index} needs a `name`"))
                    })?;
                    units.push(LoadUnit {
                        filename: name,
                        text: source.to_string(),
                    });
                }
                (None, Some(path)) => {
                    let state = state.clone();
                    let path = path.to_string();
                    let read = tokio::task::spawn_blocking(move || {
                        let resolved = state.resolve_allowed_path(&path)?;
                        let name = resolved
                            .file_name()
                            .and_then(|name| name.to_str())
                            .unwrap_or("module.yang")
                            .to_string();
                        let text = std::fs::read_to_string(&resolved).map_err(|error| {
                            ApiError::not_found(format!(
                                "module `{path}` could not be read: {error}"
                            ))
                        })?;
                        Ok::<LoadUnit, ApiError>(LoadUnit {
                            filename: name,
                            text,
                        })
                    })
                    .await
                    .map_err(|error| {
                        ApiError::internal(format!("module read failed: {error}"))
                    })??;
                    units.push(read);
                }
                (None, None) => {
                    return Err(ApiError::invalid(format!(
                        "module {index} supplies neither `source` nor `path`"
                    )));
                }
                (Some(_), Some(_)) => {
                    return Err(ApiError::invalid(format!(
                        "module {index} supplies both `source` and `path`"
                    )));
                }
            }
        }
    } else if body.get("modules").is_some_and(|value| !value.is_null()) {
        return Err(ApiError::invalid("`modules` must be an array"));
    }
    if units.is_empty() {
        units = (*state.generation().units).clone();
    }
    if units.len() > yangforge_core::MAX_MODULES_PER_LOAD {
        return Err(ApiError::limit(format!(
            "{} modules exceed the {}-module limit",
            units.len(),
            yangforge_core::MAX_MODULES_PER_LOAD
        )));
    }
    let mut total_bytes = 0usize;
    for unit in &units {
        if unit.text.len() > yangforge_core::MAX_MODULE_BYTES {
            return Err(ApiError::limit(format!(
                "module `{}` exceeds the {}-byte limit",
                unit.filename,
                yangforge_core::MAX_MODULE_BYTES
            )));
        }
        total_bytes = total_bytes.saturating_add(unit.text.len());
    }
    if total_bytes > yangforge_core::MAX_LOAD_BYTES {
        return Err(ApiError::limit(format!(
            "{total_bytes} source bytes exceed the {}-byte limit",
            yangforge_core::MAX_LOAD_BYTES
        )));
    }
    let permit = state.acquire_compile()?;
    let state_for_task = state.clone();
    let task = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        state_for_task.compile_generation(units, features)
    });
    let generation = match tokio::time::timeout(Duration::from_secs(15), task).await {
        Ok(Ok(Ok(generation))) => generation,
        Ok(Ok(Err(error))) => return Err(error),
        Ok(Err(error)) => {
            return Err(ApiError::internal(format!("compile task failed: {error}")));
        }
        Err(_) => {
            return Err(ApiError::busy(
                "the compile exceeded its 15 s budget; the task still holds its permit",
            ));
        }
    };
    let schema = &generation.compiled.schema;
    state
        .install_generation(generation.clone(), unresolved)
        .await?;
    Ok(json!({
        "schema_id": generation.id,
        "generation": generation.id,
        "etag": generation.etag,
        "digest": format!("{:016x}", generation.digest),
        "modules": schema.modules.iter().map(|module| json!({
            "name": module.name,
            "namespace": module.namespace,
            "prefix": module.prefix,
            "revision": module.revision,
        })).collect::<Vec<_>>(),
        "counts": {
            "nodes": schema.nodes.len(),
            "types": schema.types.len(),
            "modules": schema.modules.len(),
        },
        "diagnostics": schema_diagnostics(&generation),
        "transport": "sse-sim",
    }))
}

fn schema_diagnostics(generation: &crate::state::Generation) -> Vec<Value> {
    generation
        .compiled
        .diagnostics
        .iter()
        .map(|diagnostic| {
            json!({
                "code": diagnostic.code.as_str(),
                "severity": diagnostic.severity.as_str(),
                "message": diagnostic.message,
                "module": diagnostic.source,
                "line": diagnostic.span.line,
                "column": diagnostic.span.column,
                "offset": diagnostic.span.offset,
                "end_offset": diagnostic.span.end_offset,
            })
        })
        .collect()
}

/// `GET /api/schema/tree`.
pub async fn tree(
    State(state): State<AppState>,
    Query(query): Query<BTreeMap<String, String>>,
) -> Result<Json<Value>, ApiError> {
    tree_inner(state, query).map(Json)
}

fn tree_inner(state: AppState, query: BTreeMap<String, String>) -> Result<Value, ApiError> {
    let generation = state.generation();
    let schema = &generation.compiled.schema;
    let module_filter = query.get("module").cloned();
    let offset = query_usize(&query, "offset", 0)?;
    let limit = query_usize(&query, "limit", 100)?.min(500);
    let parent = match query.get("parent") {
        Some(path) if !path.is_empty() && path != "/" => Some(
            schema
                .find_display(path)
                .map_err(|_| ApiError::not_found(format!("parent `{path}` does not resolve")))?,
        ),
        _ => None,
    };
    let ids: Vec<u32> = match parent {
        Some(parent) => schema.children(parent).collect(),
        None => schema.roots.clone(),
    };
    let filtered: Vec<u32> = ids
        .into_iter()
        .filter(|id| {
            module_filter.as_ref().is_none_or(|name| {
                schema
                    .module(*id)
                    .is_some_and(|module| module.name == *name)
            })
        })
        .collect();
    let total = filtered.len();
    let rows: Vec<Value> = filtered
        .iter()
        .skip(offset)
        .take(limit)
        .filter_map(|id| node_row(schema, *id))
        .collect();
    Ok(json!({
        "schema_id": generation.id,
        "parent": parent.map(|id| schema.display_path(id)).unwrap_or_else(|| "/".to_string()),
        "offset": offset,
        "limit": limit,
        "total": total,
        "truncated": offset.saturating_add(limit) < total,
        "nodes": rows,
        "transport": "sse-sim",
    }))
}

fn node_row(schema: &yangforge_core::Schema, id: u32) -> Option<Value> {
    let node = schema.node(id)?;
    let kind = node.kind()?;
    let keys: Vec<String> = schema
        .key_ids(id)
        .into_iter()
        .filter_map(|key| schema.name(key).map(str::to_string))
        .collect();
    Some(json!({
        "path": schema.display_path(id),
        "gnmi_path": schema.gnmi_path(id),
        "name": schema.name(id),
        "module": schema.module(id).map(|module| module.name.clone()),
        "kind": kind.as_str(),
        "config": node.has(yangforge_core::schema::node::flags::CONFIG),
        "type": schema.type_of(id).map(|type_def| type_def.name.clone()),
        "keys": keys,
        "mandatory": node.has(yangforge_core::schema::node::flags::MANDATORY),
        "children": schema.children(id).count(),
        "line": node.line,
        "column": node.column,
    }))
}

/// `GET /api/schema/node`.
pub async fn node(
    State(state): State<AppState>,
    Query(query): Query<BTreeMap<String, String>>,
) -> Result<Json<Value>, ApiError> {
    node_inner(state, query).map(Json)
}

fn node_inner(state: AppState, query: BTreeMap<String, String>) -> Result<Value, ApiError> {
    let path = query
        .get("path")
        .ok_or_else(|| ApiError::invalid("`path` is required"))?;
    let generation = state.generation();
    let schema = &generation.compiled.schema;
    let id = if let Ok(id) = schema.find_display(path) {
        id
    } else if let Ok(parsed) = parse_path(path)
        && let Ok(resolved) = yangforge_core::gnmi::resolve(schema, &parsed, true)
        && let Some(id) = resolved.node()
    {
        id
    } else {
        return Err(ApiError::not_found(format!(
            "path `{path}` does not resolve"
        )));
    };
    let node = schema
        .node(id)
        .ok_or_else(|| ApiError::not_found("node is absent"))?;
    let keys: Vec<String> = schema
        .key_ids(id)
        .into_iter()
        .filter_map(|key| schema.name(key).map(str::to_string))
        .collect();
    // A terminal list can be watched as a prefix. Ancestor lists need concrete keys.
    let mut required_keys = Vec::new();
    for (step, node) in schema.data_path(id).into_iter().enumerate() {
        if node == id {
            break;
        }
        for key in schema.key_ids(node) {
            if let Some(name) = schema.name(key) {
                let allow_empty = schema.type_of(key).is_none_or(|ty| {
                    matches!(
                        ty.parse("", &schema.types),
                        Ok(_) | Err(TypeError::Unsupported { .. })
                    )
                });
                required_keys.push(json!({"step": step, "name": name, "allow_empty": allow_empty}));
            }
        }
    }
    let type_value = schema
        .type_of(id)
        .map(|type_def| type_json(type_def, &schema.types));
    let constraints: Vec<Value> = schema
        .constraints
        .get(&id)
        .map(|items| {
            items
                .iter()
                .map(|constraint| {
                    json!({
                        "kind": match constraint.kind {
                            yangforge_core::schema::ConstraintKind::Must => "must",
                            yangforge_core::schema::ConstraintKind::When => "when",
                        },
                        "expression": constraint.expression,
                        "support": match constraint.support {
                            yangforge_core::schema::xpath::XPathSupport::Supported => json!({"supported": true}),
                            yangforge_core::schema::xpath::XPathSupport::Unsupported(ref error) => json!({
                                "supported": false,
                                "reason": error.reason,
                                "offset": error.offset,
                            }),
                        },
                        "line": constraint.span.line,
                        "column": constraint.span.column,
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    Ok(json!({
        "schema_id": generation.id,
        "path": schema.display_path(id),
        "gnmi_path": schema.gnmi_path(id),
        "identity": schema.identity_path(id),
        "required_keys": required_keys,
        "name": schema.name(id),
        "kind": schema.kind(id).map(NodeKind::as_str),
        "module": schema.module(id).map(|module| module.name.clone()),
        "namespace": schema.module(id).map(|module| module.namespace.clone()),
        "revision": schema.module(id).and_then(|module| module.revision.clone()),
        "config": node.has(yangforge_core::schema::node::flags::CONFIG),
        "mandatory": node.has(yangforge_core::schema::node::flags::MANDATORY),
        "presence": node.has(yangforge_core::schema::node::flags::PRESENCE),
        "key": node.has(yangforge_core::schema::node::flags::KEY),
        "keys": keys,
        "type": type_value,
        "defaults": schema.defaults.get(&id),
        "constraints": constraints,
        "unverifiable": schema.unverifiable.iter()
            .find(|item| item.node == id)
            .map(|item| json!({"reason": item.reason, "line": item.span.line, "column": item.span.column})),
        "children": schema.children(id).count(),
        "line": node.line,
        "column": node.column,
        "transport": "sse-sim",
    }))
}

fn type_json(
    type_def: &yangforge_core::schema::types::TypeDef,
    types: &[yangforge_core::schema::types::TypeDef],
) -> Value {
    json!({
        "name": type_def.name,
        "base": type_def.base.as_str(),
        "fraction_digits": type_def.fraction_digits,
        "ranges": type_def.numeric_intervals().iter().map(|interval| json!({
            "min": interval.min,
            "max": interval.max,
        })).collect::<Vec<_>>(),
        "lengths": type_def.length_intervals().iter().map(|interval| json!({
            "min": interval.min,
            "max": interval.max,
        })).collect::<Vec<_>>(),
        "patterns": type_def.patterns.iter().map(|pattern| json!({
            "expression": pattern.source,
            "invert": pattern.invert,
            "supported": pattern.nfa.is_some(),
        })).collect::<Vec<_>>(),
        "enums": type_def.enums.iter().map(|item| json!({
            "name": item.name,
            "value": item.value,
        })).collect::<Vec<_>>(),
        "bits": type_def.bits.iter().map(|item| json!({
            "name": item.name,
            "position": item.position,
        })).collect::<Vec<_>>(),
        "leafref": type_def.leafref_path,
        "require_instance": type_def.require_instance,
        "union_members": type_def.members.iter().filter_map(|member| {
            types
                .get(usize::try_from(*member).unwrap_or(usize::MAX))
                .map(|member_type| member_type.name.clone())
        }).collect::<Vec<_>>(),
        "unsupported": type_def.unsupported.iter().map(|item| item.reason.clone()).collect::<Vec<_>>(),
    })
}

/// `GET /api/schema/search`.
pub async fn search(
    State(state): State<AppState>,
    Query(query): Query<BTreeMap<String, String>>,
) -> Result<Json<Value>, ApiError> {
    search_inner(state, query).map(Json)
}

fn search_inner(state: AppState, query: BTreeMap<String, String>) -> Result<Value, ApiError> {
    let text = query.get("q").cloned().unwrap_or_default();
    let limit = query_usize(&query, "limit", 20)?.min(50);
    if text.trim().is_empty() {
        return Err(ApiError::invalid("`q` is required"));
    }
    let generation = state.generation();
    let schema = &generation.compiled.schema;
    let needle = text.to_ascii_lowercase();
    let mut scored: Vec<(u8, usize, u32)> = Vec::new();
    let mut path = String::new();
    let mut lower = String::new();
    for root in &schema.roots {
        search_walk(
            schema,
            *root,
            &text,
            &needle,
            &mut path,
            &mut lower,
            &mut scored,
        );
    }
    scored.sort_by(|left, right| {
        left.0
            .cmp(&right.0)
            .then_with(|| left.1.cmp(&right.1))
            .then_with(|| left.2.cmp(&right.2))
    });
    let total = scored.len();
    let items: Vec<Value> = scored
        .iter()
        .take(limit)
        .filter_map(|(_, _, id)| node_row(schema, *id))
        .collect();
    Ok(json!({
        "schema_id": generation.id,
        "q": text,
        "total": total,
        "limit": limit,
        "items": items,
        "transport": "sse-sim",
    }))
}

fn search_walk(
    schema: &yangforge_core::Schema,
    id: u32,
    text: &str,
    needle: &str,
    path: &mut String,
    lower: &mut String,
    scored: &mut Vec<(u8, usize, u32)>,
) {
    let Some(node) = schema.node(id) else {
        return;
    };
    let name = schema.name(id).unwrap_or("");
    let module = schema.module(id);
    let parent_module = if node.parent == yangforge_core::NO_NODE {
        None
    } else {
        schema.module(node.parent)
    };
    let segment = match module {
        Some(module)
            if parent_module.is_none()
                || parent_module.is_some_and(|parent| parent.name != module.name) =>
        {
            format!("{}:{name}", module.prefix)
        }
        _ => name.to_string(),
    };
    let path_start = path.len();
    let lower_start = lower.len();
    path.push('/');
    path.push_str(&segment);
    lower.push('/');
    for character in segment.chars() {
        lower.push(character.to_ascii_lowercase());
    }
    if node.kind().is_some_and(NodeKind::is_data) {
        let score = if name.eq_ignore_ascii_case(text) {
            Some(0)
        } else if starts_with_ignore_case(name, needle) {
            Some(1)
        } else if lower.contains(needle) {
            Some(2)
        } else if is_subsequence(needle, lower) {
            Some(3)
        } else {
            None
        };
        if let Some(score) = score {
            scored.push((score, path.len(), id));
        }
    }
    for child in schema.children(id) {
        search_walk(schema, child, text, needle, path, lower, scored);
    }
    path.truncate(path_start);
    lower.truncate(lower_start);
}

fn starts_with_ignore_case(text: &str, needle: &str) -> bool {
    text.get(..needle.len())
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(needle))
}

fn is_subsequence(needle: &str, haystack: &str) -> bool {
    let mut chars = haystack.chars();
    for target in needle.chars() {
        if !chars.any(|candidate| candidate == target) {
            return false;
        }
    }
    true
}

fn query_usize(
    query: &BTreeMap<String, String>,
    name: &str,
    default: usize,
) -> Result<usize, ApiError> {
    match query.get(name) {
        None => Ok(default),
        Some(text) => text
            .parse::<usize>()
            .map_err(|_| ApiError::invalid(format!("`{name}` must be a non-negative integer"))),
    }
}
