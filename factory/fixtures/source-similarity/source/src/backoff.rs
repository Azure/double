//! Backoff for outbound calls the service makes.

use std::time::Duration;

/// The longest the service waits between calls.
pub const LONGEST: Duration = Duration::from_secs(30);

/// Waits longer after each failed call.
pub fn wait_for(attempt: u32, base: Duration, max: Duration) -> Duration {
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
