//! Bounded LRU cache for decoded recording stills.

use std::collections::{HashMap, VecDeque};

/// A cached still is identified by its decode size and the requested movie time.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct Key {
    pub(super) px: u32,
    pub(super) requested_us: u64,
}

impl Key {
    pub(super) fn new(px: u32, requested_us: u64) -> Self {
        Self { px, requested_us }
    }
}

struct Entry<V> {
    value: V,
    bytes: usize,
}

/// A least-recently-used map bounded by both entry count and estimated bytes.
pub(super) struct Cache<V> {
    entries: HashMap<Key, Entry<V>>,
    order: VecDeque<Key>,
    bytes: usize,
    max_entries: usize,
    max_bytes: usize,
}

impl<V> Cache<V> {
    pub(super) fn new(max_entries: usize, max_bytes: usize) -> Self {
        Self {
            entries: HashMap::new(),
            order: VecDeque::new(),
            bytes: 0,
            max_entries,
            max_bytes,
        }
    }

    pub(super) fn contains(&self, key: Key) -> bool {
        self.entries.contains_key(&key)
    }

    pub(super) fn lookup(&self, key: Key) -> Option<&V> {
        self.entries.get(&key).map(|entry| &entry.value)
    }

    /// Marks `key` as most recently used when it is present.
    pub(super) fn touch(&mut self, key: Key) {
        let Some(position) = self.order.iter().position(|cached| *cached == key) else {
            return;
        };
        if let Some(key) = self.order.remove(position) {
            self.order.push_front(key);
        }
    }

    pub(super) fn insert(&mut self, key: Key, value: V, bytes: usize) {
        if let Some(old) = self.entries.remove(&key) {
            self.bytes = self.bytes.saturating_sub(old.bytes);
            if let Some(position) = self.order.iter().position(|cached| *cached == key) {
                self.order.remove(position);
            }
        }
        self.bytes = self.bytes.saturating_add(bytes);
        self.entries.insert(key, Entry { value, bytes });
        self.order.push_front(key);
        self.evict();
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = (Key, &V)> {
        self.entries.iter().map(|(&key, entry)| (key, &entry.value))
    }

    fn evict(&mut self) {
        while self.entries.len() > self.max_entries
            || (self.bytes > self.max_bytes && self.entries.len() > 1)
        {
            let Some(oldest) = self.order.pop_back() else {
                break;
            };
            if let Some(old) = self.entries.remove(&oldest) {
                self.bytes = self.bytes.saturating_sub(old.bytes);
            }
        }
    }

    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.entries.len()
    }

    #[cfg(test)]
    pub(super) fn bytes(&self) -> usize {
        self.bytes
    }
}
