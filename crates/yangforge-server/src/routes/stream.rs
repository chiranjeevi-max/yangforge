//! Subscriptions, SSE streams, typed closes, and clock-driven sample events.

use crate::error::ApiError;
use crate::json_body::JsonBody;
use crate::state::{
    AppState, Generation, LiveSnapshot, STREAM_EVENTS_PER_SECOND, StreamClose, Subscription,
};
use axum::Json;
use axum::extract::{Path as RoutePath, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::sse::{Event as SseEvent, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use futures_util::stream::unfold;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::convert::Infallible;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use yangforge_core::gnmi::store::subscription_updates;
use yangforge_core::gnmi::stream::{PathEvent, PathStream, Trigger};
use yangforge_core::gnmi::{
    Change, Encoding, Event, EventValue, GnmiPath, Mode, PathSubscription, Rendered,
    SubscribeRequest, Telemetry, ValidatedPath, parse_path, validate_request,
};

/// The per-subscription ring.
const RING: usize = 1_024;
/// The per-subscription channel.
const CHANNEL: usize = 1_024;
/// The per-subscription event limit.
const EVENT_LIMIT: u64 = 1_000_000;
/// The maximum value bytes for one subscription path.
const VALUE_LIMIT: usize = 8 * 1024;
/// Independent of the delivery ring: updates-only paths still retain a baseline.
const HISTORY_LIMIT: usize = VALUE_LIMIT * yangforge_core::gnmi::MAX_SUBSCRIPTION_PATHS;
/// Ten hours of 10 ms ticks, the lifetime pinned in the subscribe response.
const EXPIRY_TICKS: u64 = 3_600_000;

/// `POST /api/gnmi/subscribe`.
pub async fn subscribe(
    State(state): State<AppState>,
    body: JsonBody,
) -> Result<Json<Value>, ApiError> {
    subscribe_inner(state, body.0).map(Json)
}

fn subscribe_inner(state: AppState, body: Value) -> Result<Value, ApiError> {
    let prefix = match body.get("prefix").and_then(Value::as_str) {
        Some(text) if !text.is_empty() => Some(parse_one(text)?),
        _ => None,
    };
    let Some(items) = body.get("subscription").and_then(Value::as_array) else {
        return Err(ApiError::invalid(
            "`subscription` must be an array of path subscriptions",
        ));
    };
    let mut subscriptions = Vec::new();
    for (index, item) in items.iter().enumerate() {
        let Some(path) = item.get("path").and_then(Value::as_str) else {
            return Err(ApiError::invalid(format!(
                "subscription {index} needs a string `path`"
            )));
        };
        let mode = item
            .get("mode")
            .and_then(Value::as_str)
            .and_then(Mode::parse)
            .ok_or_else(|| {
                ApiError::invalid(format!(
                    "subscription {index} needs mode ON_CHANGE, SAMPLE, or TARGET_DEFINED"
                ))
            })?;
        subscriptions.push(PathSubscription {
            path: parse_one(path)?,
            mode,
            sample_interval_ms: item
                .get("sample_interval")
                .map(parse_interval)
                .transpose()?,
            heartbeat_interval_ms: item
                .get("heartbeat_interval")
                .map(parse_interval)
                .transpose()?,
            suppress_redundant: item
                .get("suppress_redundant")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            updates_only: item
                .get("updates_only")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        });
    }
    let encoding = match body.get("encoding").and_then(Value::as_str) {
        None => Encoding::Json,
        Some(text) => Encoding::parse(text)
            .ok_or_else(|| ApiError::invalid(format!("unknown encoding `{text}`")))?,
    };
    let request = SubscribeRequest {
        prefix,
        subscriptions,
        encoding,
    };
    let snapshot = state.snapshot();
    let counters: BTreeSet<String> = state.inner.telemetry.keys().cloned().collect();
    let validated = validate_request(&snapshot.generation.compiled.schema, &request, &counters)
        .map_err(|error| {
            ApiError::invalid(error.message).with_details(json!({
                "class": error.class,
                "path": error.path,
                "pointer": error.pointer,
            }))
        })?;
    let now = state.now_ns();
    let id = state.resource_id('S');
    let (notify, _) = tokio::sync::broadcast::channel(16);
    let mut subscription = Subscription {
        id: id.clone(),
        generation: Arc::clone(&snapshot.generation),
        paths: Vec::with_capacity(validated.paths.len()),
        history_bytes: 0,
        seq: 0,
        total_events: 0,
        ring: VecDeque::new(),
        history_start_seq: 1,
        channel: VecDeque::new(),
        dropped: 0,
        closed: None,
        reader: AtomicBool::new(false),
        expiry_tick: state.tick().saturating_add(EXPIRY_TICKS),
        notify,
    };
    let mode_list: Vec<Value> = validated
        .paths
        .iter()
        .map(|path| {
            json!({
                "path": path.canonical,
                "mode": path.mode.as_str(),
                "sample_interval_ms": path.sample_interval_ms,
                "heartbeat_interval_ms": path.heartbeat_interval_ms,
                "kind": path.kind.map(|kind| kind.as_str()),
            })
        })
        .collect();
    for path in validated.paths {
        let values = current_events(
            &snapshot.generation,
            &snapshot,
            &state.inner.telemetry,
            now,
            &path,
        )
        .map_err(|close| ApiError::invalid(close.message).with_details(close.detail))?;
        let bytes: usize = values
            .iter()
            .filter_map(|(_, value)| value.as_ref())
            .map(EventValue::byte_len)
            .sum();
        if bytes > VALUE_LIMIT {
            return Err(ApiError::limit(format!(
                "subscription_too_large: {bytes} bytes exceed the {VALUE_LIMIT}-byte limit"
            ))
            .with_details(json!({
                "class": "subscription_too_large",
                "path": path.canonical,
                "bytes": bytes,
                "limit": VALUE_LIMIT,
            })));
        }
        let mut stream = PathStream::new(path, now);
        let mode = stream.path.mode;
        let events = subscription
            .observe(&mut stream, Trigger::Sync, now, values)
            .map_err(|close| ApiError::limit(close.message).with_details(close.detail))?;
        for event in events {
            if !push_event(&mut subscription, event, mode, Trigger::Sync, now) {
                break;
            }
        }
        if subscription.closed.is_some() {
            break;
        }
        subscription.paths.push(stream);
    }
    let history_start_seq = subscription.history_start_seq;
    let first_seq = subscription.seq;
    let expiry_tick = subscription.expiry_tick;
    let arc = Arc::new(std::sync::Mutex::new(subscription));
    {
        let mut map = lock_subscriptions(&state);
        // The cap is checked after expired and closed subscriptions release
        // their slots, and the check and insert share one lock scope so a
        // concurrent burst cannot exceed the cap.
        reap_subscriptions(&mut map, state.tick(), true);
        if map.len() >= 64 {
            return Err(
                ApiError::limit("subscription_limit: 64 subscriptions already exist")
                    .with_details(json!({"class": "subscription_limit", "limit": 64})),
            );
        }
        map.insert(id.clone(), arc);
    }
    Ok(json!({
        "transport": "sse-sim",
        "subscription": id,
        "schema_id": snapshot.generation.id,
        "encoding": validated.encoding.as_str(),
        "paths": mode_list,
        "first_seq": first_seq,
        "history_start_seq": history_start_seq,
        "expiry_tick": expiry_tick,
        "transport_note": "gNMI-shaped JSON over Server-Sent Events",
    }))
}

/// The subscription map, behind one lock so the cap check, reaping, and insert
/// are atomic.
type SubscriptionMap = BTreeMap<String, Arc<std::sync::Mutex<Subscription>>>;

fn lock_subscriptions(state: &AppState) -> std::sync::MutexGuard<'_, SubscriptionMap> {
    match state.inner.subscriptions.lock() {
        Ok(map) => map,
        Err(poisoned) => poisoned.into_inner(),
    }
}

fn lock_subscription(
    subscription: &Arc<std::sync::Mutex<Subscription>>,
) -> std::sync::MutexGuard<'_, Subscription> {
    match subscription.lock() {
        Ok(sub) => sub,
        Err(poisoned) => poisoned.into_inner(),
    }
}

