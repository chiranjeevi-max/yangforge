//! Subscription grammar and validation.
//!
//! A subscription is validated against the pinned schema generation before it
//! exists. `SAMPLE` requires an explicit 100 ms..3,600 s interval, `ON_CHANGE`
//! accepts a 1 s..3,600 s heartbeat, and a telemetry counter refuses
//! `ON_CHANGE` because the simulated counter changes only when sampled.

use crate::gnmi::path::{
    GnmiPath, MAX_SUBSCRIPTION_PATHS, ResolvedPath, parse_path, pointer_of, resolve,
};
use crate::gnmi::store::resolved_canonical;
use crate::gnmi::value::Rendered;
use crate::schema::Schema;
use crate::schema::node::{NodeKind, flags};
use std::collections::BTreeSet;
use std::fmt;

/// One subscription mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Emit when the value changes.
    OnChange,
    /// Emit on an interval.
    Sample,
    /// Let the simulator choose from the node kind.
    TargetDefined,
}

impl Mode {
    /// Parses the request spelling.
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "ON_CHANGE" | "on_change" => Some(Self::OnChange),
            "SAMPLE" | "sample" => Some(Self::Sample),
            "TARGET_DEFINED" | "target_defined" => Some(Self::TargetDefined),
            _ => None,
        }
    }

    /// Stable request spelling.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::OnChange => "ON_CHANGE",
            Self::Sample => "SAMPLE",
            Self::TargetDefined => "TARGET_DEFINED",
        }
    }
}

/// The encoding of a Get or Subscribe response.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Encoding {
    /// Standard gNMI JSON.
    Json,
    /// RFC 7951 JSON.
    JsonIetf,
}

impl Encoding {
    /// Parses the request spelling.
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "JSON" | "json" => Some(Self::Json),
            "JSON_IETF" | "json_ietf" => Some(Self::JsonIetf),
            _ => None,
        }
    }

    /// Stable request spelling.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Json => "JSON",
            Self::JsonIetf => "JSON_IETF",
        }
    }
}

/// One requested path and its mode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathSubscription {
    /// Path as written.
    pub path: GnmiPath,
    /// Requested mode.
    pub mode: Mode,
    /// Sample interval in milliseconds.
    pub sample_interval_ms: Option<u64>,
    /// Heartbeat interval in milliseconds.
    pub heartbeat_interval_ms: Option<u64>,
    /// Suppress an unchanged sample.
    pub suppress_redundant: bool,
    /// Skip the initial sync event.
    pub updates_only: bool,
}

/// A whole Subscribe request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubscribeRequest {
    /// Prefix applied to every path.
    pub prefix: Option<GnmiPath>,
    /// Paths and modes.
    pub subscriptions: Vec<PathSubscription>,
    /// Response encoding.
    pub encoding: Encoding,
}

/// A validated path and effective mode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedPath {
    /// The combined path.
    pub path: ResolvedPath,
    /// Canonical instance path.
    pub canonical: String,
    /// Effective mode after `TARGET_DEFINED` is resolved.
    pub mode: Mode,
    /// Effective interval for `SAMPLE`.
    pub sample_interval_ms: Option<u64>,
    /// Effective heartbeat for `ON_CHANGE`.
    pub heartbeat_interval_ms: Option<u64>,
    /// Suppress unchanged samples.
    pub suppress_redundant: bool,
    /// Skip the initial sync event.
    pub updates_only: bool,
    /// The node kind, when the path ends at a node.
    pub kind: Option<NodeKind>,
}

/// A validated Subscribe request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedRequest {
    /// Validated paths in request order.
    pub paths: Vec<ValidatedPath>,
    /// Response encoding.
    pub encoding: Encoding,
}

/// Why a Subscribe request was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubscribeError {
    /// Stable class.
    pub class: &'static str,
    /// Path as written.
    pub path: String,
    /// RFC 6901 pointer.
    pub pointer: String,
    /// Human-readable reason.
    pub message: String,
}

impl fmt::Display for SubscribeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "{}: {} at `{}` (pointer `{}`)",
            self.class, self.message, self.path, self.pointer
        )
    }
}

