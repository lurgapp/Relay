pub mod ble;
pub mod discovery;
pub mod tcp;

#[cfg(test)]
mod e2e_test;

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use relay_core::{EngineEvents, RelayEngine};
use tokio::sync::{mpsc, Notify, RwLock};

pub const MAX_WIRE_FRAME: usize = 512 * 1024;
pub const LAN_FRAME_MTU: u32 = 32_768;

#[derive(Debug, Clone)]
pub struct LanPeer {
    pub id: String,
    pub name: String,
    pub endpoint: SocketAddr,
    pub active: bool,
    pub last_seen: Instant,
}

#[derive(Clone)]
pub struct LanTransport {
    pub engine: Arc<RelayEngine>,
    pub lan_port: u16,
    pub discovery_port: u16,
    pub listening: Arc<AtomicBool>,
    pub peers: Arc<RwLock<HashMap<String, LanPeer>>>,
    pub outgoing: Arc<RwLock<HashMap<String, mpsc::UnboundedSender<Vec<u8>>>>>,
    pub events_tx: mpsc::UnboundedSender<EngineEvents>,
    pub refresh_tx: mpsc::UnboundedSender<()>,
    pub outbound_notify: Arc<Notify>,
}

impl LanTransport {
    pub fn new(
        engine: Arc<RelayEngine>,
        lan_port: u16,
        discovery_port: u16,
        events_tx: mpsc::UnboundedSender<EngineEvents>,
        refresh_tx: mpsc::UnboundedSender<()>,
    ) -> Self {
        Self {
            engine,
            lan_port,
            discovery_port,
            listening: Arc::new(AtomicBool::new(false)),
            peers: Arc::new(RwLock::new(HashMap::new())),
            outgoing: Arc::new(RwLock::new(HashMap::new())),
            events_tx,
            refresh_tx,
            outbound_notify: Arc::new(Notify::new()),
        }
    }

    pub fn wake_outbound(&self) {
        self.outbound_notify.notify_waiters();
    }

    pub fn connect_address(&self, addr: SocketAddr) {
        let t = self.clone();
        tokio::spawn(async move {
            tcp::connect_peer(t, addr).await;
        });
    }

    pub fn is_listening(&self) -> bool {
        self.listening.load(Ordering::Relaxed)
    }

    pub async fn snapshot_peers(&self) -> Vec<LanPeer> {
        let mut map = self.peers.write().await;
        map.retain(|_, p| p.active || p.last_seen.elapsed() < Duration::from_secs(30));
        map.values().cloned().collect()
    }

    pub async fn active_peer_ids(&self) -> Vec<String> {
        self.outgoing.read().await.keys().cloned().collect()
    }

    pub fn start(self) {
        let tcp_self = self.clone();
        tokio::spawn(async move {
            tcp::run_tcp_server(tcp_self).await;
        });

        let disc_self = self.clone();
        tokio::spawn(async move {
            discovery::run_lan_discovery(disc_self).await;
        });

        let pump_self = self;
        tokio::spawn(async move {
            run_outbound_pump(pump_self).await;
        });
    }
}

async fn run_outbound_pump(transport: LanTransport) {
    loop {
        let peer_ids = transport.active_peer_ids().await;
        if peer_ids.is_empty() {
            tokio::select! {
                _ = transport.outbound_notify.notified() => {}
                _ = tokio::time::sleep(Duration::from_secs(2)) => {}
            }
            continue;
        }

        let engine = Arc::clone(&transport.engine);
        let peer_ids_for_core = peer_ids.clone();
        let batch = tokio::task::spawn_blocking(move || {
            let pkts = engine.pop_outbound_for_peers(LAN_FRAME_MTU, 32, peer_ids_for_core)?;
            let drained = if !pkts.is_empty() {
                Some(engine.drain_events())
            } else {
                None
            };
            Ok::<_, relay_core::RelayError>((pkts, drained))
        })
        .await;

        let Ok(Ok((packets, drained))) = batch else {
            tokio::time::sleep(Duration::from_millis(200)).await;
            continue;
        };

        if let Some(ev) = drained {
            let _ = transport.events_tx.send(ev);
        }

        if packets.is_empty() {
            tokio::select! {
                _ = transport.outbound_notify.notified() => {}
                _ = tokio::time::sleep(Duration::from_millis(750)) => {}
            }
            continue;
        }

        let out_map = transport.outgoing.read().await;
        for pkt in packets {
            if pkt.bytes.len() > MAX_WIRE_FRAME {
                continue;
            }
            log::debug!(
                "TX packet kind={} id={} bytes={} targets={:?}",
                pkt.kind,
                pkt.packet_id,
                pkt.bytes.len(),
                pkt.target_peers
            );
            if pkt.target_peers.is_empty() {
                for tx in out_map.values() {
                    let _ = tx.send(pkt.bytes.clone());
                }
            } else {
                for target in &pkt.target_peers {
                    if let Some(tx) = out_map.get(target) {
                        let _ = tx.send(pkt.bytes.clone());
                    }
                }
            }
        }
        let _ = transport.refresh_tx.send(());
    }
}
