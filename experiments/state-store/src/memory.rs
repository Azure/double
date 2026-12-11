//! In-memory state: an immutable map behind an atomic pointer. A write copies the map and
//! publishes the copy with a compare-and-swap, retrying when another write published first.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use arc_swap::ArcSwap;

use crate::{Session, Store, decode};

type Map = BTreeMap<Arc<str>, Arc<[u8]>>;

pub struct MemoryStore {
    root: Arc<ArcSwap<Map>>,
}

pub struct MemorySession {
    root: Arc<ArcSwap<Map>>,
}

impl Store for MemoryStore {
    type Session = MemorySession;
    const NAME: &'static str = "memory";

    fn create(_dir: &Path, _name: &str) -> Self {
        Self {
            root: Arc::new(ArcSwap::from_pointee(Map::new())),
        }
    }

    fn session(&self) -> MemorySession {
        MemorySession {
            root: Arc::clone(&self.root),
        }
    }
}

impl MemorySession {
    fn update(&self, change: impl Fn(&mut Map)) {
        loop {
            let current = self.root.load_full();
            let mut next = Map::clone(&current);
            change(&mut next);
            let previous = self.root.compare_and_swap(&current, Arc::new(next));
            if Arc::ptr_eq(&previous, &current) {
                return;
            }
        }
    }
}

impl Session for MemorySession {
    type Snapshot = Arc<Map>;

    fn load(&mut self, entries: &[(String, Vec<u8>)]) {
        let map = entries
            .iter()
            .map(|(k, v)| (Arc::from(k.as_str()), Arc::from(v.as_slice())));
        self.root.store(Arc::new(map.collect()));
    }

    fn put(&mut self, key: &str, value: &[u8]) {
        let (key, value): (Arc<str>, Arc<[u8]>) = (Arc::from(key), Arc::from(value));
        self.update(|map| {
            map.insert(Arc::clone(&key), Arc::clone(&value));
        });
    }

    fn get(&mut self, key: &str) -> Option<usize> {
        self.root.load().get(key).map(|value| value.len())
    }

    fn transfer(&mut self, from: &str, to: &str, amount: i64) {
        self.update(|map| {
            let debit = decode(&map[from]) - amount;
            let credit = decode(&map[to]) + amount;
            map.insert(Arc::from(from), Arc::from(debit.to_le_bytes().as_slice()));
            map.insert(Arc::from(to), Arc::from(credit.to_le_bytes().as_slice()));
        });
    }

    fn snapshot(&mut self) -> Arc<Map> {
        self.root.load_full()
    }

    fn snapshot_sum(snapshot: &Arc<Map>) -> i64 {
        snapshot.values().map(|value| decode(value)).sum()
    }

    fn key_by_key_sum(&mut self, keys: &[String]) -> i64 {
        keys.iter()
            .map(|key| decode(&self.root.load()[key.as_str()]))
            .sum()
    }

    fn restore(&mut self, snapshot: &Arc<Map>) {
        self.root.store(Arc::clone(snapshot));
    }

    fn reset(&mut self) {
        self.root.store(Arc::new(Map::new()));
    }

    fn keys(&mut self) -> Vec<String> {
        self.root.load().keys().map(ToString::to_string).collect()
    }
}
