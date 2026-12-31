use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Sliding-window rate limiter shared by login throttling and the
/// expensive-endpoint limits (marketplace fetch, assistant, exports,
/// evaluation, plugin actions). Keys are namespaced strings such as
/// `login:{ip}:{email}` or `export-create:{org}:{user}`.
///
/// The map is bounded: an attacker minting fresh keys (rotating
/// emails or addresses) must not be able to grow it without limit.
/// Expired queues are pruned opportunistically, and once the map is
/// at the cap the oldest-seen keys are dropped first.
const MAX_TRACKED_KEYS: usize = 50_000;
const PRUNE_THRESHOLD: usize = 10_000;

#[derive(Clone, Default)]
pub struct LoginRateLimiter {
    attempts: Arc<Mutex<HashMap<String, VecDeque<Instant>>>>,
}

fn prune_queue(queue: &mut VecDeque<Instant>, now: Instant, window: Duration) {
    while let Some(&front) = queue.front() {
        if now.duration_since(front) >= window {
            queue.pop_front();
        } else {
            break;
        }
    }
}

impl LoginRateLimiter {
    pub fn new() -> Self {
        Self::default()
    }

    /// Drop keys whose newest attempt is older than `window`, and if
    /// the map is still at the cap drop the keys with the oldest
    /// newest attempt. Called with the lock held.
    fn prune_map(map: &mut HashMap<String, VecDeque<Instant>>, now: Instant, window: Duration) {
        if map.len() < PRUNE_THRESHOLD {
            return;
        }
        map.retain(|_, queue| {
            prune_queue(queue, now, window);
            !queue.is_empty()
        });
        if map.len() >= MAX_TRACKED_KEYS {
            let mut by_newest: Vec<(Instant, String)> = map
                .iter()
                .filter_map(|(key, queue)| queue.back().map(|newest| (*newest, key.clone())))
                .collect();
            by_newest.sort();
            let excess = map.len() + 1 - MAX_TRACKED_KEYS;
            for (_, key) in by_newest.into_iter().take(excess) {
                map.remove(&key);
            }
        }
    }

    pub fn retry_after(&self, key: &str, max_attempts: usize, window_seconds: u64) -> Option<u64> {
        let mut map = crate::sync_util::lock_recovering(&self.attempts);
        let now = Instant::now();
        let window = Duration::from_secs(window_seconds.max(1));
        Self::prune_map(&mut map, now, window);
        let queue = map.entry(key.to_string()).or_default();
        prune_queue(queue, now, window);

        if queue.len() >= max_attempts
            && let Some(&oldest) = queue.front()
        {
            let elapsed = now.duration_since(oldest);
            let remaining = window.saturating_sub(elapsed).as_secs().max(1);
            return Some(remaining);
        }
        None
    }

    pub fn record_failure(&self, key: &str, window_seconds: u64) {
        let mut map = crate::sync_util::lock_recovering(&self.attempts);
        let now = Instant::now();
        let window = Duration::from_secs(window_seconds.max(1));
        Self::prune_map(&mut map, now, window);
        let queue = map.entry(key.to_string()).or_default();
        prune_queue(queue, now, window);
        // A queue far beyond any configured limit only wastes memory;
        // the caller is already being throttled at that point.
        if queue.len() < 1_000 {
            queue.push_back(now);
        }
    }

    /// Atomically check and record one attempt against `key`.
    /// `Ok(())` when the attempt may proceed, `Err(retry_after_secs)`
    /// when the limit for the window is already reached. Checking and
    /// recording under one lock stops concurrent requests from all
    /// slipping past a check-then-record gap.
    pub fn allow(&self, key: &str, max_attempts: usize, window_seconds: u64) -> Result<(), u64> {
        let mut map = crate::sync_util::lock_recovering(&self.attempts);
        let now = Instant::now();
        let window = Duration::from_secs(window_seconds.max(1));
        Self::prune_map(&mut map, now, window);
        let queue = map.entry(key.to_string()).or_default();
        prune_queue(queue, now, window);
        if queue.len() >= max_attempts.max(1) {
            let remaining = queue
                .front()
                .map(|oldest| {
                    window
                        .saturating_sub(now.duration_since(*oldest))
                        .as_secs()
                        .max(1)
                })
                .unwrap_or(1);
            return Err(remaining);
        }
        queue.push_back(now);
        Ok(())
    }

    pub fn clear(&self, key: &str) {
        let mut map = crate::sync_util::lock_recovering(&self.attempts);
        map.remove(key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allow_records_and_throttles_at_the_limit() {
        let limiter = LoginRateLimiter::new();
        for _ in 0..3 {
            assert!(limiter.allow("bucket:a", 3, 60).is_ok());
        }
        let retry = limiter.allow("bucket:a", 3, 60).unwrap_err();
        assert!((1..=60).contains(&retry));
        // A different key has its own budget.
        assert!(limiter.allow("bucket:b", 3, 60).is_ok());
        limiter.clear("bucket:a");
        assert!(limiter.allow("bucket:a", 3, 60).is_ok());
    }
}
