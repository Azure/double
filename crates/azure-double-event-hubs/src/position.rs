//! Where a receiver starts in a partition, and how far it has read.

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::log::{Event, Log};

/// The offsets `EventPosition.Earliest` and `EventPosition.Latest` name.
pub(crate) const START_OF_STREAM: &str = "-1";
const END_OF_STREAM: &str = "@latest";

/// The start that a selector filter names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Position {
    /// After the events the partition holds when the link attaches.
    Latest,
    /// At a sequence number.
    Sequence(i64),
    /// At the first event past an offset, or at it when inclusive.
    Offset { offset: i64, inclusive: bool },
    /// At the first event enqueued after a time in Unix milliseconds, or at it when inclusive.
    Enqueued { millis: i64, inclusive: bool },
}

impl Position {
    /// Reads the selector filter `selector`, as `AmqpFilter` writes it: `<annotation> > <value>` or
    /// `<annotation> >= <value>`, on the offset, the sequence number, or the enqueued time in Unix
    /// milliseconds. The offset `-1` is the start of the partition, and `@latest` the end of the
    /// events it already holds.
    pub(crate) fn parse(selector: &str) -> Option<Self> {
        let mut words = selector.split_whitespace();
        let (Some(name), Some(operator), Some(value), None) =
            (words.next(), words.next(), words.next(), words.next())
        else {
            return None;
        };
        let inclusive = match operator {
            ">" => false,
            ">=" => true,
            _ => return None,
        };
        let value = value.trim_matches('\'');
        match name {
            "amqp.annotation.x-opt-offset" => match value {
                START_OF_STREAM => Some(Self::Sequence(0)),
                END_OF_STREAM => Some(Self::Latest),
                number => Some(Self::Offset {
                    offset: number.parse().ok()?,
                    inclusive,
                }),
            },
            "amqp.annotation.x-opt-sequence-number" => {
                let number: i64 = value.parse().ok()?;
                let first = if inclusive {
                    number
                } else {
                    number.saturating_add(1)
                };
                Some(Self::Sequence(first.max(0)))
            }
            "amqp.annotation.x-opt-enqueued-time" => Some(Self::Enqueued {
                millis: value.parse().ok()?,
                inclusive,
            }),
            _ => None,
        }
    }

    /// Whether a receiver that starts here starts at `event` or before it.
    fn reaches(self, event: &Event) -> bool {
        let past = |value: i64, start: i64, inclusive: bool| {
            value > start || (inclusive && value == start)
        };
        match self {
            Self::Latest | Self::Sequence(_) => true,
            Self::Offset { offset, inclusive } => past(event.offset, offset, inclusive),
            Self::Enqueued { millis, inclusive } => {
                past(unix_millis(event.enqueued), millis, inclusive)
            }
        }
    }
}

/// How far a receiver has read: the sequence number it reads next, and the start that no event has
/// reached yet, when the receiver still waits for one.
pub(crate) struct Cursor {
    next: i64,
    start: Option<Position>,
}

impl Cursor {
    /// A receiver that starts at `position` in a partition that holds `log`.
    pub(crate) fn new(position: Position, log: &Log) -> Self {
        let (next, start) = match position {
            Position::Latest => (end(log), None),
            Position::Sequence(number) => (number, None),
            Position::Offset { .. } | Position::Enqueued { .. } => (0, Some(position)),
        };
        Self { next, start }
    }

    /// The next events of `log`, at most `limit` of them, which the receiver has then read.
    pub(crate) fn read(&mut self, log: &Log, limit: usize) -> Vec<Arc<Event>> {
        if let Some(start) = self.start {
            let Some(event) = from(log, self.next).find(|event| start.reaches(event)) else {
                self.next = self.next.max(end(log));
                return Vec::new();
            };
            self.next = event.sequence;
            self.start = None;
        }
        let ready: Vec<_> = from(log, self.next).take(limit).cloned().collect();
        if let Some(last) = ready.last() {
            self.next = last.sequence + 1;
        }
        ready
    }
}

/// The events of `log` from the sequence number `next` on.
fn from(log: &Log, next: i64) -> impl Iterator<Item = &Arc<Event>> {
    log.from(usize::try_from(next).unwrap_or(usize::MAX))
}

