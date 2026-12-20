use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures_util::StreamExt;
use zbus::zvariant::{ObjectPath, OwnedObjectPath, OwnedValue};
use zbus::{Connection, Proxy};

use super::{BlePeerInfo, BleTransport, ADAPTER_PATH, COMPANY_ID, FRAME_CHAR_UUID, SERVICE_UUID};

type ManagedObjects = HashMap<OwnedObjectPath, HashMap<String, HashMap<String, OwnedValue>>>;

pub async fn run_scanner(conn: Connection, transport: BleTransport) {
    let adapter = match Proxy::new(&conn, "org.bluez", ADAPTER_PATH, "org.bluez.Adapter1").await {
        Ok(p) => p,
        Err(err) => {
            log::warn!("BLE scanner: cannot open Adapter1: {err}");
            return;
        }
    };

    let mut filter: HashMap<&str, OwnedValue> = HashMap::new();
    if let Ok(v) = OwnedValue::try_from(zbus::zvariant::Value::from("le")) {
        filter.insert("Transport", v);
    }
    if let Ok(v) = OwnedValue::try_from(zbus::zvariant::Value::from(true)) {
        filter.insert("DuplicateData", v);
    }
    let _ = adapter.call::<_, _, ()>("SetDiscoveryFilter", &(filter,)).await;
    if let Err(err) = adapter.call::<_, _, ()>("StartDiscovery", &()).await {
        log::warn!("BLE StartDiscovery failed (may already be running): {err}");
    } else {
        log::info!("BLE LE discovery scanning started");
    }

    let obj_mgr = match Proxy::new(
        &conn,
        "org.bluez",
        "/",
        "org.freedesktop.DBus.ObjectManager",
    )
    .await
    {
        Ok(p) => p,
        Err(err) => {
            log::warn!("BLE scanner: cannot open ObjectManager: {err}");
            return;
        }
    };

    let connecting: Arc<tokio::sync::Mutex<HashSet<String>>> =
        Arc::new(tokio::sync::Mutex::new(HashSet::new()));
    let connect_lock: Arc<tokio::sync::Mutex<()>> = Arc::new(tokio::sync::Mutex::new(()));
    let mut ticker = tokio::time::interval(Duration::from_secs(3));

    loop {
        ticker.tick().await;
        let Ok(objects) = obj_mgr.call::<_, _, ManagedObjects>("GetManagedObjects", &()).await else {
            continue;
        };

        for (path, ifaces) in &objects {
            let Some(dev) = ifaces.get("org.bluez.Device1") else {
                continue;
            };
            let Some((route_id, route_hex, rssi)) = match_relay_device(dev) else {
                continue;
            };
            if route_id == transport.local_route_id {
                continue;
            }
            let dev_path = path.as_str().to_string();
            let peer_key = format!("ble:{route_hex}");
            let already_client = transport.client_txs.read().await.contains_key(&peer_key);

            {
                let mut peers = transport.peers.write().await;
                let entry = peers.entry(route_hex.clone()).or_insert_with(|| {
                    log::info!(
                        "BLE Relay peer discovered: route={} path={} rssi={rssi}",
                        &route_hex[..8],
                        dev_path
                    );
                    BlePeerInfo {
                        route_hex: route_hex.clone(),
                        device_path: dev_path.clone(),
                        rssi,
                        connected: already_client,
                        last_seen: Instant::now(),
                    }
                });
                entry.rssi = rssi;
                entry.last_seen = Instant::now();
                entry.connected = already_client;
                entry.device_path = dev_path.clone();
            }
            let _ = transport.refresh_tx.send(());

            // Deterministic tie-breaker matching Android BleDiscoveryController:
            // smaller route_id dials; fallback after 5s if no server subscriber.
            let is_initiator = route_id > transport.local_route_id;
            let server_active = transport.server_notifying.load(Ordering::Relaxed);
            let is_connecting = connecting.lock().await.contains(&route_hex);
            if !already_client
                && !is_connecting
                && (is_initiator || !server_active)
            {
                connecting.lock().await.insert(route_hex.clone());
                let c = conn.clone();
                let t = transport.clone();
                let rk = route_hex.clone();
                let conn_guard = Arc::clone(&connecting);
                let dial_lock = Arc::clone(&connect_lock);
                tokio::spawn(async move {
                    connect_gatt_client(c, t, dev_path, rk.clone(), dial_lock).await;
                    tokio::time::sleep(Duration::from_secs(3)).await;
                    conn_guard.lock().await.remove(&rk);
                });
            }
        }
    }
}

use std::sync::atomic::Ordering;