/// Ends one subscription, waking its reader so the typed close is delivered.
fn close_subscription(
    subscription: &mut Subscription,
    code: &'static str,
    message: String,
    detail: Value,
) {
    if subscription.closed.is_some() {
        return;
    }
    subscription.paths.clear();
    subscription.history_bytes = 0;
    subscription.closed = Some(StreamClose {
        code,
        message,
        detail,
    });
    let _ = subscription.notify.send(());
}

/// Expires subscriptions past their pinned expiry tick.
///
/// With `remove_closed` the map releases every ended or expired subscription
/// so its slot can be reused; a reader that already holds the `Arc` can still
/// deliver the close.
fn reap_subscriptions(map: &mut SubscriptionMap, tick: u64, remove_closed: bool) {
    let mut reap = Vec::new();
    for (id, subscription) in map.iter() {
        let mut sub = lock_subscription(subscription);
        if sub.closed.is_none() && tick >= sub.expiry_tick {
            let expiry = sub.expiry_tick;
            close_subscription(
                &mut sub,
                "stream_expired",
                "the subscription reached its expiry tick".to_string(),
                json!({"expiry_tick": expiry, "tick": tick}),
            );
        }
        if remove_closed && sub.closed.is_some() {
            reap.push(id.clone());
        }
    }
    for id in reap {
        map.remove(&id);
    }
}

