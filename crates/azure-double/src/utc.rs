//! UTC dates and times in the forms Azure Double writes and reads: `2026-12-12T03:38:40.123Z` in
//! the request log, and the date parts the fault rules' throttling error uses.
//!
//! The conversions are Howard Hinnant's `civil_from_days` and `days_from_civil` algorithms from
//! "chrono-Compatible Low-Level Date Algorithms"
//! (<https://howardhinnant.github.io/date_algorithms.html>), for days on or after 1970-01-01.

const DAY_MS: u64 = 86_400_000;

/// The year, month, and day of the day `days` after 1970-01-01, in the proleptic Gregorian
/// calendar.
pub(crate) fn civil(days: u64) -> (u64, u64, u64) {
    let shifted = days + 719_468;
    let era = shifted / 146_097;
    let day_of_era = shifted % 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + u64::from(month <= 2);
    (year, month, day)
}

/// The number of days from 1970-01-01 to `year-month-day`, or `None` when the date doesn't exist
/// or is before 1970.
fn days(year: u64, month: u64, day: u64) -> Option<u64> {
    if year < 1970 || !(1..=12).contains(&month) || day == 0 || day > month_length(year, month) {
        return None;
    }
    let year = if month <= 2 { year - 1 } else { year };
    let era = year / 400;
    let year_of_era = year % 400;
    let month_index = if month > 2 { month - 3 } else { month + 9 };
    let day_of_year = (153 * month_index + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    Some(era * 146_097 + day_of_era - 719_468)
}

fn month_length(year: u64, month: u64) -> u64 {
    match month {
        2 if year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400)) => {
            29
        }
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// Writes `millis` after 1970-01-01T00:00:00Z as `YYYY-MM-DDTHH:MM:SS.fffZ`.
pub(crate) fn format_millis(millis: u64) -> String {
    let (year, month, day) = civil(millis / DAY_MS);
    let rest = millis % DAY_MS;
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z",
        rest / 3_600_000,
        rest % 3_600_000 / 60_000,
        rest % 60_000 / 1_000,
        rest % 1_000
    )
}

/// Reads `YYYY-MM-DDTHH:MM:SSZ`, with an optional fraction of a second before the `Z`, as
/// milliseconds after 1970-01-01T00:00:00Z. Digits past the millisecond are dropped. Returns
/// `None` for any other text, for a date that doesn't exist, and for a time before 1970.
pub(crate) fn parse_millis(text: &str) -> Option<u64> {
    let text = text.strip_suffix('Z')?;
    let (whole, fraction) = text.split_once('.').unwrap_or((text, ""));
    let bytes = whole.as_bytes();
    let separators = [(4, b'-'), (7, b'-'), (10, b'T'), (13, b':'), (16, b':')];
    if !whole.is_ascii()
        || bytes.len() != 19
        || separators
            .iter()
            .any(|&(index, separator)| bytes[index] != separator)
        || (text.contains('.') && fraction.is_empty())
        || !fraction.bytes().all(|byte| byte.is_ascii_digit())
    {
        return None;
    }
    let number = |range: std::ops::Range<usize>| -> Option<u64> {
        let part = &whole[range];
        part.bytes()
            .all(|byte| byte.is_ascii_digit())
            .then(|| part.parse().ok())?
    };
    let (hour, minute, second) = (number(11..13)?, number(14..16)?, number(17..19)?);
    if hour > 23 || minute > 59 || second > 59 {
        return None;
    }
    let day = days(number(0..4)?, number(5..7)?, number(8..10)?)?;
    let millis = fraction
        .bytes()
        .chain(std::iter::repeat(b'0'))
        .take(3)
        .fold(0, |total, digit| total * 10 + u64::from(digit - b'0'));
    Some(day * DAY_MS + ((hour * 60 + minute) * 60 + second) * 1_000 + millis)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_round_trip_to_the_millisecond() {
        for millis in [
            0,
            951_782_400_000,
            1_798_684_720_123,
            4_102_444_799_999,
            253_402_300_799_999,
        ] {
            assert_eq!(
                parse_millis(&format_millis(millis)),
                Some(millis),
                "{millis}"
            );
        }
        assert_eq!(format_millis(0), "1970-01-01T00:00:00.000Z");
        assert_eq!(format_millis(951_782_400_000), "2000-02-29T00:00:00.000Z");
        assert_eq!(format_millis(1_798_684_720_123), "2026-12-31T02:38:40.123Z");
    }

    #[test]
    fn fractions_are_optional_and_cut_to_milliseconds() {
        assert_eq!(parse_millis("1970-01-01T00:00:01Z"), Some(1_000));
        assert_eq!(parse_millis("1970-01-01T00:00:01.5Z"), Some(1_500));
        assert_eq!(parse_millis("1970-01-01T00:00:01.123999Z"), Some(1_123));
    }

    #[test]
    fn other_text_and_impossible_dates_are_refused() {
        for text in [
            "",
            "yesterday",
            "2026-12-12",
            "2026-12-12T03:38:40",
            "2026-12-12T03:38:40+00:00",
            "2026-12-12 03:38:40Z",
            "2026-12-12T03:38:40.Z",
            "2026-12-12T03:38:40.1aZ",
            "2026-13-01T00:00:00Z",
            "2026-02-29T00:00:00Z",
            "2026-04-31T00:00:00Z",
            "2026-12-12T24:00:00Z",
            "2026-12-12T23:60:00Z",
            "2026-12-12T23:59:60Z",
            "1969-12-31T23:59:59Z",
            "+026-12-12T03:38:40Z",
            "２０２６-12-12T03:38:40Z",
            "2026-1２-12T03:38:40Z",
        ] {
            assert_eq!(parse_millis(text), None, "{text}");
        }
        assert!(parse_millis("2024-02-29T00:00:00Z").is_some());
    }
}
