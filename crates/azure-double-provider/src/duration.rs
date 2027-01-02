//! ISO 8601 durations, which Resource Manager documents use for locks and lifetimes.

use std::time::Duration;

/// Reads an ISO 8601 duration of whole hours, minutes and seconds, such as `PT30S` or `PT1M`.
#[must_use]
pub fn parse_duration(text: &str) -> Option<Duration> {
    let mut rest = text.strip_prefix("PT")?;
    if rest.is_empty() {
        return None;
    }
    let mut seconds = 0u64;
    for (unit, scale) in [('H', 3600), ('M', 60), ('S', 1)] {
        if let Some((number, after)) = rest.split_once(unit) {
            if number.is_empty() || !number.bytes().all(|byte| byte.is_ascii_digit()) {
                return None;
            }
            seconds = seconds.checked_add(number.parse::<u64>().ok()?.checked_mul(scale)?)?;
            rest = after;
        }
    }
    (rest.is_empty() && seconds > 0).then(|| Duration::from_secs(seconds))
}

/// Reads an ISO 8601 duration of whole days, hours, minutes and seconds, such as `P1DT2H` or
/// `PT90S`.
#[must_use]
pub fn parse_long_duration(text: &str) -> Option<Duration> {
    let rest = text.strip_prefix('P')?;
    let (days, time) = match rest.split_once('T') {
        Some((days, time)) => (days, Some(time)),
        None => (rest, None),
    };
    let mut seconds = 0u64;
    if !days.is_empty() {
        let days = days.strip_suffix('D')?;
        if days.is_empty() || !days.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        seconds = days.parse::<u64>().ok()?.checked_mul(86_400)?;
    }
    if let Some(time) = time {
        seconds = seconds.checked_add(parse_duration(&format!("PT{time}"))?.as_secs())?;
    }
    (seconds > 0).then(|| Duration::from_secs(seconds))
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{parse_duration, parse_long_duration};

    #[test]
    fn durations_read_hours_minutes_and_seconds() {
        assert_eq!(parse_duration("PT30S"), Some(Duration::from_secs(30)));
        assert_eq!(parse_duration("PT1M"), Some(Duration::from_secs(60)));
        assert_eq!(parse_duration("PT1H2M3S"), Some(Duration::from_secs(3723)));
        for invalid in ["", "PT", "30S", "PT0S", "PT1.5S", "PTXS", "PT1D"] {
            assert_eq!(parse_duration(invalid), None, "{invalid}");
        }
    }

    #[test]
    fn long_durations_also_read_days() {
        assert_eq!(parse_long_duration("P1D"), Some(Duration::from_hours(24)));
        assert_eq!(
            parse_long_duration("P1DT2H3M4S"),
            Some(Duration::from_secs(93_784))
        );
        assert_eq!(parse_long_duration("PT90S"), Some(Duration::from_secs(90)));
        for invalid in ["", "P", "PT", "1D", "P1.5D", "PXD", "P1H"] {
            assert_eq!(parse_long_duration(invalid), None, "{invalid}");
        }
    }
}