fn parse_one(text: &str) -> Result<GnmiPath, ApiError> {
    parse_path(text).map_err(|error| {
        ApiError::invalid(error.to_string()).with_details(json!({
            "class": error.class,
            "offset": error.offset,
        }))
    })
}

fn parse_interval(value: &Value) -> Result<u64, ApiError> {
    if let Some(number) = value.as_u64() {
        return Ok(number);
    }
    let Some(text) = value.as_str() else {
        return Err(ApiError::invalid(
            "an interval must be a millisecond number or a duration string",
        ));
    };
    let text = text.trim();
    let (digits, multiplier) = if let Some(rest) = text.strip_suffix("ms") {
        (rest, 1u64)
    } else if let Some(rest) = text.strip_suffix('s') {
        (rest, 1_000)
    } else if let Some(rest) = text.strip_suffix('m') {
        (rest, 60_000)
    } else {
        (text, 1)
    };
    let value: u64 = digits
        .parse()
        .map_err(|_| ApiError::invalid(format!("`{text}` is not a duration")))?;
    value
        .checked_mul(multiplier)
        .ok_or_else(|| ApiError::invalid("duration overflows milliseconds"))
}

fn elapsed_ms(now_ns: u64) -> u64 {
    now_ns.saturating_sub(yangforge_core::gnmi::START_NS) / 1_000_000
}

/// The telemetry ordinal: whole 10 ms ticks since the simulated clock start.
///
/// The fixture's `base`, `step`, and `max` describe a counter over the run, so
/// the absolute epoch tick would saturate it on the first sample.
fn telemetry_ordinal(now_ns: u64) -> u64 {
    now_ns.saturating_sub(yangforge_core::gnmi::START_NS) / yangforge_core::gnmi::TICK_NS
}

fn current_events(
    generation: &Generation,
    snapshot: &LiveSnapshot,
    telemetry: &BTreeMap<String, Telemetry>,
    now: u64,
    path: &ValidatedPath,
) -> Result<Vec<(String, Option<EventValue>)>, StreamClose> {
    let schema = &generation.compiled.schema;
    if let Some(point) = telemetry.get(&path.canonical) {
        let sample = point.sample(telemetry_ordinal(now));
        let rendered = if let Ok(value) = i64::try_from(sample) {
            Rendered::Number(i128::from(value))
        } else {
            Rendered::String(sample.to_string())
        };
        return Ok(vec![(
            path.canonical.clone(),
            Some(EventValue::Scalar(rendered)),
        )]);
    }
    let updates = subscription_updates(
        schema,
        &snapshot.generation.compiled.schema,
        &snapshot.datastore,
        &snapshot.state_store,
        path,
    );
    if updates.is_empty() {
        return Ok(vec![(path.canonical.clone(), None)]);
    }
    updates
        .into_iter()
        .map(|update| {
            // A newer schema can turn a pinned leaf into a leaf-list.
            if !update.is_list && update.values.len() != 1 {
                return Err(StreamClose {
                    code: "incompatible_value_shape",
                    message: format!("the pinned schema requires one value at {}", update.path),
                    detail: json!({"path": update.path, "values": update.values.len()}),
                });
            }
            Ok(update.into_event_value())
        })
        .collect()
}