impl std::error::Error for SubscribeError {}

/// Validates a Subscribe request against a schema generation.
pub fn validate_request(
    schema: &Schema,
    request: &SubscribeRequest,
    counter_paths: &BTreeSet<String>,
) -> Result<ValidatedRequest, SubscribeError> {
    if request.subscriptions.is_empty() {
        return Err(SubscribeError {
            class: "subscription_empty",
            path: String::new(),
            pointer: String::new(),
            message: "Subscribe needs at least one path".to_string(),
        });
    }
    if request.subscriptions.len() > MAX_SUBSCRIPTION_PATHS {
        return Err(SubscribeError {
            class: "subscription_too_large",
            path: String::new(),
            pointer: String::new(),
            message: format!(
                "{} paths exceed the {MAX_SUBSCRIPTION_PATHS}-path limit",
                request.subscriptions.len()
            ),
        });
    }
    let mut validated = Vec::new();
    for subscription in &request.subscriptions {
        let mut combined =
            combine(request.prefix.as_ref(), &subscription.path).map_err(|message| {
                SubscribeError {
                    class: "path_invalid",
                    path: subscription.path.canonical(),
                    pointer: pointer_of(&subscription.path),
                    message,
                }
            })?;
        if combined.elems.last().is_some_and(|elem| elem.name == "*") {
            combined.elems.pop();
        }
        let pointer = pointer_of(&combined);
        let pointer_for_error = pointer.clone();
        let resolved = resolve(schema, &combined, true).map_err(|error| SubscribeError {
            class: error.class(),
            path: combined.canonical(),
            pointer: pointer_for_error,
            message: error.to_string(),
        })?;
        let canonical = resolved_canonical(schema, &resolved);
        let node = resolved.node();
        let kind = node.and_then(|id| schema.kind(id));
        let config =
            node.is_some_and(|id| schema.node(id).is_some_and(|node| node.has(flags::CONFIG)));
        let is_counter = counter_paths.contains(&canonical);
        let mode = match subscription.mode {
            Mode::TargetDefined => {
                if is_counter || !config {
                    Mode::Sample
                } else {
                    Mode::OnChange
                }
            }
            mode => mode,
        };
        if subscription.sample_interval_ms.is_some() && mode != Mode::Sample {
            return Err(SubscribeError {
                class: "sample_interval_not_allowed",
                path: combined.canonical(),
                pointer,
                message: "sample_interval is accepted only with SAMPLE".to_string(),
            });
        }
        if subscription.heartbeat_interval_ms.is_some() && mode != Mode::OnChange {
            return Err(SubscribeError {
                class: "heartbeat_not_allowed",
                path: combined.canonical(),
                pointer: pointer.clone(),
                message: "heartbeat_interval is accepted only with ON_CHANGE".to_string(),
            });
        }
        if subscription.suppress_redundant && mode != Mode::Sample {
            return Err(SubscribeError {
                class: "suppress_redundant_not_allowed",
                path: combined.canonical(),
                pointer: pointer.clone(),
                message: "suppress_redundant is accepted only with SAMPLE".to_string(),
            });
        }
        let sample_interval_ms = match mode {
            Mode::Sample => {
                let interval = if subscription.mode == Mode::TargetDefined {
                    1_000
                } else {
                    subscription
                        .sample_interval_ms
                        .ok_or_else(|| SubscribeError {
                            class: "sample_interval_required",
                            path: combined.canonical(),
                            pointer: pointer.clone(),
                            message: "SAMPLE needs an explicit sample_interval".to_string(),
                        })?
                };
                if !(100..=3_600_000).contains(&interval) {
                    return Err(SubscribeError {
                        class: "sample_interval_range",
                        path: combined.canonical(),
                        pointer: pointer.clone(),
                        message: format!("{interval} ms is outside 100..3600000"),
                    });
                }
                Some(interval)
            }
            _ => None,
        };
        let heartbeat_interval_ms = match subscription.heartbeat_interval_ms {
            Some(interval) if !(1_000..=3_600_000).contains(&interval) => {
                return Err(SubscribeError {
                    class: "heartbeat_range",
                    path: combined.canonical(),
                    pointer: pointer.clone(),
                    message: format!("{interval} ms is outside 1000..3600000"),
                });
            }
            Some(interval) => Some(interval),
            None => None,
        };
        if mode == Mode::OnChange && is_counter {
            return Err(SubscribeError {
                class: "on_change_unsupported",
                path: canonical,
                pointer,
                message: "a simulated counter changes only when sampled".to_string(),
            });
        }
        validated.push(ValidatedPath {
            path: resolved,
            canonical,
            mode,
            sample_interval_ms,
            heartbeat_interval_ms,
            suppress_redundant: subscription.suppress_redundant,
            updates_only: subscription.updates_only,
            kind,
        });
    }
    Ok(ValidatedRequest {
        paths: validated,
        encoding: request.encoding,
    })
}

