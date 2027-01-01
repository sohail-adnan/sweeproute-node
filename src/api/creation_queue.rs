//! Bounded waiting queue for API-key invoice creation (clause C43).
//!
//! The shared-core creation limiter (`RateLimiter`, core CORE-8)
//! refuses instantly once a key's fixed window is full, and the
//! refused creation was lost: in the 1 vCPU / 1 GB load proof a
//! 100 rps burst earned 285 such refusals. This queue smooths the
//! burst without raising the ceiling: a refused creation takes a
//! ticket for its key and waits, in ticket order, for the next
//! window slot, up to a bounded wait. The limiter math stays the
//! only policy — this module owns no counts of its own, it only
//! orders the callers of `allow` and reads the core wait report
//! (`retry_after_secs`) for its sleeps and for the `Retry-After`
//! value on a refusal.
//!
//! Bounds, all from central config (`CREATION_WAIT_*`): the longest
//! wait, the most waiters per key, and the most waiters overall.
//! Past a cap, or past the wait, the creation is refused at once
//! with the core-reported seconds to the next slot. Only the
//! API-key invoice-creation path waits; every other limited path
//! (setup, refresh, and the sensitive-auth limiter above all) keeps
//! the hard refusal it has today.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use sweeproute_core::ratelimit::RateLimiter;
use tokio::sync::Notify;

pub struct CreationWaitQueue {
    max_wait: Duration,
    per_key_cap: usize,
    global_cap: usize,
    inner: Mutex<QueueInner>,
    changed: Notify,
}

#[derive(Default)]
struct QueueInner {
    global_waiting: usize,
    keys: HashMap<String, KeyQueue>,
}

/// One key's line: tickets are handed out in arrival order and
/// `serving` is the ticket currently allowed to try the limiter, so
/// grants follow the order the creations arrived in.
#[derive(Default)]
struct KeyQueue {
    waiting: usize,
    next_ticket: u64,
    serving: u64,
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn try_allow(limiter: &Arc<Mutex<RateLimiter>>, key: &str) -> bool {
    limiter.lock().is_ok_and(|mut rl| rl.allow(key, now_secs()))
}

/// The core-reported seconds until the key's next slot, at least 1:
/// a refusal always names a positive wait.
fn retry_after(limiter: &Arc<Mutex<RateLimiter>>, key: &str) -> u64 {
    limiter
        .lock()
        .map_or(0, |rl| rl.retry_after_secs(key, now_secs()))
        .max(1)
}

impl CreationWaitQueue {
    pub fn new(max_wait: Duration, per_key_cap: usize, global_cap: usize) -> Self {
        Self {
            max_wait,
            per_key_cap: per_key_cap.max(1),
            global_cap: global_cap.max(1),
            inner: Mutex::new(QueueInner::default()),
            changed: Notify::new(),
        }
    }

    /// A queue that never waits: every creation is decided by one
    /// limiter call, exactly the behaviour before this packet. The
    /// refusal still carries the core wait report. Test states use
    /// it as their default; production builds the queue from
    /// central config in `main`.
    #[cfg(test)]
    pub fn disabled() -> Self {
        Self::new(Duration::ZERO, 1, 1)
    }

    /// Whether this queue ever waits. A queue that never waits
    /// (longest wait of zero) is the pre-queue configuration: its
    /// refusals are the plain 429 with no `Retry-After` header, so
    /// the wire behaviour is byte-for-byte what it was before this
    /// packet.
    pub fn waits(&self) -> bool {
        !self.max_wait.is_zero()
    }

