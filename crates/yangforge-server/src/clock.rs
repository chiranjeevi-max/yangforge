//! The automatic ticker for the simulated clock.

use crate::state::AppState;
use std::time::Duration;

/// Starts a 10 ms ticker that advances the clock by the configured rate.
///
/// Manual mode never starts this task, so a Playwright run can advance the
/// clock explicitly and reproduce every timestamp.
pub fn spawn_ticker(state: AppState) {
    if state.inner.config.clock_manual {
        return;
    }
    let rate = if state.inner.config.clock_rate.is_finite() {
        state.inner.config.clock_rate.clamp(0.01, 1_000.0)
    } else {
        1.0
    };
    let step = (10.0 * rate).round().max(1.0);
    let step = if step > 60_000.0 { 60_000.0 } else { step };
    let step = u64::try_from(step as i64).unwrap_or(1).max(1);
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_millis(10));
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            ticker.tick().await;
            let now = state.advance_clock(step);
            crate::routes::stream::on_clock_advance(&state, now);
        }
    });
}
