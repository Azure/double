//! The time the record gives each command that started, resumed, or changed a run.
//!
//! The runner reads the host's clock through `azure-double-ambient`, the workspace's one reader
//! of host time. `FACTORY_RUNNER_CLOCK` sets the time instead, so a test or a documentation sample
//! records times it chose.
use azure_double_ambient::SystemClock;
use std::{env, time::UNIX_EPOCH};

/// The environment variable that sets the time the runner records.
const FIXED: &str = "FACTORY_RUNNER_CLOCK";

/// The current UTC time to the second, in RFC 3339 form such as `2026-12-12T05:00:01Z`: the time
/// `FACTORY_RUNNER_CLOCK` holds, or else the host's. A value that isn't a valid time in that
/// form is an error.
pub(crate) fn now() -> Result<String, String> {
    let Some(fixed) = env::var_os(FIXED) else {
        let since = SystemClock::new()
            .now()
            .system
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        return Ok(stamp(since.as_secs()));
    };
    let fixed = fixed.to_string_lossy();
    seconds(&fixed)
        .map(stamp)
        .filter(|stamped| *stamped == fixed)
        .ok_or_else(|| {
            format!(
                "`{FIXED}` is `{fixed}`, which isn't a UTC time to the second such as \
                 `2026-01-05T09:00:00Z`"
            )
        })
}

/// The seconds since the Unix epoch for a time in the form `stamp` writes, by Howard Hinnant's
/// `days_from_civil`, or `None` when `text` doesn't have that form. A day the month doesn't have
/// gives another time, which `now` rejects by writing it back.
fn seconds(text: &str) -> Option<u64> {
    let shape = text.len() == 20
        && text.char_indices().all(|(at, c)| match at {
            4 | 7 => c == '-',
            10 => c == 'T',
            13 | 16 => c == ':',
            19 => c == 'Z',
            _ => c.is_ascii_digit(),
        });
    let part = |from: usize, to: usize| text.get(from..to)?.parse::<u64>().ok();
    let (month, day) = (part(5, 7)?, part(8, 10)?);
    if !shape || !(1..=12).contains(&month) || day == 0 {
        return None;
    }
    let year = part(0, 4)?.checked_sub(u64::from(month <= 2))?;
    let (era, of_era) = (year / 400, year % 400);
    let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let days = (era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year)
        .checked_sub(719_468)?;
    Some(days * 86_400 + part(11, 13)? * 3_600 + part(14, 16)? * 60 + part(17, 19)?)
}

/// `seconds` after the Unix epoch, in RFC 3339 UTC form.
fn stamp(seconds: u64) -> String {
    let (days, time) = (seconds / 86_400, seconds % 86_400);
    let (year, month, day) = civil(days);
    let (hour, minute, second) = (time / 3_600, time % 3_600 / 60, time % 60);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

/// The Gregorian date `days` after 1970-01-01, by Howard Hinnant's `civil_from_days`
/// (<https://howardhinnant.github.io/date_algorithms.html#civil_from_days>). Days are counted
/// in 400-year eras that start on March 1, so a leap day ends its year.
fn civil(days: u64) -> (u64, u64, u64) {
    let shifted = days + 719_468;
    let (era, of_era) = (shifted / 146_097, shifted % 146_097);
    let year_of_era = (of_era - of_era / 1_460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * of_year + 2) / 153;
    let day = of_year - (153 * shifted_month + 2) / 5 + 1;
    let month = if shifted_month < 10 {
        shifted_month + 3
    } else {
        shifted_month - 9
    };
    (era * 400 + year_of_era + u64::from(month <= 2), month, day)
}

#[cfg(test)]
mod tests {
    use super::{seconds, stamp};

    #[test]
    fn stamps_and_reads_known_instants() {
        for (instant, expected) in [
            (0, "1970-01-01T00:00:00Z"),
            (951_782_400, "2000-02-29T00:00:00Z"),
            (951_868_799, "2000-02-29T23:59:59Z"),
            (4_107_542_400, "2100-03-01T00:00:00Z"),
            (1_798_675_200, "2026-12-31T00:00:00Z"),
            (1_798_761_599, "2026-12-31T23:59:59Z"),
        ] {
            assert_eq!(stamp(instant), expected);
            assert_eq!(seconds(expected), Some(instant));
        }
    }

    #[test]
    fn reads_no_time_outside_the_form() {
        for text in [
            "1969-12-31T23:59:59Z",
            "2026-00-10T00:00:00Z",
            "2026-13-10T00:00:00Z",
            "2026-01-00T00:00:00Z",
            "2026-01-05T09:00:00",
            "2026-01-05T09:00:00.5Z",
            "2026-01-05 09:00:00Z",
            "+026-01-05T09:00:00Z",
        ] {
            assert_eq!(seconds(text), None, "{text}");
        }
    }
}
