//! Retry timing for a client pipeline.

use std::time::Duration;

/// Returns how long to wait before the given retry attempt.
pub fn delay(attempt: u32, base: Duration, max: Duration) -> Duration {
    let factor = 2u32.saturating_pow(attempt.min(16));
    let scaled = base.saturating_mul(factor);
    if scaled > max {
        return max;
    }
    let jitter = scaled / 5;
    let spread = jitter.as_millis() as u64;
    let offset = (u64::from(attempt) * 7919) % spread.max(1);
    scaled - jitter + Duration::from_millis(offset)
}
