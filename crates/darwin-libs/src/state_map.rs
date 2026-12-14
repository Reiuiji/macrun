//! Lazily-initialized, poison-resilient global side-table containers (`StateMap` and `StateSet`).
//!
//! Replaces `Mutex<Option<HashMap<K, V>>>` / `Mutex<Option<HashSet<T>>>` boilerplate across
//! runtime shims so call sites do not need `.unwrap()`, `.get_or_insert_with(HashMap::new)`,
//! or `.as_ref().and_then(...)` indirection.

use std::collections::{HashMap, HashSet};
use std::sync::{LazyLock, Mutex, MutexGuard};

fn init_state_map<K, V>() -> Mutex<HashMap<K, V>> {
    Mutex::new(HashMap::new())
}

fn init_state_set<T>() -> Mutex<HashSet<T>> {
    Mutex::new(HashSet::new())
}

/// Thread-safe, lazily-initialized `HashMap<K, V>` global side-table.
pub(crate) struct StateMap<K, V>(LazyLock<Mutex<HashMap<K, V>>>);

impl<K, V> StateMap<K, V> {
    #[inline]
    pub(crate) const fn new() -> Self {
        Self(LazyLock::new(init_state_map::<K, V>))
    }

    #[inline]
    pub(crate) fn lock(&self) -> MutexGuard<'_, HashMap<K, V>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    #[inline]
    pub(crate) fn with<R>(&self, f: impl FnOnce(&HashMap<K, V>) -> R) -> R {
        let guard = self.lock();
        f(&guard)
    }

    #[inline]
    pub(crate) fn with_mut<R>(&self, f: impl FnOnce(&mut HashMap<K, V>) -> R) -> R {
        let mut guard = self.lock();
        f(&mut guard)
    }
}

/// Thread-safe, lazily-initialized `HashSet<T>` global side-table.
pub(crate) struct StateSet<T>(LazyLock<Mutex<HashSet<T>>>);

impl<T> StateSet<T> {
    #[inline]
    pub(crate) const fn new() -> Self {
        Self(LazyLock::new(init_state_set::<T>))
    }

    #[inline]
    pub(crate) fn lock(&self) -> MutexGuard<'_, HashSet<T>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    #[inline]
    #[allow(dead_code)]
    pub(crate) fn with<R>(&self, f: impl FnOnce(&HashSet<T>) -> R) -> R {
        let guard = self.lock();
        f(&guard)
    }

    #[inline]
    #[allow(dead_code)]
    pub(crate) fn with_mut<R>(&self, f: impl FnOnce(&mut HashSet<T>) -> R) -> R {
        let mut guard = self.lock();
        f(&mut guard)
    }
}
