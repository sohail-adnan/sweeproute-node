//! In-memory cache boundary (moka), feature `cache`, off by default.
//!
//! Non-money data only: never cache balances, fees owed, or secrets here;
//! the database/core remain the source of truth. Every namespace has a
//! bounded capacity plus time-to-live (TTL) and time-to-idle (TTI), all
//! wired into the moka builder. Lock poisoning is recovered loudly
//! (warn + `into_inner`) instead of silently dropping reads/writes: the
//! cache holds no money truth, so recovering is safe and visible.

use moka::sync::Cache;
use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::Duration;

#[derive(Debug, Default, Clone, Copy)]
pub struct NamespaceMetrics {
    pub hits: usize,
    pub misses: usize,
    pub evictions: usize,
    pub size: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Namespace {
    Config,
    Policy,
    Fee,
    QrSvg,
    Custom(&'static str),
}

#[derive(Debug, Clone, Copy)]
struct NsConfig {
    capacity: u64,
    ttl: Duration,
    tti: Duration,
}

fn default_config(ns: Namespace) -> NsConfig {
    // TTI never exceeds TTL: an entry idle longer than its TTL is gone
    // by TTL anyway, so a larger TTI would be dead configuration.
    let (capacity, ttl_secs, tti_secs) = match ns {
        Namespace::Config => (200, 3600, 1800),
        Namespace::Policy | Namespace::Fee => (200, 86400, 3600),
        Namespace::QrSvg => (200, 300, 120),
        Namespace::Custom(_) => (200, 300, 120),
    };
    NsConfig {
        capacity,
        ttl: Duration::from_secs(ttl_secs),
        tti: Duration::from_secs(tti_secs),
    }
}

fn build_cache(cfg: NsConfig) -> Cache<String, Vec<u8>> {
    Cache::builder()
        .max_capacity(cfg.capacity)
        .time_to_live(cfg.ttl)
        .time_to_idle(cfg.tti)
        .build()
}

struct InnerCache {
    caches: HashMap<Namespace, Cache<String, Vec<u8>>>,
}

impl InnerCache {
    fn new() -> Self {
        let mut caches = HashMap::new();
        for ns in [
            Namespace::Config,
            Namespace::Policy,
            Namespace::Fee,
            Namespace::QrSvg,
        ] {
            caches.insert(ns, build_cache(default_config(ns)));
        }
        InnerCache { caches }
    }

    fn cache_for(&mut self, ns: Namespace) -> &Cache<String, Vec<u8>> {
        if !self.caches.contains_key(&ns) {
            self.caches.insert(ns, build_cache(default_config(ns)));
        }
        // Present by construction above; fall back to a fresh lookup
        // without panicking if that invariant ever breaks.
        match self.caches.get(&ns) {
            Some(c) => c,
            None => unreachable_cache(),
        }
    }
}

fn unreachable_cache() -> &'static Cache<String, Vec<u8>> {
    static EMPTY: OnceLock<Cache<String, Vec<u8>>> = OnceLock::new();
    tracing::error!("cache namespace missing after insert; serving empty cache");
    EMPTY.get_or_init(|| build_cache(default_config(Namespace::Custom("empty"))))
}

static CACHE: OnceLock<Mutex<InnerCache>> = OnceLock::new();
static NAMESPACE_METRICS: OnceLock<Mutex<HashMap<Namespace, NamespaceMetrics>>> = OnceLock::new();

/// Lock, recovering from poisoning with a warning instead of silently
/// failing. Safe here: cached values are never money truth.
fn lock<'a, T>(mutex: &'a Mutex<T>, what: &str) -> MutexGuard<'a, T> {
    match mutex.lock() {
        Ok(guard) => guard,
        Err(poisoned) => {
            tracing::warn!(what, "cache lock poisoned; recovering guard");
            poisoned.into_inner()
        }
    }
}

fn cache_mutex() -> &'static Mutex<InnerCache> {
    CACHE.get_or_init(|| Mutex::new(InnerCache::new()))
}

fn metrics_mutex() -> &'static Mutex<HashMap<Namespace, NamespaceMetrics>> {
    NAMESPACE_METRICS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Called once at startup when the `cache` feature is enabled
/// (see `main`). Accessors also initialise lazily, so a read/write
/// before startup init is never silently dropped.
pub fn init_cache() {
    let guard = lock(cache_mutex(), "cache");
    let namespaces = guard.caches.len();
    drop(guard);
    let _ = metrics_mutex();
    tracing::info!(
        namespaces,
        "memory cache initialised (moka, TTL/TTI bounded)"
    );
}

fn bump(ns: Namespace, f: impl FnOnce(&mut NamespaceMetrics)) {
    let mut metrics = lock(metrics_mutex(), "cache metrics");
    f(metrics.entry(ns).or_default());
}

#[cfg(test)]
pub fn metrics(ns: Namespace) -> NamespaceMetrics {
    let metrics = lock(metrics_mutex(), "cache metrics");
    metrics.get(&ns).copied().unwrap_or_default()
}

