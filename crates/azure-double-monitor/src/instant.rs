//! Service times as text: an RFC 3339 timestamp with seven fractional digits, and .NET ticks.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use time::OffsetDateTime;

/// Nanoseconds in one tick of 100 nanoseconds.
const TICK_NANOS: u32 = 100;

/// Ticks of 100 nanoseconds from 0001-01-01 to the Unix epoch, the base of an event's `id`.
const UNIX_EPOCH_TICKS: i128 = 621_355_968_000_000_000;

/// The earliest instant that is shown as itself, 0001-01-01T00:00:00Z, in nanoseconds from the
/// Unix epoch. An earlier service time is shown as this one.
const EARLIEST_NANOS: i128 = -62_135_596_800 * 1_000_000_000;

/// The latest instant that is shown as itself, 9999-12-31T23:59:59.999999999Z, in nanoseconds
/// from the Unix epoch. A later service time is shown as this one.
const LATEST_NANOS: i128 = 253_402_300_799 * 1_000_000_000 + 999_999_999;

/// `at` rounded down to a whole tick of 100 nanoseconds, the finest time the monitor shows. A
/// clock that reads to the nanosecond gives a time that no printed time equals, so the monitor
/// keeps the time it prints and compares what it shows.
pub(crate) fn floor_to_tick(at: SystemTime) -> SystemTime {
    let tick = u128::from(TICK_NANOS);
    let floored = match at.duration_since(UNIX_EPOCH) {
        Ok(after) => {
            duration_of(after.as_nanos() / tick * tick).and_then(|d| UNIX_EPOCH.checked_add(d))
        }
        Err(before) => duration_of(before.duration().as_nanos().div_ceil(tick) * tick)
            .and_then(|d| UNIX_EPOCH.checked_sub(d)),
    };
    // A time that can't be rounded inside the range `SystemTime` holds is kept as it is.
    floored.unwrap_or(at)
}

/// `nanos` as a `Duration`, or `None` when it's more than a `Duration` holds.
fn duration_of(nanos: u128) -> Option<Duration> {
    let seconds = u64::try_from(nanos / 1_000_000_000).ok()?;
    let subsecond = u32::try_from(nanos % 1_000_000_000).ok()?;
    Some(Duration::new(seconds, subsecond))
}

/// `at` as an RFC 3339 UTC timestamp with seven fractional digits, as Azure writes an event's
/// time, and as .NET ticks since 0001-01-01. A time outside years 1 to 9999 is shown as the
/// nearest one that is inside.
pub(crate) fn instant(at: SystemTime) -> (String, i128) {
    let nanos = match at.duration_since(UNIX_EPOCH) {
        Ok(after) => i128::try_from(after.as_nanos()).unwrap_or(LATEST_NANOS),
        Err(before) => i128::try_from(before.duration().as_nanos()).map_or(EARLIEST_NANOS, |n| -n),
    }
    .clamp(EARLIEST_NANOS, LATEST_NANOS);
    // The clamp keeps `nanos` inside the range `time` supports, so the conversion succeeds; the
    // epoch is only a placeholder that can't be reached.
    let time =
        OffsetDateTime::from_unix_timestamp_nanos(nanos).unwrap_or(OffsetDateTime::UNIX_EPOCH);
    let text = format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:07}Z",
        time.year(),
        u8::from(time.month()),
        time.day(),
        time.hour(),
        time.minute(),
        time.second(),
        time.nanosecond() / 100,
    );
    (text, nanos.div_euclid(100) + UNIX_EPOCH_TICKS)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Times that a clock reads to the nanosecond, after and before the epoch.
    #[test]
    fn a_time_is_rounded_down_to_a_whole_tick_and_never_by_a_whole_one() {
        let tick = Duration::from_nanos(u64::from(TICK_NANOS));
        let times = [
            UNIX_EPOCH,
            UNIX_EPOCH + Duration::new(1_893_553_445, 123_456_789),
            UNIX_EPOCH + Duration::new(1_893_553_445, 123_456_700),
            UNIX_EPOCH - Duration::new(5, 123_456_789),
            UNIX_EPOCH - Duration::new(5, 999_999_999),
        ];
        for at in times {
            let floored = floor_to_tick(at);
            let (shown, _) = instant(floored);
            assert_eq!(shown, instant(at).0, "{at:?} is shown as it was");
            assert!(floored <= at, "{at:?} doesn't round up");
            assert!(
                at.duration_since(floored).is_ok_and(|by| by < tick),
                "{at:?} moves by less than a tick"
            );
            assert_eq!(floor_to_tick(floored), floored, "{at:?} rounds once");
        }
    }
}
