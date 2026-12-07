//! Bounded run retention: 16 validations, 8 diffs, 4 schema generations.

use std::collections::{BTreeMap, VecDeque};

/// A bounded insertion-ordered map.
#[derive(Debug)]
pub struct RunStore<T> {
    entries: BTreeMap<String, T>,
    order: VecDeque<String>,
    capacity: usize,
}

impl<T> RunStore<T> {
    /// A store retaining at most `capacity` entries.
    pub fn new(capacity: usize) -> Self {
        Self {
            entries: BTreeMap::new(),
            order: VecDeque::new(),
            capacity: capacity.max(1),
        }
    }

    /// Inserts one run, evicting the oldest when full.
    pub fn insert(&mut self, id: String, value: T) {
        if let Some(slot) = self.entries.get_mut(&id) {
            *slot = value;
            return;
        }
        while self.order.len() >= self.capacity {
            if let Some(oldest) = self.order.pop_front() {
                self.entries.remove(&oldest);
            } else {
                break;
            }
        }
        self.order.push_back(id.clone());
        self.entries.insert(id, value);
    }

    /// Looks up a run; an evicted id answers `None` rather than a stale value.
    pub fn get(&self, id: &str) -> Option<&T> {
        self.entries.get(id)
    }

    /// The newest run, by insertion order.
    pub fn latest(&self) -> Option<&T> {
        self.order
            .iter()
            .next_back()
            .and_then(|id| self.entries.get(id))
    }
}

#[cfg(test)]
mod tests {
    use super::RunStore;

    #[test]
    fn the_oldest_run_is_evicted_and_answers_none() {
        let mut store = RunStore::new(2);
        store.insert("a".to_string(), 1);
        store.insert("b".to_string(), 2);
        store.insert("c".to_string(), 3);
        assert!(store.get("a").is_none());
        assert!(store.get("b").is_some());
        assert_eq!(store.get("c"), Some(&3));
        assert_eq!(store.latest(), Some(&3));
    }
}