/// The sequence number of the event that `log` gets next.
fn end(log: &Log) -> i64 {
    log.last().map_or(0, |event| event.sequence + 1)
}

/// `time` in milliseconds since the Unix epoch.
pub(crate) fn unix_millis(time: SystemTime) -> i64 {
    time.duration_since(UNIX_EPOCH).map_or(0, |since| {
        i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::{Duration, UNIX_EPOCH};

    use super::{Cursor, Position};
    use crate::log::{Event, Log};

    fn log(count: u16) -> Log {
        let mut log = Log::default();
        for number in 0..count {
            log.push(Arc::new(Event {
                sequence: i64::from(number),
                offset: i64::from(number) * 10,
                enqueued: UNIX_EPOCH + Duration::from_secs(u64::from(number)),
                partition_key: None,
                bare: Arc::from([0; 10]),
            }));
        }
        log
    }

    fn read(cursor: &mut Cursor, log: &Log) -> Vec<i64> {
        let ready = cursor.read(log, 10);
        ready.iter().map(|event| event.sequence).collect()
    }

    #[test]
    fn a_selector_filter_names_where_a_receiver_starts() {
        let held = log(3);
        let at = |selector| {
            let mut cursor = Cursor::new(Position::parse(selector)?, &held);
            Some(read(&mut cursor, &held))
        };
        assert_eq!(at("amqp.annotation.x-opt-offset > -1"), Some(vec![0, 1, 2]));
        assert_eq!(at("amqp.annotation.x-opt-offset > @latest"), Some(vec![]));
        assert_eq!(at("amqp.annotation.x-opt-offset > 10"), Some(vec![2]));
        assert_eq!(at("amqp.annotation.x-opt-offset >= 10"), Some(vec![1, 2]));
        assert_eq!(
            at("amqp.annotation.x-opt-sequence-number > 0"),
            Some(vec![1, 2])
        );
        assert_eq!(
            at("amqp.annotation.x-opt-sequence-number >= 2"),
            Some(vec![2])
        );
        assert_eq!(
            at("amqp.annotation.x-opt-enqueued-time > 1000"),
            Some(vec![2])
        );
        assert_eq!(
            at("amqp.annotation.x-opt-enqueued-time >= 1000"),
            Some(vec![1, 2])
        );
        assert_eq!(at("amqp.annotation.x-opt-sequence-number < 2"), None);
        assert_eq!(at("amqp.annotation.x-opt-partition-key > 2"), None);
        assert_eq!(at("amqp.annotation.x-opt-offset > ten"), None);
    }

    #[test]
    fn the_largest_sequence_number_starts_past_every_event() {
        let selector = format!("amqp.annotation.x-opt-sequence-number > {}", i64::MAX);
        let position = Position::parse(&selector).expect("a position");
        assert_eq!(position, Position::Sequence(i64::MAX));
        assert_eq!(
            read(&mut Cursor::new(position, &log(3)), &log(3)),
            Vec::<i64>::new()
        );
    }

    #[test]
    fn a_receiver_that_starts_at_a_later_time_skips_the_events_before_it() {
        let position = Position::parse("amqp.annotation.x-opt-enqueued-time > 3000");
        let mut cursor = Cursor::new(position.expect("a position"), &log(2));
        assert_eq!(read(&mut cursor, &log(2)), Vec::<i64>::new());
        assert_eq!(read(&mut cursor, &log(4)), Vec::<i64>::new());
        assert_eq!(read(&mut cursor, &log(6)), [4, 5]);
        assert_eq!(read(&mut cursor, &log(6)), Vec::<i64>::new());
    }

    #[test]
    fn a_receiver_at_the_end_reads_what_arrives_after_it_attaches() {
        let position = Position::parse("amqp.annotation.x-opt-offset > @latest");
        let mut cursor = Cursor::new(position.expect("a position"), &log(2));
        assert_eq!(read(&mut cursor, &log(4)), [2, 3]);
        let mut empty = Cursor::new(Position::Latest, &log(0));
        assert_eq!(read(&mut empty, &log(1)), [0]);
    }

    #[test]
    fn a_read_takes_at_most_its_limit() {
        let mut cursor = Cursor::new(Position::Sequence(0), &log(3));
        assert_eq!(cursor.read(&log(3), 2).len(), 2);
        assert_eq!(read(&mut cursor, &log(3)), [2]);
    }
}
