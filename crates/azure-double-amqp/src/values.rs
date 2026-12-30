//! Protocol values that a service builds from its own: errors, refusals, and timestamps.

use std::time::{SystemTime, UNIX_EPOCH};

use fe2o3_amqp_types::definitions::{Error, ErrorCondition};
use fe2o3_amqp_types::messaging::{Outcome, Rejected};
use fe2o3_amqp_types::primitives::Timestamp;

/// An error with `condition` and `description`.
#[must_use]
pub fn error(condition: impl Into<ErrorCondition>, description: &str) -> Error {
    Error::new(condition, Some(description.to_owned()), None)
}

/// The outcome that rejects a delivery with `error`.
#[must_use]
pub const fn rejected(error: Error) -> Outcome {
    Outcome::Rejected(Rejected { error: Some(error) })
}

/// The description of the error for `entity`, a path that starts with its namespace, when it
/// doesn't exist. The released .NET clients recognize it.
#[must_use]
pub fn missing_entity(entity: &str) -> String {
    format!("The messaging entity '{entity}' could not be found.")
}

/// The timestamp of `time`, in whole milliseconds. A time before 1970 gives 0.
#[must_use]
pub fn timestamp(time: SystemTime) -> Timestamp {
    let millis = time.duration_since(UNIX_EPOCH).map_or(0, |since| {
        i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
    });
    Timestamp::from_milliseconds(millis)
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, UNIX_EPOCH};

    use super::timestamp;

    #[test]
    fn a_timestamp_counts_whole_milliseconds_from_1970() {
        let after = UNIX_EPOCH + Duration::from_micros(1_500_900);
        assert_eq!(timestamp(after).milliseconds(), 1500);
        let before = UNIX_EPOCH - Duration::from_secs(1);
        assert_eq!(timestamp(before).milliseconds(), 0);
    }
}