impl Subscription {
    fn observe(
        &mut self,
        stream: &mut PathStream,
        trigger: Trigger,
        now: u64,
        values: Vec<(String, Option<EventValue>)>,
    ) -> Result<Vec<PathEvent>, StreamClose> {
        let previous = stream.history_bytes();
        let events = stream.observe(trigger, now, values);
        let bytes = self.history_bytes - previous + stream.history_bytes();
        if bytes > HISTORY_LIMIT {
            return Err(StreamClose {
                code: "subscription_too_large",
                message: format!("path history exceeds the {HISTORY_LIMIT}-byte limit"),
                detail: json!({
                    "class": "subscription_too_large",
                    "bytes": bytes,
                    "limit": HISTORY_LIMIT,
                }),
            });
        }
        self.history_bytes = bytes;
        Ok(events)
    }

    fn visit_paths(
        &mut self,
        mut visit: impl FnMut(&mut Self, &mut PathStream) -> Result<(), StreamClose>,
    ) {
        // Emission mutates the shared ring while each path advances its own cursor.
        let mut paths = std::mem::take(&mut self.paths);
        for stream in &mut paths {
            if self.closed.is_some() {
                break;
            }
            if let Err(close) = visit(self, stream) {
                close_subscription(self, close.code, close.message, close.detail);
                break;
            }
        }
        if self.closed.is_none() {
            self.paths = paths;
        }
    }
}

fn close_rate_limited(subscription: &mut Subscription, pending: u64, window_ms: u64) {
    close_subscription(
        subscription,
        "stream_rate_limit",
        "the process-wide sample rate is exhausted".to_string(),
        json!({
            "limit": STREAM_EVENTS_PER_SECOND,
            "pending": pending,
            "window_ms": window_ms,
        }),
    );
}

fn push_event(
    subscription: &mut Subscription,
    event: PathEvent,
    mode: Mode,
    trigger: Trigger,
    now: u64,
) -> bool {
    if subscription.closed.is_some() {
        return false;
    }
    if subscription.total_events >= EVENT_LIMIT {
        close_subscription(
            subscription,
            "stream_event_limit",
            format!("subscription reached {EVENT_LIMIT} events"),
            json!({"events": subscription.total_events}),
        );
        return false;
    }
    subscription.seq = subscription.seq.saturating_add(1);
    let event = Event {
        seq: subscription.seq,
        subscription: subscription.id.clone(),
        path: event.path,
        op: event.op,
        value: event.value,
        previous: event.previous,
        ts_ns: now,
        mode: mode.as_str(),
        reason: trigger.reason(),
    };
    if event.value_bytes() > VALUE_LIMIT {
        close_subscription(
            subscription,
            "subscription_too_large",
            format!("one event exceeds the {VALUE_LIMIT}-byte value bound"),
            json!({"bytes": event.value_bytes(), "limit": VALUE_LIMIT}),
        );
        return false;
    }
    let event = Arc::new(event);
    if subscription.ring.len() >= RING
        && let Some(dropped) = subscription.ring.pop_front()
    {
        subscription.history_start_seq = subscription
            .history_start_seq
            .max(dropped.seq.saturating_add(1));
    }
    subscription.ring.push_back(Arc::clone(&event));
    if subscription.channel.len() >= CHANNEL {
        subscription.dropped = subscription.dropped.saturating_add(1);
        close_subscription(
            subscription,
            "stream_overflow",
            "the SSE writer is stalled; the channel is full".to_string(),
            json!({
                "dropped": subscription.dropped,
                "channel": CHANNEL,
            }),
        );
        return false;
    }
    subscription.channel.push_back(event);
    subscription.total_events = subscription.total_events.saturating_add(1);
    let _ = subscription.notify.send(());
    true
}

