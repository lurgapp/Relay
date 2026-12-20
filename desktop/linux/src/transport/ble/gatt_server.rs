use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::Arc;

use tokio::sync::mpsc::UnboundedReceiver;
use zbus::object_server::SignalEmitter;
use zbus::zvariant::{ObjectPath, OwnedObjectPath, OwnedValue};
use zbus::{interface, Connection, Proxy};

use super::{BleTransport, ADAPTER_PATH, FRAME_CHAR_UUID, SERVICE_UUID};

pub const APP_PATH: &str = "/dev/relay/desktop/gatt";
pub const SERVICE_PATH: &str = "/dev/relay/desktop/gatt/service0";
pub const CHAR_PATH: &str = "/dev/relay/desktop/gatt/service0/char0";

struct RelayGattService;

#[interface(name = "org.bluez.GattService1")]
impl RelayGattService {
    #[zbus(property, name = "UUID")]
    fn uuid(&self) -> &'static str {
        SERVICE_UUID
    }

    #[zbus(property)]
    fn primary(&self) -> bool {
        true
    }
}

struct RelayGattChar {
    transport: BleTransport,
}

#[interface(name = "org.bluez.GattCharacteristic1")]
impl RelayGattChar {
    #[zbus(property, name = "UUID")]
    fn uuid(&self) -> &'static str {
        FRAME_CHAR_UUID
    }

    #[zbus(property)]
    fn service(&self) -> OwnedObjectPath {
        ObjectPath::try_from(SERVICE_PATH)
            .expect("valid service path")
            .into()
    }

    #[zbus(property)]
    fn flags(&self) -> Vec<String> {
        vec![
            "write".to_string(),
            "write-without-response".to_string(),
            "notify".to_string(),
        ]
    }

    #[zbus(property)]
    fn value(&self) -> Vec<u8> {
        Vec::new()
    }

    async fn write_value(&self, value: Vec<u8>, options: HashMap<String, OwnedValue>) {
        if value.is_empty() {
            return;
        }
        let device_tag = options
            .get("device")
            .and_then(|v| v.downcast_ref::<ObjectPath>().ok())
            .map(|p| {
                p.as_str()
                    .rsplit('/')
                    .next()
                    .unwrap_or("central")
                    .to_string()
            })
            .unwrap_or_else(|| "central".to_string());
        let peer_key = format!("ble:{device_tag}");
        *self.transport.server_peer_key.write().await = Some(peer_key.clone());

        let engine = Arc::clone(&self.transport.engine);
        let pk = peer_key.clone();
        match tokio::task::spawn_blocking(move || engine.on_bytes_received(pk, value)).await {
            Ok(Ok(events)) => {
                log::debug!(
                    "BLE RX (server) from {peer_key}: msgs={} peers={} receipts={} warnings={:?}",
                    events.messages.len(),
                    events.peers.len(),
                    events.receipts.len(),
                    events.warnings
                );
                let _ = self.transport.events_tx.send(events);
                self.transport.wake_outbound();
            }
            Ok(Err(err)) => {
                log::warn!("BLE server on_bytes_received error: {err}");
            }
            Err(_) => {}
        }
    }

    async fn start_notify(&self) {
        self.transport.server_notifying.store(true, Ordering::Relaxed);
        let peer_key = self
            .transport
            .server_peer_key
            .read()
            .await
            .clone()
            .unwrap_or_else(|| "ble:central".to_string());
        log::info!("BLE central subscribed to GATT notifications ({peer_key})");
        let eng = Arc::clone(&self.transport.engine);
        let _ = tokio::task::spawn_blocking(move || eng.on_link_up(peer_key)).await;
        self.transport.wake_outbound();
        let _ = self.transport.refresh_tx.send(());
    }

    async fn stop_notify(&self) {
        self.transport.server_notifying.store(false, Ordering::Relaxed);
        *self.transport.server_peer_key.write().await = None;
        log::info!("BLE central unsubscribed from GATT notifications");
        let _ = self.transport.refresh_tx.send(());
    }
}

pub async fn register_gatt_server(
    conn: &Connection,
    transport: BleTransport,
    mut srv_rx: UnboundedReceiver<Vec<u8>>,
) -> Result<(), String> {
    conn.object_server()
        .at(APP_PATH, zbus::fdo::ObjectManager)
        .await
        .map_err(|e| format!("export ObjectManager: {e}"))?;
    conn.object_server()
        .at(SERVICE_PATH, RelayGattService)
        .await
        .map_err(|e| format!("export GattService1: {e}"))?;
    conn.object_server()
        .at(
            CHAR_PATH,
            RelayGattChar {
                transport: transport.clone(),
            },
        )
        .await
        .map_err(|e| format!("export GattCharacteristic1: {e}"))?;

    let gatt_mgr = Proxy::new(conn, "org.bluez", ADAPTER_PATH, "org.bluez.GattManager1")
        .await
        .map_err(|e| format!("open GattManager1: {e}"))?;

    let opts: HashMap<String, OwnedValue> = HashMap::new();
    let app_path = ObjectPath::try_from(APP_PATH).map_err(|e| format!("invalid app path: {e}"))?;
    let _: () = gatt_mgr
        .call("RegisterApplication", &(app_path, opts))
        .await
        .map_err(|e| format!("RegisterApplication: {e}"))?;

    let notify_conn = conn.clone();
    tokio::spawn(async move {
        let Ok(emitter) = SignalEmitter::new(&notify_conn, CHAR_PATH) else {
            return;
        };
        while let Some(frame) = srv_rx.recv().await {
            let mut changed: HashMap<&str, OwnedValue> = HashMap::new();
            if let Ok(v) = OwnedValue::try_from(zbus::zvariant::Value::from(frame)) {
                changed.insert("Value", v);
            }
            let _ = emitter
                .emit(
                    "org.freedesktop.DBus.Properties",
                    "PropertiesChanged",
                    &(
                        "org.bluez.GattCharacteristic1",
                        changed,
                        Vec::<&str>::new(),
                    ),
                )
                .await;
        }
    });

    log::info!("BLE GATT server registered ({SERVICE_UUID})");
    Ok(())
}

pub async fn unregister_gatt_server(conn: &Connection) {
    let Ok(gatt_mgr) = Proxy::new(conn, "org.bluez", ADAPTER_PATH, "org.bluez.GattManager1").await
    else {
        return;
    };
    if let Ok(app_path) = ObjectPath::try_from(APP_PATH) {
        let _ = gatt_mgr
            .call::<_, _, ()>("UnregisterApplication", &(app_path,))
            .await;
    }
}
