//! The events of one partition, in versions that share what they have in common.

use std::sync::Arc;
use std::time::SystemTime;

/// The most entries in one node of the tree that holds a log. A larger node makes the tree lower
/// and each append copy more.
const FANOUT: usize = 32;

/// One event: its place in the partition, when it arrived, the partition key it was sent with,
/// and the bare message its sender sent.
pub(crate) struct Event {
    pub(crate) sequence: i64,
    pub(crate) offset: i64,
    pub(crate) enqueued: SystemTime,
    pub(crate) partition_key: Option<String>,
    pub(crate) bare: Arc<[u8]>,
}

/// The events of one partition, in the order they arrived, each at the index of its sequence
/// number. Reading leaves them in place.
///
/// A tree whose leaves are all at one depth holds the events. The versions of a log share its
/// nodes, so adding an event copies the few nodes on the path to it, at most [`FANOUT`] pointers
/// in each, however many events the log holds.
#[derive(Clone, Default)]
pub(crate) struct Log {
    root: Option<Arc<Node>>,
    len: usize,
    /// The most events that a tree of the root's height holds.
    capacity: usize,
}

#[derive(Clone)]
enum Node {
    Events(Vec<Arc<Event>>),
    Nodes(Vec<Arc<Node>>),
}

impl Node {
    /// Adds `event` at `index`, the first free place, to this node with room for `capacity` events.
    fn push(&mut self, capacity: usize, index: usize, event: Arc<Event>) {
        match self {
            Self::Events(events) => events.push(event),
            Self::Nodes(nodes) => {
                let span = capacity / FANOUT;
                let place = index / span % FANOUT;
                if place == nodes.len() {
                    nodes.push(Arc::new(if span == FANOUT {
                        Self::Events(Vec::new())
                    } else {
                        Self::Nodes(Vec::new())
                    }));
                }
                Arc::make_mut(&mut nodes[place]).push(span, index, event);
            }
        }
    }
}

impl Log {
    /// Adds `event` after the last one.
    pub(crate) fn push(&mut self, event: Arc<Event>) {
        let mut root = match self.root.take() {
            None => {
                self.capacity = FANOUT;
                Arc::new(Node::Events(Vec::new()))
            }
            Some(full) if self.len == self.capacity => {
                self.capacity *= FANOUT;
                Arc::new(Node::Nodes(vec![full]))
            }
            Some(root) => root,
        };
        Arc::make_mut(&mut root).push(self.capacity, self.len, event);
        self.root = Some(root);
        self.len += 1;
    }

    /// The event at `index`, when the log has one there.
    pub(crate) fn get(&self, index: usize) -> Option<&Arc<Event>> {
        if index >= self.len {
            return None;
        }
        let mut node = self.root.as_ref()?;
        let mut span = self.capacity;
        loop {
            match &**node {
                Node::Events(events) => return events.get(index % FANOUT),
                Node::Nodes(nodes) => {
                    span /= FANOUT;
                    node = nodes.get(index / span % FANOUT)?;
                }
            }
        }
    }

    /// The events from `index` on.
    pub(crate) fn from(&self, index: usize) -> impl Iterator<Item = &Arc<Event>> {
        (index..self.len).map_while(|index| self.get(index))
    }

    pub(crate) fn first(&self) -> Option<&Arc<Event>> {
        self.get(0)
    }

    pub(crate) fn last(&self) -> Option<&Arc<Event>> {
        self.get(self.len.checked_sub(1)?)
    }

    pub(crate) const fn is_empty(&self) -> bool {
        self.len == 0
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::UNIX_EPOCH;

    use super::{Event, FANOUT, Log};

    fn event(sequence: usize) -> Arc<Event> {
        Arc::new(Event {
            sequence: i64::try_from(sequence).unwrap(),
            offset: 0,
            enqueued: UNIX_EPOCH,
            partition_key: None,
            bare: Arc::from([]),
        })
    }

    fn sequences(log: &Log, from: usize) -> Vec<usize> {
        log.from(from)
            .map(|event| usize::try_from(event.sequence).unwrap())
            .collect()
    }

    #[test]
    fn a_log_keeps_its_events_in_order_as_its_tree_grows() {
        let mut log = Log::default();
        assert!(log.is_empty() && log.first().is_none() && log.last().is_none());
        let count = FANOUT * FANOUT * 2 + 1;
        for index in 0..count {
            log.push(event(index));
            assert_eq!(sequences(&log, index), [index]);
        }
        assert_eq!(sequences(&log, 0), (0..count).collect::<Vec<_>>());
        assert_eq!(sequences(&log, count - 2), [count - 2, count - 1]);
        assert_eq!(sequences(&log, count), [0_usize; 0]);
        assert_eq!(sequences(&log, usize::MAX), [0_usize; 0]);
        assert_eq!(log.first().map(|event| event.sequence), Some(0));
    }

    #[test]
    fn a_version_of_a_log_keeps_its_events_when_a_later_one_grows() {
        for held in [1, FANOUT - 1, FANOUT, FANOUT * FANOUT] {
            let mut before = Log::default();
            (0..held).for_each(|index| before.push(event(index)));
            let mut after = before.clone();
            after.push(event(held));
            assert_eq!(sequences(&before, 0), (0..held).collect::<Vec<_>>());
            assert_eq!(sequences(&after, 0), (0..=held).collect::<Vec<_>>());
            assert!(Arc::ptr_eq(before.get(0).unwrap(), after.get(0).unwrap()));
        }
    }
}