fn match_relay_device(dev: &HashMap<String, OwnedValue>) -> Option<([u8; 8], String, i16)> {
    let rssi = dev
        .get("RSSI")
        .and_then(|v| v.downcast_ref::<i16>().ok())
        .unwrap_or(0);

    if let Some(mfd_val) = dev.get("ManufacturerData") {
        if let Ok(mfd) = mfd_val.downcast_ref::<zbus::zvariant::Dict<'_, '_>>() {
            if let Ok(Some(bytes_val)) = mfd.get::<u16, zbus::zvariant::Value<'_>>(&COMPANY_ID) {
                if let Ok(arr) = Vec::<u8>::try_from(bytes_val) {
                    if let Some(id) = BleTransport::parse_beacon(&arr) {
                        return Some((id, hex::encode(id), rssi));
                    }
                }
            }
        }
    }

    if let Some(uuids_val) = dev.get("UUIDs") {
        if let Ok(uuids) = Vec::<String>::try_from(uuids_val.try_clone().ok()?) {
            if uuids.iter().any(|u| u.eq_ignore_ascii_case(SERVICE_UUID)) {
                let addr = dev
                    .get("Address")
                    .and_then(|v| v.downcast_ref::<String>().ok())
                    .unwrap_or_default();
                let clean: String = addr.chars().filter(|c| c.is_ascii_hexdigit()).collect();
                let mut id = [0u8; 8];
                if let Ok(b) = hex::decode(&clean) {
                    let n = b.len().min(8);
                    id[..n].copy_from_slice(&b[..n]);
                }
                return Some((id, hex::encode(id), rssi));
            }
        }
    }
    None
}