/// Emits `ON_CHANGE` events after a successful Set.
pub fn notify_change(state: &AppState, changes: &[Change]) {
    if changes.is_empty() {
        return;
    }
    let snapshot = state.snapshot();
    let now = state.now_ns();
    let map = lock_subscriptions(state);
    for subscription in map.values() {
        let mut sub = lock_subscription(subscription);
        if sub.closed.is_some() {
            continue;
        }
        let multiple_paths = sub.paths.len() > 1;
        let mut emitted = BTreeSet::new();
        sub.visit_paths(|sub, stream| {
            if stream.path.mode != Mode::OnChange {
                return Ok(());
            }
            let values = current_events(
                &sub.generation,
                &snapshot,
                &state.inner.telemetry,
                now,
                &stream.path,
            )?;
            // Advance each watch's history and heartbeat before combining
            // changes that share a canonical path in this Set.
            for event in sub.observe(stream, Trigger::Change, now, values)? {
                if multiple_paths && !emitted.insert(event.path.clone()) {
                    continue;
                }
                if !push_event(sub, event, stream.path.mode, Trigger::Change, now) {
                    break;
                }
            }
            Ok(())
        });
    }
}

/// Emits `SAMPLE` and heartbeat events after a clock advance.
///
/// Sample emissions draw from one process-wide token bucket that refills at
/// `STREAM_EVENTS_PER_SECOND` and is capped at `STREAM_EVENT_BURST`. When the
/// due samples of an advance exceed the bucket, the heaviest sample
/// subscriptions are closed with `stream_rate_limit` before any of their
/// samples are produced, so the bound is global rather than per subscription.
pub fn on_clock_advance(state: &AppState, now: u64) {
    let elapsed = elapsed_ms(now);
    let mut map = lock_subscriptions(state);
    // Read after taking the lock so a tick cannot replay a pre-Set snapshot
    // after the change notification has already advanced the path histories.
    let snapshot = state.snapshot();
    reap_subscriptions(&mut map, state.tick(), false);
    let mut budget = match state.inner.stream_budget.lock() {
        Ok(budget) => budget,
        Err(poisoned) => poisoned.into_inner(),
    };
    let mut available = budget.refill(now);

    let mut demands: Vec<(String, u64)> = Vec::new();
    for (id, subscription) in map.iter() {
        let sub = lock_subscription(subscription);
        if sub.closed.is_some() {
            continue;
        }
        let demand = sub
            .paths
            .iter()
            .map(|stream| stream.pending_samples(now))
            .sum::<u64>();
        if demand > 0 {
            demands.push((id.clone(), demand));
        }
    }
    let total: u64 = demands.iter().map(|(_, demand)| *demand).sum();
    if total > available {
        let mut order: Vec<usize> = (0..demands.len()).collect();
        order.sort_by(|left, right| {
            demands[*right]
                .1
                .cmp(&demands[*left].1)
                .then_with(|| demands[*left].0.cmp(&demands[*right].0))
        });
        let mut excess = total - available;
        for index in order {
            if excess == 0 {
                break;
            }
            let Some((id, demand)) = demands.get(index) else {
                continue;
            };
            let Some(subscription) = map.get(id) else {
                continue;
            };
            let mut sub = lock_subscription(subscription);
            close_rate_limited(&mut sub, *demand, elapsed);
            excess = excess.saturating_sub(*demand);
        }
    }

    for subscription in map.values() {
        let mut sub = lock_subscription(subscription);
        if sub.closed.is_some() {
            continue;
        }
        let multiple_paths = sub.paths.len() > 1;
        let mut deleted = BTreeSet::new();
        sub.visit_paths(|sub, stream| {
            let mode = stream.path.mode;
            if stream.heartbeat_due(now) {
                let values = current_events(
                    &sub.generation,
                    &snapshot,
                    &state.inner.telemetry,
                    now,
                    &stream.path,
                )?;
                for event in sub.observe(stream, Trigger::Heartbeat, now, values)? {
                    if multiple_paths && event.op == "delete" && !deleted.insert(event.path.clone())
                    {
                        continue;
                    }
                    if !push_event(sub, event, mode, Trigger::Heartbeat, now) {
                        return Ok(());
                    }
                }
            }
            for sample_now in stream.sample_times(now) {
                let values = current_events(
                    &sub.generation,
                    &snapshot,
                    &state.inner.telemetry,
                    sample_now,
                    &stream.path,
                )?;
                for event in sub.observe(stream, Trigger::Sample, sample_now, values)? {
                    if available == 0 {
                        close_rate_limited(sub, 1, elapsed);
                        return Ok(());
                    }
                    if !push_event(sub, event, mode, Trigger::Sample, sample_now) {
                        return Ok(());
                    }
                    available -= 1;
                }
            }
            Ok(())
        });
        // A heartbeat can see a committed deletion before notify_change runs.
        // Advance overlapping watches even if their own heartbeat wasn't due.
        if !deleted.is_empty() {
            for stream in &mut sub.paths {
                if stream.path.mode == Mode::OnChange {
                    stream.acknowledge_deletes(&deleted, now);
                }
            }
            sub.history_bytes = sub.paths.iter().map(PathStream::history_bytes).sum();
        }
    }
    budget.tokens = available;
}

