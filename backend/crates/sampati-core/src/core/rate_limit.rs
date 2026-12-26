use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Default)]
pub struct LoginRateLimiter {
    attempts: Arc<Mutex<HashMap<String, VecDeque<Instant>>>>,
}

impl LoginRateLimiter {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn retry_after(&self, key: &str, max_attempts: usize, window_seconds: u64) -> Option<u64> {
        let mut map = self.attempts.lock().expect("rate limiter poisoned");
        let now = Instant::now();
        let window = Duration::from_secs(window_seconds.max(1));
        let queue = map.entry(key.to_string()).or_default();

        while let Some(&front) = queue.front() {
            if now.duration_since(front) >= window {
                queue.pop_front();
            } else {
                break;
            }
        }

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
        let mut map = self.attempts.lock().expect("rate limiter poisoned");
        let now = Instant::now();
        let window = Duration::from_secs(window_seconds.max(1));
        let queue = map.entry(key.to_string()).or_default();
        while let Some(&front) = queue.front() {
            if now.duration_since(front) >= window {
                queue.pop_front();
            } else {
                break;
            }
        }
        queue.push_back(now);
    }

    pub fn clear(&self, key: &str) {
        let mut map = self.attempts.lock().expect("rate limiter poisoned");
        map.remove(key);
    }
}