async fn connect_gatt_client(
    conn: Connection,
    transport: BleTransport,
    dev_path: String,
    route_hex: String,
    connect_lock: Arc<tokio::sync::Mutex<()>>,
) {
    let peer_key = format!("ble:{route_hex}");
    let Ok(dev_proxy) = Proxy::new(&conn, "org.bluez", dev_path.as_str(), "org.bluez.Device1").await
    else {
        return;
    };

    let already_bt_connected = dev_proxy
        .get_property::<bool>("Connected")
        .await
        .unwrap_or(false);

    if already_bt_connected {
        log::info!("BLE device {dev_path} already connected; attaching GATT directly");
    } else {
        let _guard = connect_lock.lock().await;
        log::info!("BLE GATT client connecting to {dev_path} (route={})", &route_hex[..8]);
        let adapter = Proxy::new(&conn, "org.bluez", ADAPTER_PATH, "org.bluez.Adapter1").await.ok();
        // Pause LE discovery during GATT connect to avoid `le-connection-abort-by-local`.
        if let Some(ref a) = adapter {
            let _ = a.call::<_, _, ()>("StopDiscovery", &()).await;
        }
        let connect_res = tokio::time::timeout(
            Duration::from_secs(10),
            dev_proxy.call::<_, _, ()>("Connect", &()),
        )
        .await;
        if let Some(ref a) = adapter {
            let _ = a.call::<_, _, ()>("StartDiscovery", &()).await;
        }
        match connect_res {
            Ok(Ok(())) => {}
            Ok(Err(err)) => {
                let msg = err.to_string();
                let now_connected = dev_proxy
                    .get_property::<bool>("Connected")
                    .await
                    .unwrap_or(false);
                if now_connected || msg.contains("Already Connected") {
                    log::info!("BLE device {dev_path} already connected after Connect error");
                } else {
                    log::warn!("BLE Connect({dev_path}) failed: {msg}");
                    return;
                }
            }
            Err(_) => {
                log::warn!("BLE Connect({dev_path}) timed out after 10s");
                return;
            }
        }
    }

    // Wait briefly for GATT services to resolve
    let Some(char_path) = find_frame_char(&conn, &dev_path).await else {
        log::warn!("BLE FRAME_CHAR_UUID not found on {dev_path}");
        return;
    };

    let Ok(char_proxy) = Proxy::new(
        &conn,
        "org.bluez",
        char_path.clone(),
        "org.bluez.GattCharacteristic1",
    )
    .await
    else {
        return;
    };

    let Ok(props_proxy) = Proxy::new(
        &conn,
        "org.bluez",
        char_path.clone(),
        "org.freedesktop.DBus.Properties",
    )
    .await
    else {
        return;
    };

    if let Err(err) = char_proxy.call::<_, _, ()>("StartNotify", &()).await {
        log::warn!("BLE StartNotify failed on {char_path}: {err}");
    }

    let (out_tx, mut out_rx) = tokio::sync::mpsc::unbounded_channel::<Vec<u8>>();
    transport.client_txs.write().await.insert(peer_key.clone(), out_tx);
    if let Some(p) = transport.peers.write().await.get_mut(&route_hex) {
        p.connected = true;
    }

    let eng = Arc::clone(&transport.engine);
    let pk_up = peer_key.clone();
    let _ = tokio::task::spawn_blocking(move || eng.on_link_up(pk_up)).await;
    transport.wake_outbound();
    let _ = transport.refresh_tx.send(());
    log::info!("BLE GATT link READY with {peer_key}");

    let write_proxy = char_proxy.clone();
    let dev_props_proxy = Proxy::new(
        &conn,
        "org.bluez",
        dev_path.as_str(),
        "org.freedesktop.DBus.Properties",
    )
    .await
    .ok();
    let mut writer = tokio::spawn(async move {
        while let Some(frame) = out_rx.recv().await {
            let mut opts: HashMap<&str, OwnedValue> = HashMap::new();
            if let Ok(v) = OwnedValue::try_from(zbus::zvariant::Value::from("command")) {
                opts.insert("type", v);
            }
            if let Err(err) = write_proxy.call::<_, _, ()>("WriteValue", &(frame, opts)).await {
                log::warn!("BLE WriteValue failed, dropping link: {err}");
                break;
            }
            // Pace GATT write-without-response to ~62 f/s so BlueZ stays smooth
            // and Android's link rate limiter never drops media fragments.
            tokio::time::sleep(Duration::from_millis(16)).await;
        }
    });

    let mut char_stream = props_proxy.receive_signal("PropertiesChanged").await.ok();
    let mut dev_stream = match dev_props_proxy.as_ref() {
        Some(p) => p.receive_signal("PropertiesChanged").await.ok(),
        None => None,
    };

    if char_stream.is_some() {
        loop {
            tokio::select! {
                _ = &mut writer => {
                    log::info!("BLE GATT writer ended for {peer_key}");
                    break;
                }
                maybe_msg = async {
                    match dev_stream.as_mut() {
                        Some(s) => s.next().await,
                        None => std::future::pending().await,
                    }
                } => {
                    let Some(msg) = maybe_msg else { break; };
                    if let Ok((iface, changed, _)) = msg.body().deserialize::<(String, HashMap<String, OwnedValue>, Vec<String>)>() {
                        if iface == "org.bluez.Device1" {
                            if let Some(conn_val) = changed.get("Connected") {
                                if let Ok(false) = conn_val.downcast_ref::<bool>() {
                                    log::info!("BLE device disconnected: {peer_key}");
                                    break;
                                }
                            }
                        }
                    }
                }
                maybe_msg = async {
                    match char_stream.as_mut() {
                        Some(s) => s.next().await,
                        None => std::future::pending().await,
                    }
                } => {
                    let Some(msg) = maybe_msg else { break; };
                    let Ok((_, changed, _)) =
                        msg.body()
                            .deserialize::<(String, HashMap<String, OwnedValue>, Vec<String>)>()
                    else {
                        continue;
                    };
                    let Some(val) = changed.get("Value") else {
                        continue;
                    };
                    let Ok(cloned) = val.try_clone() else {
                        continue;
                    };
                    let Ok(bytes) = Vec::<u8>::try_from(cloned) else {
                        continue;
                    };
                    if bytes.is_empty() {
                        continue;
                    }
                    let eng = Arc::clone(&transport.engine);
                    let pk = peer_key.clone();
                    if let Ok(Ok(events)) =
                        tokio::task::spawn_blocking(move || eng.on_bytes_received(pk, bytes)).await
                    {
                        let _ = transport.events_tx.send(events);
                        transport.wake_outbound();
                    }
                }
            }
        }
    }

    writer.abort();
    transport.client_txs.write().await.remove(&peer_key);
    if let Some(p) = transport.peers.write().await.get_mut(&route_hex) {
        p.connected = false;
    }
    let _ = transport.refresh_tx.send(());
}

async fn find_frame_char(conn: &Connection, dev_path: &str) -> Option<String> {
    let obj_mgr = Proxy::new(conn, "org.bluez", "/", "org.freedesktop.DBus.ObjectManager")
        .await
        .ok()?;
    for _ in 0..16 {
        if let Ok(objects) = obj_mgr
            .call::<_, _, ManagedObjects>("GetManagedObjects", &())
            .await
        {
            for (path, ifaces) in objects {
                if !path.as_str().starts_with(dev_path) {
                    continue;
                }
                if let Some(ch) = ifaces.get("org.bluez.GattCharacteristic1") {
                    if let Some(uuid) = ch
                        .get("UUID")
                        .and_then(|v| v.downcast_ref::<String>().ok())
                    {
                        if uuid.eq_ignore_ascii_case(FRAME_CHAR_UUID) {
                            return Some(ObjectPath::from(path).to_string());
                        }
                    }
                }
            }
        }
        tokio::time::sleep(Duration::from_millis(350)).await;
    }
    None
}