fn combine(prefix: Option<&GnmiPath>, path: &GnmiPath) -> Result<GnmiPath, String> {
    let origin = match (
        prefix.and_then(|prefix| prefix.origin.as_ref()),
        &path.origin,
    ) {
        (Some(left), Some(right)) if left != right => {
            return Err(format!(
                "prefix origin `{left}` and path origin `{right}` differ"
            ));
        }
        (Some(left), _) => Some(left.clone()),
        (None, Some(right)) => Some(right.clone()),
        (None, None) => None,
    };
    let mut elems = prefix
        .map(|prefix| prefix.elems.clone())
        .unwrap_or_default();
    elems.extend(path.elems.iter().cloned());
    Ok(GnmiPath { origin, elems })
}

/// A rendered subscription value retains the schema shape even for singleton lists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EventValue {
    /// One leaf.
    Scalar(Rendered),
    /// A leaf-list in data order.
    List(Vec<Rendered>),
}

impl super::store::Update {
    /// Moves a Get result into a subscription without dropping the leaf-list marker.
    pub fn into_event_value(self) -> (String, Option<EventValue>) {
        let value = if self.is_list {
            Some(EventValue::List(self.values))
        } else {
            self.values.into_iter().next().map(EventValue::Scalar)
        };
        (self.path, value)
    }
}

impl EventValue {
    pub(super) fn heap_bytes(&self) -> usize {
        let string_bytes = |value: &Rendered| match value {
            Rendered::String(text) => text.len(),
            _ => 0,
        };
        match self {
            Self::Scalar(value) => string_bytes(value),
            Self::List(items) => {
                size_of_val(items.as_slice()) + items.iter().map(string_bytes).sum::<usize>()
            }
        }
    }

    /// A compact estimate of the encoded value size.
    pub fn byte_len(&self) -> usize {
        let values = match self {
            Self::Scalar(one) => std::slice::from_ref(one),
            Self::List(items) => items.as_slice(),
        };
        values
            .iter()
            .map(|item| match item {
                Rendered::String(text) => text.len(),
                _ => item.display().len(),
            })
            .sum()
    }
}

/// One SSE event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    /// Monotonic sequence in the subscription.
    pub seq: u64,
    /// Subscription id.
    pub subscription: String,
    /// Canonical instance path.
    pub path: String,
    /// `sync`, `update`, or `delete`.
    pub op: &'static str,
    /// Current value, when one exists.
    pub value: Option<EventValue>,
    /// Previous value, when the event reports a change.
    pub previous: Option<EventValue>,
    /// Simulated timestamp in nanoseconds.
    pub ts_ns: u64,
    /// Effective mode spelling.
    pub mode: &'static str,
    /// Why the event was emitted.
    pub reason: &'static str,
}

impl Event {
    /// A compact estimate of the encoded value size.
    pub fn value_bytes(&self) -> usize {
        self.path
            .len()
            .saturating_add(self.value.as_ref().map_or(0, EventValue::byte_len))
            .saturating_add(self.previous.as_ref().map_or(0, EventValue::byte_len))
    }
}

/// Parses a gNMI path or reports a typed error.
pub fn parse_subscription_path(text: &str) -> Result<GnmiPath, SubscribeError> {
    parse_path(text).map_err(|error| SubscribeError {
        class: error.class,
        path: text.to_string(),
        pointer: String::new(),
        message: error.to_string(),
    })
}