pub fn get(ns: Namespace, key: &str) -> Option<Vec<u8>> {
    let value = {
        let mut guard = lock(cache_mutex(), "cache");
        guard.cache_for(ns).get(key)
    };
    if value.is_some() {
        bump(ns, |m| m.hits += 1);
    } else {
        bump(ns, |m| m.misses += 1);
    }
    value
}

/// Insert is not a hit: hit/miss counters move only in `get`.
pub fn insert(ns: Namespace, key: &str, value: Vec<u8>) {
    let size = {
        let mut guard = lock(cache_mutex(), "cache");
        let cache = guard.cache_for(ns).clone();
        cache.insert(key.to_string(), value);
        cache.run_pending_tasks();
        usize::try_from(cache.entry_count()).unwrap_or(usize::MAX)
    };
    bump(ns, |m| m.size = size);
}

/// Actually clear the namespace, then count the eviction.
pub fn invalidate_ns(ns: Namespace) {
    {
        let mut guard = lock(cache_mutex(), "cache");
        let cache = guard.cache_for(ns).clone();
        cache.invalidate_all();
        cache.run_pending_tasks();
    }
    bump(ns, |m| {
        m.evictions += 1;
        m.size = 0;
    });
}

/// Rebuild the namespace cache with the new capacity/TTL/TTI wired
/// into the builder. Existing entries are dropped.
#[cfg(test)]
pub fn set_config(ns: Namespace, capacity: u64, ttl: Duration, tti: Duration) {
    let cfg = NsConfig { capacity, ttl, tti };
    let mut guard = lock(cache_mutex(), "cache");
    guard.caches.insert(ns, build_cache(cfg));
    drop(guard);
    bump(ns, |m| m.size = 0);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration as StdDuration;

    // Each test uses its own Custom namespace: the cache is global and
    // tests run in parallel, so shared namespaces would race counters.
    #[test]
    fn invalidate_ns_actually_clears() {
        let ns = Namespace::Custom("t-invalidate");
        insert(ns, "k", vec![42]);
        assert_eq!(get(ns, "k"), Some(vec![42]));
        invalidate_ns(ns);
        assert_eq!(get(ns, "k"), None, "invalidate must clear entries");
        assert!(metrics(ns).evictions >= 1);
        assert_eq!(metrics(ns).size, 0);
    }

    #[test]
    fn insert_is_not_a_hit() {
        let ns = Namespace::Custom("t-insert-hit");
        insert(ns, "k", vec![1]);
        let m = metrics(ns);
        assert_eq!(m.hits, 0, "insert must not count as hit");
        assert_eq!(m.misses, 0);
        assert_eq!(get(ns, "k"), Some(vec![1]));
        assert_eq!(metrics(ns).hits, 1);
        assert_eq!(get(ns, "absent"), None);
        assert_eq!(metrics(ns).misses, 1);
    }

    #[test]
    fn ttl_expiry_is_wired() {
        let ns = Namespace::Custom("t-ttl");
        set_config(
            ns,
            10,
            StdDuration::from_millis(50),
            StdDuration::from_secs(60),
        );
        insert(ns, "k", vec![1]);
        assert_eq!(get(ns, "k"), Some(vec![1]));
        std::thread::sleep(StdDuration::from_millis(150));
        assert_eq!(get(ns, "k"), None, "entry must expire after TTL");
    }

    #[test]
    fn tti_expiry_is_wired() {
        let ns = Namespace::Custom("t-tti");
        set_config(
            ns,
            10,
            StdDuration::from_secs(60),
            StdDuration::from_millis(50),
        );
        insert(ns, "k", vec![2]);
        assert_eq!(get(ns, "k"), Some(vec![2]));
        std::thread::sleep(StdDuration::from_millis(150));
        assert_eq!(get(ns, "k"), None, "idle entry must expire after TTI");
    }

    #[test]
    fn bounded_eviction() {
        let ns = Namespace::Custom("t-bounded");
        set_config(
            ns,
            10,
            StdDuration::from_secs(60),
            StdDuration::from_secs(60),
        );
        for i in 0..50 {
            insert(ns, &format!("k-{i}"), vec![i as u8]);
        }
        assert!(
            metrics(ns).size <= 10,
            "size {} exceeds capacity 10",
            metrics(ns).size
        );
    }

    #[test]
    fn poisoned_lock_recovers_instead_of_silent_failure() {
        let ns = Namespace::Custom("t-poison");
        insert(ns, "k", vec![7]);
        // Poison the metrics lock, then prove reads still work and
        // counters still move (recovery, not silent drop).
        let handle = std::thread::spawn(|| {
            let _guard = lock(metrics_mutex(), "cache metrics");
            panic!("poison on purpose");
        });
        assert!(handle.join().is_err());
        assert_eq!(get(ns, "k"), Some(vec![7]));
        assert!(metrics(ns).hits >= 1, "hit counted after poison recovery");
    }

    #[test]
    fn feature_off_dep() {
        let toml = std::fs::read_to_string("Cargo.toml").unwrap_or_default();
        assert!(toml.contains("cache ="), "cache feature declared");
        assert!(
            !toml.contains("default = [\"cache\""),
            "cache stays off by default"
        );
    }
}
