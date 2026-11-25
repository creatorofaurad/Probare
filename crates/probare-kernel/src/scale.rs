//! Kernel-scale verification cache & memory GC manager (40M LoC / 64-core target).

use std::collections::{HashMap, VecDeque};

/// Content-addressed verification cache key: `(fn_hash, policy_hash, solver_version)`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CacheKey {
    pub fn_hash: [u8; 32],
    pub policy_hash: [u8; 32],
    pub solver_version: String,
}

/// Scale manager with bounded FIFO-evicted SMT verdict cache.
#[derive(Debug, Clone, Default)]
pub struct ScaleManager {
    pub cache: HashMap<CacheKey, String>,
    pub cores: usize,
    order: VecDeque<CacheKey>,
}

impl ScaleManager {
    /// New manager targeting 64-core parallel verification.
    pub fn new() -> ScaleManager {
        ScaleManager {
            cache: HashMap::new(),
            cores: 64,
            order: VecDeque::new(),
        }
    }

    /// Compute a canonical content-addressed cache key using `probare_core::sha256`.
    pub fn key(fn_src: &str, policy: &str, version: &str) -> CacheKey {
        CacheKey {
            fn_hash: probare_core::sha256(fn_src.as_bytes()),
            policy_hash: probare_core::sha256(policy.as_bytes()),
            solver_version: version.into(),
        }
    }

    /// Return cached verdict on hit, or compute, cache, and return on miss.
    pub fn get_or_compute(&mut self, k: CacheKey, compute: &dyn Fn() -> String) -> String {
        if let Some(v) = self.cache.get(&k) {
            return v.clone();
        }
        let v = compute();
        self.order.push_back(k.clone());
        self.cache.insert(k, v.clone());
        v
    }

    /// Evict oldest cache entries until `self.cache.len() <= max_entries`.
    pub fn gc(&mut self, max_entries: usize) {
        while self.cache.len() > max_entries {
            if let Some(k) = self.order.pop_front() {
                self.cache.remove(&k);
            } else if let Some(k) = self.cache.keys().next().cloned() {
                self.cache.remove(&k);
            } else {
                break;
            }
        }
    }
}