    fn lock_inner(&self) -> std::sync::MutexGuard<'_, QueueInner> {
        self.inner.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Acquire one creation slot for `key` from `limiter`, waiting
    /// in ticket order when the current window is full. `Ok(())`
    /// means the limiter counted the creation; `Err(secs)` is a
    /// refusal whose `Retry-After` value is `secs` (whole seconds,
    /// at least 1).
    pub async fn acquire(&self, limiter: &Arc<Mutex<RateLimiter>>, key: &str) -> Result<(), u64> {
        if self.max_wait.is_zero() {
            return if try_allow(limiter, key) {
                Ok(())
            } else {
                Err(retry_after(limiter, key))
            };
        }
        let deadline = Instant::now() + self.max_wait;
        // Fast path: no line for this key, one direct limiter call.
        // A key with a line skips the fast path and joins the line,
        // so a waited grant is never jumped by a later arrival.
        let has_line = self.lock_inner().keys.contains_key(key);
        if !has_line && try_allow(limiter, key) {
            return Ok(());
        }
        // Take a ticket for the key. Past either waiting cap the
        // creation refuses at once instead of joining the line.
        let ticket = {
            let mut inner = self.lock_inner();
            if inner.global_waiting >= self.global_cap {
                return Err(retry_after(limiter, key));
            }
            let entry = inner.keys.entry(key.to_string()).or_default();
            if entry.waiting >= self.per_key_cap {
                return Err(retry_after(limiter, key));
            }
            let ticket = entry.next_ticket;
            entry.next_ticket += 1;
            entry.waiting += 1;
            inner.global_waiting += 1;
            ticket
        };
        loop {
            // Register the wakeup before checking state, so a grant
            // or a passed turn between the check and the wait is
            // never lost.
            let notified = self.changed.notified();
            tokio::pin!(notified);
            let _ = notified.as_mut().enable();
            let is_serving = self
                .lock_inner()
                .keys
                .get(key)
                .is_some_and(|k| k.serving == ticket);
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                self.finish(key, ticket);
                return Err(retry_after(limiter, key));
            }
            if is_serving {
                if try_allow(limiter, key) {
                    self.finish(key, ticket);
                    return Ok(());
                }
                // The window is still full: sleep until it ends
                // (the core wait report) or the deadline, whichever
                // comes first. A passed turn wakes us sooner.
                let window_wait = Duration::from_secs(retry_after(limiter, key));
                tokio::select! {
                    () = notified => {}
                    () = tokio::time::sleep(window_wait.min(remaining)) => {}
                }
            } else {
                // Not our turn: only a finished waiter ahead of us
                // (or our own deadline) can change that.
                tokio::select! {
                    () = notified => {}
                    () = tokio::time::sleep(remaining) => {}
                }
            }
        }
    }

