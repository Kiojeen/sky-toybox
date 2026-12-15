//! Tables from Vulkan handles to what is known about them.

use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};
use std::sync::{Mutex, MutexGuard, PoisonError};

/// Handles are addresses or counters, so one multiplication spreads them well enough.
#[derive(Clone, Copy, Default)]
pub struct Quick(u64);

impl Hasher for Quick {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.write_u64(u64::from(*b));
        }
    }

    fn write_u64(&mut self, v: u64) {
        let h = (self.0 ^ v).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        self.0 = h ^ (h >> 32);
    }
}

pub type Map<V> = HashMap<u64, V, BuildHasherDefault<Quick>>;

/// A lock that a panic elsewhere does not close for good.
pub fn held<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

const SHARDS: usize = 16;

/// A table in several parts, so the program's threads rarely wait for each other.
pub struct Table<V>([Mutex<Map<V>>; SHARDS]);

impl<V> Default for Table<V> {
    fn default() -> Self {
        Self(std::array::from_fn(|_| Mutex::default()))
    }
}

impl<V> Table<V> {
    /// The part that holds `key`.
    pub fn part(&self, key: u64) -> MutexGuard<'_, Map<V>> {
        let mut h = Quick::default();
        h.write_u64(key);
        held(&self.0[(h.finish() >> 8) as usize % SHARDS])
    }

    pub fn put(&self, key: u64, v: V) {
        self.part(key).insert(key, v);
    }

    pub fn take(&self, key: u64) -> Option<V> {
        self.part(key).remove(&key)
    }

    pub fn with<R>(&self, key: u64, f: impl FnOnce(&mut V) -> R) -> Option<R> {
        self.part(key).get_mut(&key).map(f)
    }

    pub fn clear(&self) {
        for p in &self.0 {
            let mut p = held(p);
            p.clear();
            p.shrink_to_fit();
        }
    }
}

impl<V: Clone> Table<V> {
    pub fn get(&self, key: u64) -> Option<V> {
        self.part(key).get(&key).cloned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_spread_over_the_parts() {
        let t = Table::default();
        for i in 0..4096u64 {
            t.put(0x7f00_0000_0000 + i * 64, i);
        }
        let most = t.0.iter().map(|p| held(p).len()).max().unwrap();
        assert!(most < 512, "{most} of 4096 in one part");
        assert_eq!(t.get(0x7f00_0000_0000 + 64), Some(1));
        assert_eq!(t.take(0x7f00_0000_0000 + 64), Some(1));
        assert_eq!(t.get(0x7f00_0000_0000 + 64), None);
    }
}
