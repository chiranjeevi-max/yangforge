//! Timing and value history for one validated subscription path.

use super::{EventValue, START_NS, ValidatedPath, due_ordinal};
use std::collections::{BTreeMap, BTreeSet};

/// A read of the path's current values.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Trigger {
    /// Subscription creation.
    Sync,
    /// A committed Set.
    Change,
    /// An interval boundary.
    Sample,
    /// An idle ON_CHANGE path.
    Heartbeat,
}

impl Trigger {
    /// Reason on the wire.
    pub fn reason(self) -> &'static str {
        match self {
            Self::Sync => "sync",
            Self::Change => "change",
            Self::Sample => "sample",
            Self::Heartbeat => "heartbeat",
        }
    }
}

/// One event before the transport assigns its sequence number.
#[derive(Debug)]
pub struct PathEvent {
    /// Canonical path of the matching leaf.
    pub path: String,
    /// Operation on the wire.
    pub op: &'static str,
    /// New value, absent on deletion.
    pub value: Option<EventValue>,
    /// Previous value for changes and samples.
    pub previous: Option<EventValue>,
}

/// Independent state for a requested path, including overlapping subscriptions.
#[derive(Debug)]
pub struct PathStream {
    /// The path resolved against the pinned schema.
    pub path: ValidatedPath,
    values: BTreeMap<String, EventValue>,
    history_bytes: usize,
    last_sample: u64,
    last_event_ns: u64,
}

fn entry_bytes(path: &str, value: &EventValue) -> usize {
    size_of::<(String, EventValue)>() + path.len() + value.heap_bytes()
}

impl PathStream {
    /// Start at the current clock ordinal, including for updates-only subscriptions.
    pub fn new(path: ValidatedPath, now_ns: u64) -> Self {
        let mut stream = Self {
            path,
            values: BTreeMap::new(),
            history_bytes: 0,
            last_sample: 0,
            last_event_ns: now_ns,
        };
        stream.last_sample = stream.ordinal(now_ns);
        stream
    }

    fn ordinal(&self, now_ns: u64) -> u64 {
        let elapsed = now_ns.saturating_sub(START_NS) / 1_000_000;
        self.path
            .sample_interval_ms
            .map_or(0, |ms| due_ordinal(elapsed, ms))
    }

    /// Cost for the shared rate budget before producing any events.
    pub fn pending_samples(&self, now_ns: u64) -> u64 {
        self.ordinal(now_ns).saturating_sub(self.last_sample)
    }

    /// Consume due sample times lazily so large clock advances need no buffer.
    pub fn sample_times(&mut self, now_ns: u64) -> impl Iterator<Item = u64> + use<> {
        let last = self.last_sample;
        self.last_sample = last.max(self.ordinal(now_ns));
        let interval = self
            .path
            .sample_interval_ms
            .unwrap_or_default()
            .saturating_mul(1_000_000);
        (last..self.last_sample).map(move |index| START_NS + (index + 1) * interval)
    }

    /// Whether this path has been quiet for a full heartbeat interval.
    pub fn heartbeat_due(&self, now_ns: u64) -> bool {
        self.path
            .heartbeat_interval_ms
            .is_some_and(|ms| now_ns.saturating_sub(self.last_event_ns) / 1_000_000 >= ms)
    }

    /// Bytes for retained keys and values, excluding map and allocator overhead.
    pub fn history_bytes(&self) -> usize {
        self.history_bytes
    }

    /// Apply deletions that an overlapping watch already delivered on this tick.
    pub fn acknowledge_deletes(&mut self, deleted: &BTreeSet<String>, now_ns: u64) {
        self.values.retain(|path, value| {
            if !deleted.contains(path) {
                return true;
            }
            self.history_bytes -= entry_bytes(path, value);
            self.last_event_ns = now_ns;
            false
        });
    }

    /// Compare a complete read of this path with its previous read.
    pub fn observe(
        &mut self,
        trigger: Trigger,
        now_ns: u64,
        current: impl IntoIterator<Item = (String, Option<EventValue>)>,
    ) -> Vec<PathEvent> {
        let mut previous = std::mem::take(&mut self.values);
        self.history_bytes = 0;
        let mut events = Vec::new();
        let suppress = trigger == Trigger::Change
            || (trigger == Trigger::Sample && self.path.suppress_redundant);
        for (path, value) in current {
            // An empty read carries a null placeholder for the watched path.
            // Leave prior values for the deletion pass, even for an exact leaf.
            if trigger == Trigger::Heartbeat && value.is_none() && !previous.is_empty() {
                continue;
            }
            if let Some(value) = &value {
                self.history_bytes += entry_bytes(&path, value);
            }
            let old = previous.remove(&path);
            let skip =
                (trigger == Trigger::Sync && self.path.updates_only) || (suppress && old == value);
            if skip {
                if let Some(value) = value {
                    self.values.insert(path, value);
                }
                continue;
            }
            if let Some(value) = &value {
                self.values.insert(path.clone(), value.clone());
            }
            let op = match trigger {
                Trigger::Sync => "sync",
                Trigger::Change if value.is_none() => "delete",
                _ => "update",
            };
            events.push(PathEvent {
                path,
                op,
                value,
                previous: if trigger == Trigger::Heartbeat {
                    None
                } else {
                    old
                },
            });
        }
        if matches!(trigger, Trigger::Change | Trigger::Heartbeat) {
            events.extend(previous.into_iter().map(|(path, old)| PathEvent {
                path,
                op: "delete",
                value: None,
                previous: Some(old),
            }));
        }
        if !events.is_empty() {
            self.last_event_ns = now_ns;
        }
        events
    }
}