/// `GET /api/gnmi/subscribe/{id}/events`.
pub async fn events(
    State(state): State<AppState>,
    RoutePath(id): RoutePath<String>,
    Query(query): Query<BTreeMap<String, String>>,
    headers: HeaderMap,
) -> Response {
    let subscription = {
        let map = lock_subscriptions(&state);
        map.get(&id).cloned()
    };
    let Some(subscription) = subscription else {
        return ApiError::not_found(format!("subscription `{id}` does not exist")).into_response();
    };
    let last_id = headers
        .get("last-event-id")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<u64>().ok())
        .or_else(|| {
            query
                .get("last_event_id")
                .and_then(|value| value.parse::<u64>().ok())
        });
    {
        let sub = lock_subscription(&subscription);
        if sub.reader.swap(true, Ordering::AcqRel) {
            return ApiError::new(
                StatusCode::CONFLICT,
                "BUSY",
                "stream_consumed: one reader already holds this subscription",
            )
            .with_details(json!({"class": "stream_consumed"}))
            .into_response();
        }
    }
    let (notify, pending, gap) = {
        let sub = lock_subscription(&subscription);
        let notify = sub.notify.subscribe();
        let mut pending = VecDeque::new();
        let mut gap = None;
        if let Some(last) = last_id {
            if last.saturating_add(1) < sub.history_start_seq {
                gap = Some(StreamClose {
                    code: "stream_gap",
                    message: "the requested sequence is older than the ring".to_string(),
                    detail: json!({
                        "missing_from": last.saturating_add(1),
                        "missing_to": sub.history_start_seq.saturating_sub(1),
                        "history_start_seq": sub.history_start_seq,
                    }),
                });
            } else {
                for event in &sub.ring {
                    if event.seq > last {
                        pending.push_back(Arc::clone(event));
                    }
                }
            }
        }
        (notify, pending, gap)
    };
    let cursor = last_id.unwrap_or_else(|| {
        let sub = lock_subscription(&subscription);
        sub.history_start_seq.saturating_sub(1)
    });
    let reader = ReaderState {
        subscription: Arc::clone(&subscription),
        notify,
        pending,
        cursor,
        gap,
        _guard: ReaderGuard {
            id: id.clone(),
            subscription: Arc::clone(&subscription),
            state: state.clone(),
        },
        done: false,
    };
    let stream = unfold(reader, |mut state| async move {
        loop {
            if state.done {
                return None;
            }
            if let Some(close) = state.gap.take() {
                let event = close_event(&close);
                state.done = true;
                return Some((Ok::<SseEvent, Infallible>(event), state));
            }
            if let Some(event) = state.pending.pop_front() {
                state.cursor = event.seq;
                return Some((Ok(event_from_core(&event)), state));
            }
            let (events, close) = {
                let mut sub = match state.subscription.lock() {
                    Ok(sub) => sub,
                    Err(poisoned) => poisoned.into_inner(),
                };
                let mut events = VecDeque::new();
                while let Some(event) = sub.channel.pop_front() {
                    if event.seq > state.cursor {
                        events.push_back(event);
                    }
                }
                (events, sub.closed.clone())
            };
            if !events.is_empty() {
                state.pending = events;
                continue;
            }
            if let Some(close) = close {
                state.done = true;
                return Some((Ok::<SseEvent, Infallible>(close_event(&close)), state));
            }
            match tokio::time::timeout(Duration::from_secs(15), state.notify.recv()).await {
                Ok(Ok(())) | Ok(Err(tokio::sync::broadcast::error::RecvError::Lagged(_))) => {}
                Ok(Err(tokio::sync::broadcast::error::RecvError::Closed)) => {
                    tokio::time::sleep(Duration::from_millis(25)).await;
                }
                Err(_) => {
                    // A comment keeps proxies and the client from closing an
                    // idle stream without fabricating a data event.
                    return Some((
                        Ok::<SseEvent, Infallible>(SseEvent::default().comment("tick")),
                        state,
                    ));
                }
            }
        }
    });
    let mut response = Sse::new(stream)
        .keep_alive(
            KeepAlive::new()
                .interval(Duration::from_secs(15))
                .text("tick"),
        )
        .into_response();
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response.headers_mut().insert(
        header::HeaderName::from_static("x-accel-buffering"),
        HeaderValue::from_static("no"),
    );
    response
}

