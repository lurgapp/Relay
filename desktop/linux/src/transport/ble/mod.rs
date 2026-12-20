pub mod advert;
pub mod gatt_server;
pub mod scanner;

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use rand::RngCore;
use relay_core::{EngineEvents, RelayEngine};
use sha2::{Digest, Sha256};
use tokio::sync::{mpsc, Notify, RwLock};
use zbus::Connection;

pub const SERVICE_UUID: &str = "8c6d2f10-3f7d-4f4b-9e3a-6a1f0d9b2c71";
pub const FRAME_CHAR_UUID: &str = "8c6d2f10-3f7d-4f4b-9e3a-6a1f0d9b2c72";
pub const COMPANY_ID: u16 = 0xFFFF;
pub const PROTOCOL_FLAG: u8 = 1;
/// Conservative ATT-safe frame MTU for BlueZ GATT Write/Notify.
pub const BLE_FRAME_MTU: u32 = 180;
pub const ADAPTER_PATH: &str = "/org/bluez/hci0";

#[derive(Debug, Clone)]
pub struct BlePeerInfo {
    pub route_hex: String,
    pub device_path: String,
    pub rssi: i16,
    pub connected: bool,
    pub last_seen: Instant,
}

#[derive(Clone)]
pub struct BleTransport {
    pub engine: Arc<RelayEngine>,
    pub local_route_id: [u8; 8],
    pub local_route_hex: String,
    pub running: Arc<AtomicBool>,
    pub peers: Arc<RwLock<HashMap<String, BlePeerInfo>>>,
    /// Outbound frame senders keyed by `ble:<route_hex>` (GATT client write loops)
    pub client_txs: Arc<RwLock<HashMap<String, mpsc::UnboundedSender<Vec<u8>>>>>,
    /// Active D-Bus connection for clean unregister/disconnect on shutdown
    pub dbus_conn: Arc<RwLock<Option<Connection>>>,
    /// Consistent peer key for the connected central writing to our GATT server
    pub server_peer_key: Arc<RwLock<Option<String>>>,
    /// Flag indicating at least one central subscribed to our GATT server char
    pub server_notifying: Arc<AtomicBool>,
    /// Queue for frames pushed via our GATT server notifications
    pub server_tx: Arc<RwLock<Option<mpsc::UnboundedSender<Vec<u8>>>>>,
    pub events_tx: mpsc::UnboundedSender<EngineEvents>,
    pub refresh_tx: mpsc::UnboundedSender<()>,
    pub outbound_notify: Arc<Notify>,
}

impl BleTransport {
    pub fn new(
        engine: Arc<RelayEngine>,
        events_tx: mpsc::UnboundedSender<EngineEvents>,
        refresh_tx: mpsc::UnboundedSender<()>,
        outbound_notify: Arc<Notify>,
    ) -> Self {
        let mut local_route_id = [0u8; 8];
        if let Ok(Some(id)) = engine.get_identity() {
            let mut hasher = Sha256::new();
            hasher.update(b"relay-ble-route-v1:");
            hasher.update(id.user_id.as_bytes());
            let digest = hasher.finalize();
            local_route_id.copy_from_slice(&digest[..8]);
        } else {
            rand::rngs::OsRng.fill_bytes(&mut local_route_id);
        }
        let local_route_hex = hex::encode(local_route_id);
        Self {
            engine,
            local_route_id,
            local_route_hex,
            running: Arc::new(AtomicBool::new(false)),
            peers: Arc::new(RwLock::new(HashMap::new())),
            client_txs: Arc::new(RwLock::new(HashMap::new())),
            dbus_conn: Arc::new(RwLock::new(None)),
            server_peer_key: Arc::new(RwLock::new(None)),
            server_notifying: Arc::new(AtomicBool::new(false)),
            server_tx: Arc::new(RwLock::new(None)),
            events_tx,
            refresh_tx,
            outbound_notify,
        }
    }

