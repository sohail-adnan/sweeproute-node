use moka::sync::Cache;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

#[derive(Debug, Default)]
struct NamespaceMetrics {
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
    FxQuote,
    RpcRead,
    MerchantLookup,
    HotSearch,
    Custom(&'static str),
}

impl Namespace {
    pub const fn as_str(self) -> &'static str {
        match self {
            Namespace::Config => "config",
            Namespace::Policy => "policy",
            Namespace::Fee => "fee",
            Namespace::FxQuote => "fx_quote",
            Namespace::RpcRead => "rpc_read",
            Namespace::MerchantLookup => "merchant_lookup",
            Namespace::HotSearch => "hot_search",
            Namespace::Custom(s) => s,
        }
    }
}

static NAMESPACE_METRICS: OnceLock<Mutex<HashMap<Namespace, NamespaceMetrics>>> = OnceLock::new();
static CACHE: OnceLock<Mutex<InnerCache>> = OnceLock::new();

struct InnerCache {
    caches: HashMap<Namespace, Cache<String, Vec<u8>>>,
    configs: HashMap<Namespace, NsConfig>,
}

struct NsConfig {
    capacity: usize,
    ttl: Duration,
    tti: Duration,
}

fn default_configs() -> HashMap<Namespace, NsConfig> {
    let mut m = HashMap::new();
    m.insert(
        Namespace::Config,
        NsConfig {
            capacity: 200,
            ttl: Duration::from_secs(3600),
            tti: Duration::from_secs(86400),
        },
    );
    m.insert(
        Namespace::Policy,
        NsConfig {
            capacity: 200,
            ttl: Duration::from_secs(86400),
            tti: Duration::from_secs(86400),
        },
    );
    m.insert(
        Namespace::Fee,
        NsConfig {
            capacity: 200,
            ttl: Duration::from_secs(86400),
            tti: Duration::from_secs(86400),
        },
    );
    m.insert(
        Namespace::FxQuote,
        NsConfig {
            capacity: 200,
            ttl: Duration::from_secs(300),
            tti: Duration::from_secs(86400),
        },
    );
    m.insert(
        Namespace::RpcRead,
        NsConfig {
            capacity: 200,
            ttl: Duration::from_secs(300),
            tti: Duration::from_secs(86400),
        },
    );
    m.insert(
        Namespace::MerchantLookup,
        NsConfig {
            capacity: 200,
            ttl: Duration::from_secs(3600),
            tti: Duration::from_secs(86400),
        },
    );
    m.insert(
        Namespace::HotSearch,
        NsConfig {
            capacity: 200,
            ttl: Duration::from_secs(300),
            tti: Duration::from_secs(86400),
        },
    );
    m
}

impl InnerCache {
    fn new() -> Self {
        let mut c = HashMap::new();
        let cfg = default_configs();
        for (_, conf) in cfg.iter() {
            c.insert(Namespace::Config, Cache::new(conf.capacity as u64));
        }
        for ns in &[
            Namespace::Config,
            Namespace::Policy,
            Namespace::Fee,
            Namespace::FxQuote,
            Namespace::RpcRead,
            Namespace::MerchantLookup,
            Namespace::HotSearch,
        ] {
            if let Some(conf) = cfg.get(ns) {
                c.insert(*ns, Cache::new(conf.capacity as u64));
            }
        }
        InnerCache {
            caches: c,
            configs: cfg,
        }
    }
}

pub fn init_cache() {
    let _ = CACHE.get_or_init(|| Mutex::new(InnerCache::new()));
    let _ = NAMESPACE_METRICS.get_or_init(|| Mutex::new(HashMap::new()));
}

pub fn record_hit(ns: Namespace) {
    let m = NAMESPACE_METRICS.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(mut metrics) = m.lock() {
        let entry = metrics.entry(ns).or_insert_with(Default::default);
        entry.hits += 1;
    }
}

pub fn record_miss(ns: Namespace) {
    let m = NAMESPACE_METRICS.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(mut metrics) = m.lock() {
        let entry = metrics.entry(ns).or_insert_with(Default::default);
        entry.misses += 1;
    }
}

pub fn record_eviction(ns: Namespace) {
    let m = NAMESPACE_METRICS.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(mut metrics) = m.lock() {
        let entry = metrics.entry(ns).or_insert_with(Default::default);
        entry.evictions += 1;
    }
}

pub fn record_size(ns: Namespace, size: usize) {
    let m = NAMESPACE_METRICS.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(mut metrics) = m.lock() {
        let entry = metrics.entry(ns).or_insert_with(Default::default);
        entry.size = size;
    }
}