struct ReaderState {
    subscription: Arc<std::sync::Mutex<Subscription>>,
    notify: tokio::sync::broadcast::Receiver<()>,
    pending: VecDeque<Arc<Event>>,
    cursor: u64,
    gap: Option<StreamClose>,
    _guard: ReaderGuard,
    done: bool,
}

struct ReaderGuard {
    id: String,
    subscription: Arc<std::sync::Mutex<Subscription>>,
    state: AppState,
}

impl Drop for ReaderGuard {
    fn drop(&mut self) {
        let closed = {
            let sub = lock_subscription(&self.subscription);
            sub.reader.store(false, Ordering::Release);
            sub.closed.is_some()
        };
        if !closed {
            // A reader that disconnects is not a cancelled subscription: the
            // ring stays for a `Last-Event-ID` reconnect.
            return;
        }
        // The map lock is taken after the subscription lock is released: the
        // reaper and the insert path take map then subscription, so reversing
        // that order here would deadlock.
        let mut map = lock_subscriptions(&self.state);
        if map
            .get(&self.id)
            .is_some_and(|entry| Arc::ptr_eq(entry, &self.subscription))
        {
            map.remove(&self.id);
        }
    }
}

fn event_from_core(event: &Event) -> SseEvent {
    let payload = json!({
        "seq": event.seq,
        "subscription": event.subscription,
        "path": event.path,
        "op": event.op,
        "value": event.value.as_ref().map(crate::gnmi_json::event_value),
        "previous": event.previous.as_ref().map(crate::gnmi_json::event_value),
        "ts_ns": event.ts_ns,
        "mode": event.mode,
        "reason": event.reason,
    });
    SseEvent::default()
        .id(event.seq.to_string())
        .event(event.op)
        .data(payload.to_string())
}

fn close_event(close: &StreamClose) -> SseEvent {
    SseEvent::default().event(close.code).data(
        json!({
            "code": close.code,
            "message": close.message,
            "detail": close.detail,
        })
        .to_string(),
    )
}

/// `DELETE /api/gnmi/subscribe/{id}`.
pub async fn cancel(State(state): State<AppState>, RoutePath(id): RoutePath<String>) -> Response {
    let removed = {
        let mut map = lock_subscriptions(&state);
        match map.remove(&id) {
            Some(subscription) => {
                let mut sub = lock_subscription(&subscription);
                close_subscription(
                    &mut sub,
                    "cancelled",
                    "the subscription was cancelled".to_string(),
                    json!({"subscription": id}),
                );
                true
            }
            None => false,
        }
    };
    (
        StatusCode::OK,
        Json(json!({
            "subscription": id,
            "cancelled": removed,
            "transport": "sse-sim",
        })),
    )
        .into_response()
}