    pub async fn shutdown(&self) {
        let conn_opt = self.dbus_conn.write().await.take();
        let Some(conn) = conn_opt else {
            return;
        };
        let dev_paths: Vec<String> = self
            .peers
            .read()
            .await
            .values()
            .filter(|p| p.connected)
            .map(|p| p.device_path.clone())
            .collect();
        self.client_txs.write().await.clear();
        for dp in dev_paths {
            if let Ok(p) = zbus::Proxy::new(&conn, "org.bluez", dp.as_str(), "org.bluez.Device1").await {
                let _ = p.call::<_, _, ()>("Disconnect", &()).await;
            }
        }
        advert::unregister_advertisement(&conn).await;
        gatt_server::unregister_gatt_server(&conn).await;
        self.running.store(false, Ordering::Relaxed);
        log::info!("BLE BlueZ transport cleanly unregistered");
    }

    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::Relaxed)
    }

    pub fn wake_outbound(&self) {
        self.outbound_notify.notify_waiters();
    }

    pub async fn snapshot_peers(&self) -> Vec<BlePeerInfo> {
        let mut map = self.peers.write().await;
        map.retain(|_, p| p.connected || p.last_seen.elapsed() < Duration::from_secs(45));
        map.values().cloned().collect()
    }

    pub fn start(self) {
        tokio::spawn(async move {
            let conn = match Connection::system().await {
                Ok(c) => c,
                Err(err) => {
                    log::warn!("BLE disabled: failed to connect to system D-Bus ({err})");
                    return;
                }
            };

            let (srv_tx, srv_rx) = mpsc::unbounded_channel::<Vec<u8>>();
            *self.server_tx.write().await = Some(srv_tx);
            *self.dbus_conn.write().await = Some(conn.clone());

            if let Err(err) = gatt_server::register_gatt_server(&conn, self.clone(), srv_rx).await {
                log::warn!("BLE GATT server registration failed: {err}");
            }
            if let Err(err) = advert::register_advertisement(&conn, self.local_route_id).await {
                log::warn!("BLE LE advertisement registration failed: {err}");
            }

            self.running.store(true, Ordering::Relaxed);
            let _ = self.refresh_tx.send(());
            log::info!(
                "BLE BlueZ transport active on {ADAPTER_PATH} (route_id={})",
                &self.local_route_hex[..8]
            );

            let scan_self = self.clone();
            let scan_conn = conn.clone();
            tokio::spawn(async move {
                scanner::run_scanner(scan_conn, scan_self).await;
            });

            run_ble_outbound_pump(self).await;
        });
    }

    pub fn parse_beacon(bytes: &[u8]) -> Option<[u8; 8]> {
        if bytes.len() < 10 || bytes[0] != PROTOCOL_FLAG {
            return None;
        }
        let mut id = [0u8; 8];
        id.copy_from_slice(&bytes[1..9]);
        Some(id)
    }
}

async fn run_ble_outbound_pump(transport: BleTransport) {
    loop {
        let client_ids: Vec<String> = transport.client_txs.read().await.keys().cloned().collect();
        let has_server_sub = transport.server_notifying.load(Ordering::Relaxed);
        if client_ids.is_empty() && !has_server_sub {
            tokio::select! {
                _ = transport.outbound_notify.notified() => {}
                _ = tokio::time::sleep(Duration::from_secs(2)) => {}
            }
            continue;
        }

        let engine = Arc::clone(&transport.engine);
        let srv_key = transport
            .server_peer_key
            .read()
            .await
            .clone()
            .unwrap_or_else(|| "ble:central".to_string());
        let peer_ids_for_core = if client_ids.is_empty() {
            vec![srv_key]
        } else {
            client_ids.clone()
        };

        let batch = tokio::task::spawn_blocking(move || {
            let pkts = engine.pop_outbound_for_peers(BLE_FRAME_MTU, 12, peer_ids_for_core)?;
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
                _ = tokio::time::sleep(Duration::from_millis(600)) => {}
            }
            continue;
        }

        let clients = transport.client_txs.read().await;
        let srv_tx = transport.server_tx.read().await;
        for pkt in packets {
            if pkt.jitter_delay_ms > 0 && pkt.frame_index == 0 {
                let d = (pkt.jitter_delay_ms as u64).min(120);
                tokio::time::sleep(Duration::from_millis(d)).await;
            }
            let sent_via_client = if !clients.is_empty() {
                let mut sent = false;
                for (key, tx) in clients.iter() {
                    if pkt.target_peers.is_empty() || pkt.target_peers.contains(key) {
                        if tx.send(pkt.bytes.clone()).is_ok() {
                            sent = true;
                        }
                    }
                }
                sent
            } else {
                false
            };
            if !sent_via_client && has_server_sub {
                if let Some(tx) = srv_tx.as_ref() {
                    let _ = tx.send(pkt.bytes.clone());
                }
            }
        }
        let _ = transport.refresh_tx.send(());
    }
}
