use std::sync::Arc;

use relay_core::{EngineEvents, RelayEngine};
use tokio::sync::{mpsc, Notify};

#[derive(Debug, Clone)]
pub struct BlePeerInfo {
    pub route_hex: String,
    pub rssi: i16,
    pub connected: bool,
}

/// Placeholder BLE transport for Windows.
/// BlueZ D-Bus is Linux-only; Relay on Windows communicates over LAN TCP/UDP
/// (47471/TCP + 47472/UDP). WinRT BLE GATT support is documented as a future task.
#[derive(Clone)]
pub struct BleTransport;

impl BleTransport {
    pub fn new(
        _engine: Arc<RelayEngine>,
        _events_tx: mpsc::UnboundedSender<EngineEvents>,
        _refresh_tx: mpsc::UnboundedSender<()>,
        _outbound_notify: Arc<Notify>,
    ) -> Self {
        Self
    }

    pub fn start(self) {}

    pub async fn shutdown(&self) {}

    pub fn is_running(&self) -> bool {
        false
    }

    pub async fn snapshot_peers(&self) -> Vec<BlePeerInfo> {
        Vec::new()
    }
}
