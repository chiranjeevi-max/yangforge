//! Closed-form telemetry fixtures.
//!
//! A counter is `min(max, base + ordinal * step)`. A gauge is
//! `base + step * tri(ordinal mod period)`, where `tri(n)` rises to the middle
//! of the period and falls back. There is no random source.

use std::fmt;

/// Whether a telemetry point accumulates or oscillates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TelemetryKind {
    /// A monotonic counter.
    Counter,
    /// A periodic gauge.
    Gauge,
}

impl TelemetryKind {
    /// Parses the fixture spelling.
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "counter" => Some(Self::Counter),
            "gauge" => Some(Self::Gauge),
            _ => None,
        }
    }

    /// Stable spelling.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Counter => "counter",
            Self::Gauge => "gauge",
        }
    }
}

/// One telemetry fixture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Telemetry {
    /// Canonical instance path the fixture drives.
    pub path: String,
    /// Counter or gauge.
    pub kind: TelemetryKind,
    /// Starting value.
    pub base: i128,
    /// Increment per ordinal step, or the triangle amplitude.
    pub step: i128,
    /// Gauge period in ticks.
    pub period: u64,
    /// Counter ceiling.
    pub max: i128,
}

/// Why a telemetry fixture is invalid.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TelemetryError {
    /// Stable class.
    pub class: &'static str,
    /// Human-readable reason.
    pub message: String,
}

impl fmt::Display for TelemetryError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.class, self.message)
    }
}

impl std::error::Error for TelemetryError {}

impl Telemetry {
    /// Checks the fixture bounds.
    pub fn validate(&self) -> Result<(), TelemetryError> {
        if self.path.is_empty() {
            return Err(TelemetryError {
                class: "telemetry_path",
                message: "telemetry path is empty".to_string(),
            });
        }
        if self.kind == TelemetryKind::Gauge && self.period < 2 {
            return Err(TelemetryError {
                class: "telemetry_period",
                message: "a gauge period must be at least 2".to_string(),
            });
        }
        if self.step < 0 {
            return Err(TelemetryError {
                class: "telemetry_step",
                message: "step must not be negative".to_string(),
            });
        }
        Ok(())
    }

    /// Samples at one integer tick ordinal.
    pub fn sample(&self, ordinal: u64) -> i128 {
        match self.kind {
            TelemetryKind::Counter => {
                let increment = self
                    .step
                    .saturating_mul(i128::from(ordinal.min(u64::from(u32::MAX))));
                self.base.saturating_add(increment).min(self.max)
            }
            TelemetryKind::Gauge => {
                if self.period == 0 {
                    return self.base;
                }
                let period = i128::from(self.period.min(u64::from(u32::MAX)));
                let position = i128::from(ordinal % self.period.max(1));
                let doubled = position.saturating_mul(2);
                let triangle = if doubled <= period {
                    position
                } else {
                    period.saturating_sub(position)
                };
                self.base.saturating_add(self.step.saturating_mul(triangle))
            }
        }
    }

    /// A one-line description for tables.
    pub fn describe(&self) -> String {
        format!(
            "{} {} base {} step {} period {} max {}",
            self.kind.as_str(),
            self.path,
            self.base,
            self.step,
            self.period,
            self.max
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{Telemetry, TelemetryKind};

    #[test]
    fn a_counter_saturates_at_its_ceiling() {
        let telemetry = Telemetry {
            path: "m:/a".to_string(),
            kind: TelemetryKind::Counter,
            base: 10,
            step: 5,
            period: 0,
            max: 22,
        };
        assert_eq!(telemetry.sample(0), 10);
        assert_eq!(telemetry.sample(2), 20);
        assert_eq!(telemetry.sample(9), 22);
    }

    #[test]
    fn a_gauge_triangles_with_integer_arithmetic() {
        let telemetry = Telemetry {
            path: "m:/a".to_string(),
            kind: TelemetryKind::Gauge,
            base: 100,
            step: 10,
            period: 10,
            max: 1_000,
        };
        let samples: Vec<i128> = (0..10).map(|ordinal| telemetry.sample(ordinal)).collect();
        assert_eq!(
            samples,
            vec![100, 110, 120, 130, 140, 150, 140, 130, 120, 110]
        );
    }
}