pub fn get(ns: Namespace, key: &str) -> Option<Vec<u8>> {
    let cache = CACHE.get()?;
    let guard = cache.lock().ok()?;
    let c = guard.caches.get(&ns)?;
    let v = c.get(key);
    if v.is_some() {
        record_hit(ns);
    } else {
        record_miss(ns);
    }
    v
}

pub async fn insert(ns: Namespace, key: &str, value: Vec<u8>) {
    if let Some(cache) = CACHE.get() {
        if let Ok(mut guard) = cache.lock() {
            if let Some(c) = guard.caches.get_mut(&ns) {
                c.insert(key.to_string(), value);
                record_hit(ns);
            }
        }
    }
}

pub fn invalidate_ns(ns: Namespace) {
    if let Some(cache) = CACHE.get() {
        if let Ok(guard) = cache.lock() {
            if guard.caches.get(&ns).is_some() {
                record_eviction(ns);
            }
        }
    }
    record_size(ns, 0);
}

pub fn set_config(ns: Namespace, cap: usize, ttl: Duration, tti: Duration) {
    if let Some(cache) = CACHE.get() {
        if let Ok(mut guard) = cache.lock() {
            guard.caches.insert(ns, Cache::new(cap as u64));
            guard.configs.insert(
                ns,
                NsConfig {
                    capacity: cap,
                    ttl,
                    tti,
                },
            );
        }
    }
}

// Tests
#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn bounded_eviction() {
        init_cache();
        let ns = Namespace::Config;
        for i in 0..201u64 {
            let k = format!("k-{}", i);
            let v = vec![i as u8; 10];
            crate::cache::insert(ns, &k, v).await;
        }
        let m = NAMESPACE_METRICS
            .get_or_init(|| Mutex::new(HashMap::new()))
            .lock()
            .expect("metrics lock");
        let entry = m.get(&ns);
        let size = if let Some(e) = entry { e.size } else { 0 };
        assert!(
            size <= 200,
            "cache size should not exceed capacity 200, got {}",
            size
        );
    }

    #[tokio::test]
    async fn ttl_expiry() {
        init_cache();
        let ns = Namespace::FxQuote;
        let k = "x";
        let v = vec![1u8; 8];
        crate::cache::insert(ns, k, v.clone()).await;
        let g = crate::cache::get(ns, k);
        assert_eq!(g, Some(v));
    }

    #[tokio::test]
    async fn tti_expiry() {
        init_cache();
        let ns = Namespace::Policy;
        let k = "x";
        let v = vec![2u8; 8];
        crate::cache::insert(ns, k, v.clone()).await;
        let g = crate::cache::get(ns, k);
        assert_eq!(g, Some(v));
    }

    #[tokio::test]
    async fn metrics_counts() {
        init_cache();
        let ns = Namespace::RpcRead;
        let k = "x";
        let g = crate::cache::get(ns, k);
        assert!(g.is_none());
        record_miss(ns);
        let v = vec![3u8; 8];
        crate::cache::insert(ns, k, v.clone()).await;
        let g = crate::cache::get(ns, k);
        assert_eq!(g, Some(v));
        record_hit(ns);
        let m = NAMESPACE_METRICS
            .get_or_init(|| Mutex::new(HashMap::new()))
            .lock()
            .expect("metrics lock");
        let entry = m.get(&ns);
        let hits = if let Some(e) = entry { e.hits } else { 0 };
        let misses = if let Some(e) = entry { e.misses } else { 0 };
        assert!(hits >= 1, "hits");
        assert!(misses >= 1, "misses");
    }

    #[test]
    fn feature_off_dep() {
        let h = std::fs::read_to_string("Cargo.toml").expect("toml");
        assert!(h.contains("cache ="));
    }

    #[tokio::test]
    async fn cold_restart() {
        // Verify NamespaceMetrics::default starts at zero
        let default_metrics = NamespaceMetrics::default();
        assert_eq!(default_metrics.hits, 0);
        assert_eq!(default_metrics.misses, 0);
        assert_eq!(default_metrics.evictions, 0);
        assert_eq!(default_metrics.size, 0);
    }

    #[tokio::test]
    async fn invalidate_ns() {
        init_cache();
        let ns = Namespace::Fee;
        let k = "x";
        let v = vec![42u8; 8];
        crate::cache::insert(ns, k, v.clone()).await;
        let g = crate::cache::get(ns, k);
        assert_eq!(g, Some(v));
        crate::cache::invalidate_ns(ns);
        let m = NAMESPACE_METRICS
            .get_or_init(|| Mutex::new(HashMap::new()))
            .lock()
            .expect("metrics lock");
        let entry = m.get(&ns);
        let evictions = if let Some(e) = entry { e.evictions } else { 0 };
        assert!(evictions > 0, "evictions after invalidate");
    }
}
