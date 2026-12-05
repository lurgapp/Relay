use std::sync::atomic::Ordering;

use crate::crypto::{
    POW_BASE_DIFFICULTY_BITS, POW_ELEVATED_DIFFICULTY_BITS, POW_FLOOD_DIFFICULTY_BITS,
};

use super::{
    RateWindow, RelayEngine, LINK_RATE_CAPACITY, LINK_RATE_PER_SECOND, POW_ELEVATED_THRESHOLD,
    POW_FLOOD_THRESHOLD, POW_WINDOW_SECS, RATE_CAPACITY, RATE_PER_SECOND,
};

impl RelayEngine {
    pub(super) fn allow_link_bytes(&self, link_peer_id: &str) -> bool {
        let key = if link_peer_id.trim().is_empty() {
            "unknown-link"
        } else {
            link_peer_id
        };
        let now = std::time::Instant::now();
        let mut windows = self.link_rate.lock();
        if windows.len() > 2048 {
            windows.retain(|_, window| now.duration_since(window.last).as_secs() < 300);
        }
        let window = windows.entry(key.to_string()).or_insert(RateWindow {
            tokens: LINK_RATE_CAPACITY,
            last: now,
        });
        let elapsed = now.duration_since(window.last).as_secs_f64();
        window.tokens = (window.tokens + elapsed * LINK_RATE_PER_SECOND).min(LINK_RATE_CAPACITY);
        window.last = now;
        if window.tokens >= 1.0 {
            window.tokens -= 1.0;
            true
        } else {
            false
        }
    }

    pub(super) fn record_inbound_traffic_and_update_pow(&self) {
        let now = std::time::Instant::now();
        let mut ts = self.inbound_timestamps.lock();
        ts.push_back(now);
        while let Some(front) = ts.front() {
            if now.duration_since(*front).as_secs() > POW_WINDOW_SECS {
                ts.pop_front();
            } else {
                break;
            }
        }
        let count = ts.len();
        let target = if count >= POW_FLOOD_THRESHOLD {
            POW_FLOOD_DIFFICULTY_BITS
        } else if count >= POW_ELEVATED_THRESHOLD {
            POW_ELEVATED_DIFFICULTY_BITS
        } else {
            POW_BASE_DIFFICULTY_BITS
        };
        self.transit_pow_difficulty.store(target, Ordering::Relaxed);
    }

    pub(super) fn allow_packet(&self, sender: &str) -> bool {
        let now = std::time::Instant::now();
        let mut windows = self.rate.lock();
        if windows.len() > 2048 {
            windows.retain(|_, window| now.duration_since(window.last).as_secs() < 300);
        }
        let window = windows.entry(sender.to_string()).or_insert(RateWindow {
            tokens: RATE_CAPACITY,
            last: now,
        });
        let elapsed = now.duration_since(window.last).as_secs_f64();
        window.tokens = (window.tokens + elapsed * RATE_PER_SECOND).min(RATE_CAPACITY);
        window.last = now;
        if window.tokens >= 1.0 {
            window.tokens -= 1.0;
            true
        } else {
            false
        }
    }
}
