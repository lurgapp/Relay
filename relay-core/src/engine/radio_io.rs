use std::sync::atomic::Ordering;

use crate::error::Result;
use crate::group::decode_group_id_hex;
use crate::models::{
    decode_frame, encode_frame, EngineEvents, OutboundPacket, RelayStats, FRAME_MAGIC,
    FRAME_OVERHEAD, MAX_FRAME_BYTES, MAX_PACKET_BYTES, WIRE_MAGIC,
};

use super::{FragmentAssembly, RelayEngine, FRAGMENT_TTL_SECS, MAX_FRAGMENT_ASSEMBLIES};

#[uniffi::export]
impl RelayEngine {
    /// Feed unframed or RF-framed bytes from BLE / Wi-Fi Direct. The method is
    /// deliberately synchronous: Android calls it from Dispatchers.IO. Internal
    /// locks are short-lived, and no lock is held across radio callbacks.
    pub fn on_bytes_received(&self, peer_id: String, raw_bytes: Vec<u8>) -> Result<EngineEvents> {
        let mut events = EngineEvents::default();
        if raw_bytes.is_empty() {
            return Ok(events);
        }
        if !self.allow_link_bytes(&peer_id) {
            events.warn(format!("per-peer rate limit exceeded for link {peer_id}"));
            return Ok(events);
        }
        if raw_bytes.len() > MAX_PACKET_BYTES + 512 {
            events.warn("dropped an oversized transport datagram");
            return Ok(events);
        }
        if raw_bytes.starts_with(FRAME_MAGIC) {
            if let Some((header, data)) = decode_frame(&raw_bytes) {
                if header.total_len as usize > MAX_PACKET_BYTES {
                    events.warn("dropped oversized fragmented packet");
                    return Ok(events);
                }
                {
                    let bloom = self.bloom.lock();
                    if bloom.contains(&header.packet_id) {
                        return Ok(events);
                    }
                }
                let complete = {
                    let mut fragments = self.fragments.lock();
                    fragments.retain(|_, a| a.updated.elapsed().as_secs() < FRAGMENT_TTL_SECS);
                    if fragments.len() >= MAX_FRAGMENT_ASSEMBLIES
                        && !fragments.contains_key(&header.packet_id)
                    {
                        events.warn("fragment reassembly table is full");
                        return Ok(events);
                    }
                    let entry =
                        fragments
                            .entry(header.packet_id)
                            .or_insert_with(|| FragmentAssembly {
                                total_len: header.total_len,
                                data: vec![0u8; header.total_len as usize],
                                ranges: Vec::new(),
                                updated: std::time::Instant::now(),
                            });
                    if entry.total_len != header.total_len {
                        entry.total_len = header.total_len;
                        entry.data = vec![0u8; header.total_len as usize];
                        entry.ranges.clear();
                    }
                    entry.insert(header.offset, data);
                    entry.updated = std::time::Instant::now();
                    if entry.complete() {
                        Some(entry.data.clone())
                    } else {
                        None
                    }
                };
                if let Some(packet_bytes) = complete {
                    self.fragments.lock().remove(&header.packet_id);
                    events.merge(self.handle_wire_packet(&peer_id, &packet_bytes)?);
                }
                return Ok(events);
            }
            events.warn("malformed transport frame");
            return Ok(events);
        }
        if raw_bytes.starts_with(WIRE_MAGIC) {
            events.merge(self.handle_wire_packet(&peer_id, &raw_bytes)?);
        } else {
            events.warn("dropped bytes with an unknown transport framing");
        }
        Ok(events)
    }

    /// Pull a prioritised, MTU-correct frame batch. Ordering is strictly:
    /// ACK/control → text → media manifest → media chunks. Transit traffic is
    /// appended after locally-originated traffic.
    pub fn pop_outbound_packets(&self, max_mtu: u32, limit: u32) -> Result<Vec<OutboundPacket>> {
        self.pop_outbound_for_peers(max_mtu, limit, Vec::new())
    }

