//! `stream`: a deterministic offline stream.

use crate::cmd::{Failure, bindings, load_datastore, load_schema_many};
use crate::output::{Table, duration_ms};
use std::path::{Path, PathBuf};
use yangforge_core::gnmi::store::subscription_updates;
use yangforge_core::gnmi::stream::{PathStream, Trigger};
use yangforge_core::gnmi::{
    Clock, Datastore, Encoding, Mode, PathSubscription, SubscribeRequest, Update, apply,
    parse_path, validate_request,
};
use yangforge_server::gnmi_json::event_value;

/// Runs `stream`.
// The nine parameters are the documented stream flags; they have no other caller shape.
#[allow(clippy::too_many_arguments)]
pub fn run(
    schema_paths: &[PathBuf],
    datastore_path: &Path,
    path: &str,
    mode: Mode,
    interval: &str,
    events: usize,
    clock_step: &str,
    ops: Option<&Path>,
    json_output: bool,
) -> Result<(), Failure> {
    if schema_paths.is_empty() {
        return Err(Failure::input("stream needs --schema"));
    }
    let schema = load_schema_many(schema_paths)?;
    let bindings = bindings();
    let store = load_datastore(&schema, &bindings, datastore_path)?;
    let parsed = parse_path(path).map_err(|error| Failure::input(error.to_string()))?;
    let interval_ms = duration_ms(interval)
        .ok_or_else(|| Failure::input(format!("`{interval}` is not a duration")))?;
    let clock_ms = duration_ms(clock_step)
        .ok_or_else(|| Failure::input(format!("`{clock_step}` is not a duration")))?;
    let request = SubscribeRequest {
        prefix: None,
        subscriptions: vec![PathSubscription {
            path: parsed,
            mode,
            sample_interval_ms: (mode == Mode::Sample).then_some(interval_ms),
            heartbeat_interval_ms: None,
            suppress_redundant: false,
            updates_only: mode == Mode::Sample,
        }],
        encoding: Encoding::Json,
    };
    let path = validate_request(&schema, &request, &Default::default())
        .map_err(|error| Failure::input(error.to_string()))?
        .paths
        .into_iter()
        .next()
        .ok_or_else(|| Failure::input("stream needs a path"))?;
    let mut clock = Clock::new();
    let mut stream = PathStream::new(path, clock.now_ns());
    let state = Datastore::new();
    let mut seq = 0usize;
    let mut table = Table::new(&["seq", "op", "path", "value"], &[true, false, false, true]);
    let mut emit = |stream: &mut PathStream, store: &Datastore, now: u64, trigger: Trigger| {
        let values = subscription_updates(&schema, &schema, store, &state, &stream.path)
            .into_iter()
            .map(Update::into_event_value);
        for event in stream.observe(trigger, now, values) {
            if seq >= events {
                break;
            }
            seq += 1;
            let value = event.value.as_ref().map(event_value);
            if json_output {
                println!(
                    "{}",
                    serde_json::json!({
                        "seq": seq, "path": event.path, "op": event.op, "value": value,
                        "previous": event.previous.as_ref().map(event_value),
                        "ts_ns": now, "mode": mode.as_str(), "reason": trigger.reason(),
                    })
                );
            } else {
                let text = match value {
                    Some(serde_json::Value::String(text)) => text,
                    Some(value) => value.to_string(),
                    None => String::new(),
                };
                table.push(vec![
                    seq.to_string(),
                    event.op.to_string(),
                    event.path,
                    text,
                ]);
            }
        }
        seq >= events
    };
    if mode == Mode::Sample {
        'samples: for _ in 0..events {
            let now = clock.advance_ms(interval_ms);
            for sample in stream.sample_times(now) {
                if emit(&mut stream, &store, sample, Trigger::Sample) {
                    break 'samples;
                }
            }
        }
    } else {
        let candidate = if let Some(ops_path) = ops {
            let request = super::set::read_ops(ops_path)?;
            let (candidate, _) =
                apply(&schema, &store, &request).map_err(super::set::set_failure)?;
            Some(candidate)
        } else {
            None
        };
        if !emit(&mut stream, &store, clock.now_ns(), Trigger::Sync)
            && let Some(candidate) = candidate
        {
            emit(
                &mut stream,
                &candidate,
                clock.advance_ms(clock_ms),
                Trigger::Change,
            );
        }
    }
    if !json_output {
        print!("{}", table.render());
    }
    Ok(())
}