    /// Take the waiter out of the line. The serving ticket passes to
    /// the next waiter, and an empty key entry is removed so
    /// attacker-chosen keys cannot grow the map without bound.
    fn finish(&self, key: &str, ticket: u64) {
        {
            let mut inner = self.lock_inner();
            inner.global_waiting = inner.global_waiting.saturating_sub(1);
            if let Some(entry) = inner.keys.get_mut(key) {
                entry.waiting = entry.waiting.saturating_sub(1);
                if entry.serving == ticket {
                    entry.serving += 1;
                }
                if entry.waiting == 0 {
                    inner.keys.remove(key);
                }
            }
        }
        self.changed.notify_waiters();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn limiter(limit: u32, window_secs: u64) -> Arc<Mutex<RateLimiter>> {
        Arc::new(Mutex::new(RateLimiter::new(limit, window_secs)))
    }

    /// A burst of 90 creations inside one minute against one key,
    /// at test scale (60 slots per 2-second window): the first 60
    /// pass at once, the other 30 wait for the rollover and all 90
    /// succeed inside the 5-second deadline.
    #[tokio::test]
    async fn burst_of_90_in_a_minute_all_succeed_within_deadline() {
        let queue = Arc::new(CreationWaitQueue::new(Duration::from_secs(5), 100, 1000));
        let limiter = limiter(60, 2);
        let started = Instant::now();
        let mut handles = Vec::new();
        for _ in 0..90 {
            let queue = Arc::clone(&queue);
            let limiter = Arc::clone(&limiter);
            handles.push(tokio::spawn(async move {
                queue.acquire(&limiter, "apikey:burst").await
            }));
        }
        for handle in handles {
            assert_eq!(handle.await.expect("task"), Ok(()));
        }
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    /// A sustained flood past the caps: the window's slots go first,
    /// the per-key waiting cap fills, and every further creation is
    /// refused at once with a `Retry-After` inside the window. The
    /// queued waiter also refuses once its wait runs out, with the
    /// core-reported remainder.
    #[tokio::test]
    async fn flood_past_caps_refuses_with_retry_after() {
        let queue = Arc::new(CreationWaitQueue::new(Duration::from_millis(300), 1, 10));
        let limiter = limiter(2, 60);
        // The window's two slots.
        assert_eq!(queue.acquire(&limiter, "apikey:flood").await, Ok(()));
        assert_eq!(queue.acquire(&limiter, "apikey:flood").await, Ok(()));
        // One waiter may queue (per-key cap 1)...
        let queued = {
            let queue = Arc::clone(&queue);
            let limiter = Arc::clone(&limiter);
            tokio::spawn(async move { queue.acquire(&limiter, "apikey:flood").await })
        };
        // ...and while it waits, the next creation is refused at
        // once: the cap is full. (Give the spawned waiter a moment
        // to take its ticket first.)
        tokio::time::sleep(Duration::from_millis(50)).await;
        let refused = queue.acquire(&limiter, "apikey:flood").await;
        let secs = refused.expect_err("cap full must refuse");
        assert!((1..=60).contains(&secs), "retry-after {secs} in window");
        // The queued waiter runs out of wait and refuses too, with
        // the core-reported remainder of the same window.
        let queued_result = queued.await.expect("task");
        let queued_secs = queued_result.expect_err("queued waiter must refuse");
        assert!((1..=60).contains(&queued_secs));
    }

    /// With waiting disabled the queue is the old hard refusal, in
    /// the same call: no sleep, and the refusal carries the exact
    /// core wait report for the window.
    #[tokio::test]
    async fn disabled_queue_refuses_at_once_with_wait_report() {
        let queue = CreationWaitQueue::disabled();
        let limiter = limiter(1, 60);
        assert_eq!(queue.acquire(&limiter, "apikey:off").await, Ok(()));
        let started = Instant::now();
        let secs = queue
            .acquire(&limiter, "apikey:off")
            .await
            .expect_err("full window must refuse");
        assert!(started.elapsed() < Duration::from_millis(100));
        let expected = limiter
            .lock()
            .expect("limiter")
            .retry_after_secs("apikey:off", now_secs());
        assert_eq!(secs, expected.max(1));
    }

    /// Build the queue exactly as `main` does: the wait cap comes
    /// from central config (`CREATION_WAIT_MAX_SECS`) through its
    /// typed accessor, never from a literal in this module.
    fn queue_from_config(raw: Option<&str>) -> CreationWaitQueue {
        let cfg = crate::config::Config {
            creation_wait_max_secs: raw.map(str::to_string),
            ..crate::config::Config::default()
        };
        CreationWaitQueue::new(
            Duration::from_secs(cfg.creation_wait_max_secs()),
            cfg.creation_wait_per_key_cap(),
            cfg.creation_wait_global_cap(),
        )
    }

    /// Wait-cap (i): the central-config default is the approved
    /// 20 seconds, and a creation queued under that cap succeeds
    /// when a slot frees inside it (here the 1-second window rolls
    /// over long before the cap).
    #[tokio::test]
    async fn waitcap_default_20s_queued_creation_succeeds_when_slot_frees() {
        assert_eq!(
            crate::config::Config::default().creation_wait_max_secs(),
            20
        );
        let queue = queue_from_config(None);
        let limiter = limiter(1, 1);
        assert_eq!(queue.acquire(&limiter, "apikey:waitcap").await, Ok(()));
        let started = Instant::now();
        assert_eq!(queue.acquire(&limiter, "apikey:waitcap").await, Ok(()));
        assert!(started.elapsed() < Duration::from_secs(20));
    }

    /// Wait-cap (ii): no slot frees inside the cap, so the queued
    /// creation is refused once the cap expires, with the same
    /// refusal shape as a plain limiter refusal: `Err(secs)` with
    /// the core-reported seconds to the next slot.
    #[tokio::test]
    async fn waitcap_refuses_after_cap_when_no_slot_frees() {
        let queue = queue_from_config(Some("1"));
        let limiter = limiter(1, 60);
        assert_eq!(queue.acquire(&limiter, "apikey:waitcap").await, Ok(()));
        let started = Instant::now();
        let secs = queue
            .acquire(&limiter, "apikey:waitcap")
            .await
            .expect_err("cap expiry must refuse");
        assert!(started.elapsed() >= Duration::from_secs(1));
        assert!(started.elapsed() < Duration::from_secs(10));
        assert!((1..=60).contains(&secs), "retry-after {secs} in window");
    }

    /// Wait-cap (iii): the cap is read from central config — the
    /// same 2-second window refuses under a 1-second configured
    /// cap and succeeds under the 20-second default, so changing
    /// the config value changes the queue's behaviour.
    #[tokio::test]
    async fn waitcap_changed_config_value_changes_behaviour() {
        let short = queue_from_config(Some("1"));
        let short_limiter = limiter(1, 2);
        assert_eq!(short.acquire(&short_limiter, "apikey:cfg").await, Ok(()));
        assert!(short.acquire(&short_limiter, "apikey:cfg").await.is_err());
        let long = queue_from_config(None);
        let long_limiter = limiter(1, 2);
        assert_eq!(long.acquire(&long_limiter, "apikey:cfg").await, Ok(()));
        assert_eq!(long.acquire(&long_limiter, "apikey:cfg").await, Ok(()));
    }

    /// Wait-cap (iv): the limiter ceiling is untouched by the
    /// queue — 60 creations pass inside the minute, and the 61st
    /// cannot create, queued or not: it waits out its cap and is
    /// refused, and further queued attempts refuse the same way.
    #[tokio::test]
    async fn waitcap_ceiling_unchanged_61st_creation_cannot_create() {
        let queue = CreationWaitQueue::new(Duration::from_millis(200), 100, 1000);
        let limiter = limiter(60, 60);
        for _ in 0..60 {
            assert_eq!(queue.acquire(&limiter, "apikey:ceiling").await, Ok(()));
        }
        for _ in 0..3 {
            let secs = queue
                .acquire(&limiter, "apikey:ceiling")
                .await
                .expect_err("61st creation inside the minute must refuse");
            assert!((1..=60).contains(&secs), "retry-after {secs} in window");
        }
    }

    /// The global cap bounds the whole line: with every waiting
    /// slot taken by other keys' waiters, a creation whose own
    /// window is full refuses at once instead of queueing.
    #[tokio::test]
    async fn global_cap_refuses_when_line_is_full() {
        let queue = Arc::new(CreationWaitQueue::new(Duration::from_millis(300), 100, 2));
        let limiter = limiter(1, 60);
        // Fill both keys' windows (one slot each).
        assert_eq!(queue.acquire(&limiter, "apikey:a").await, Ok(()));
        assert_eq!(queue.acquire(&limiter, "apikey:b").await, Ok(()));
        // Both keys queue a waiter: the global line (cap 2) is full.
        let mut waiters = Vec::new();
        for key in ["apikey:a", "apikey:b"] {
            let queue = Arc::clone(&queue);
            let limiter = Arc::clone(&limiter);
            waiters.push(tokio::spawn(
                async move { queue.acquire(&limiter, key).await },
            ));
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
        // A third creation for a full window cannot join the line.
        let secs = queue
            .acquire(&limiter, "apikey:a")
            .await
            .expect_err("global cap must refuse");
        assert!((1..=60).contains(&secs));
        for waiter in waiters {
            assert!(waiter.await.expect("task").is_err());
        }
    }
}