    /// Pull outbound packets using K-disjoint Epidemic Spray (K = 3) and
    /// Peer Reputation scoring over `connected_peers`.
    pub fn pop_outbound_for_peers(
        &self,
        max_mtu: u32,
        limit: u32,
        connected_peers: Vec<String>,
    ) -> Result<Vec<OutboundPacket>> {
        let mtu = max_mtu.clamp(64, MAX_FRAME_BYTES);
        let want = limit.clamp(1, 512) as usize;
        let mut pending = self.pending_frames.lock();
        if pending.is_empty() {
            drop(pending);
            self.refill_outbound(mtu, &connected_peers)?;
            pending = self.pending_frames.lock();
        }
        let mut out = Vec::with_capacity(want);
        while out.len() < want {
            let Some(front) = pending.front_mut() else {
                break;
            };
            front.mtu = mtu;
            let data = &front.stored.bytes;
            if front.sent_bytes >= data.len() {
                pending.pop_front();
                continue;
            }
            let chunk = mtu.saturating_sub(FRAME_OVERHEAD as u32).max(32) as usize;
            let total_len = data.len() as u32;
            let offset = front.sent_bytes as u32;
            let end = (front.sent_bytes + chunk).min(data.len());
            let frame = encode_frame(
                front.stored.packet_id,
                offset,
                total_len,
                &data[front.sent_bytes..end],
            );
            let packet = OutboundPacket {
                packet_id: hex::encode(front.stored.packet_id),
                peer_id: front.stored.peer_id.clone(),
                bytes: frame,
                kind: front.stored.kind.clone(),
                priority: front.stored.priority,
                frame_index: offset,
                frame_total: total_len,
                created_at_ms: front.stored.created_at_ms,
                target_peers: front.target_peers.clone(),
                jitter_delay_ms: if offset == 0 {
                    front.jitter_delay_ms
                } else {
                    0
                },
            };
            front.sent_bytes = end;
            if front.sent_bytes >= data.len() {
                pending.pop_front();
            }
            out.push(packet);
        }
        Ok(out)
    }

    /// A new radio link has opened. Store-carry-forward traffic is immediately
    /// eligible again for the new neighbour; packet-id dedup keeps this safe.
    pub fn on_link_up(&self, _peer_id: String) -> Result<()> {
        self.db.reset_relay_attempts()?;
        if self.identity.read().is_some() {
            if let Ok(groups) = self.db.list_group_ids() {
                for group_id in groups {
                    if decode_group_id_hex(&group_id).is_ok() {
                        let should_announce = {
                            let mut guard = self.last_group_presence_at.lock();
                            let now = std::time::Instant::now();
                            match guard.get(&group_id) {
                                Some(last) if now.duration_since(*last).as_secs() < 30 => false,
                                _ => {
                                    guard.insert(group_id.clone(), now);
                                    true
                                }
                            }
                        };
                        if should_announce {
                            let _ = self.queue_group_presence(&group_id);
                        }
                    }
                }
            }
        }
        Ok(())
    }

    pub fn drain_events(&self) -> EngineEvents {
        let _ = self.purge_expired_messages();
        std::mem::take(&mut *self.event_queue.lock())
    }

    pub fn get_stats(&self) -> Result<RelayStats> {
        let (outbox, relay, relay_bytes, contacts, messages) = self.db.stats()?;
        let active_sessions = self
            .sessions
            .lock()
            .values()
            .filter(|s| s.transport.is_some())
            .count() as u32;
        Ok(RelayStats {
            user_id: self.identity.read().as_ref().map(|i| i.user_id()),
            outbox_packets: outbox,
            relay_pool_packets: relay,
            relay_pool_bytes: relay_bytes,
            relay_pool_quota_bytes: crate::db::RELAY_POOL_QUOTA_BYTES,
            contacts,
            messages,
            active_sessions,
            seen_packets: self.db.seen_count()?,
            pow_difficulty_bits: self.pow_difficulty.load(Ordering::Relaxed),
            transit_pow_difficulty_bits: self.transit_pow_difficulty.load(Ordering::Relaxed),
        })
    }
}
