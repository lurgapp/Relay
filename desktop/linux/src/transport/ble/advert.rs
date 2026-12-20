use std::collections::HashMap;

use zbus::object_server::SignalEmitter;
use zbus::zvariant::{OwnedValue, Value};
use zbus::{interface, Connection, Proxy};

use super::{ADAPTER_PATH, COMPANY_ID, PROTOCOL_FLAG};

pub const ADVERT_PATH: &str = "/dev/relay/desktop/adv0";

struct RelayAdvertisement {
    payload: Vec<u8>,
}

#[interface(name = "org.bluez.LEAdvertisement1")]
impl RelayAdvertisement {
    #[zbus(property)]
    fn r#type(&self) -> &'static str {
        "peripheral"
    }

    // Legacy BLE adverts have a strict 31-byte cap; combining a 128-bit
    // ServiceUUID (18 B) with 10-byte ManufacturerData (14 B) + flags (3 B)
    // overflows to 35 B and BlueZ rejects registration. Android scans strictly
    // by ManufacturerData[0xFFFF], so omit ServiceUUIDs here (17 B total).
    #[zbus(property, name = "ManufacturerData")]
    fn manufacturer_data(&self) -> HashMap<u16, OwnedValue> {
        let mut map = HashMap::new();
        if let Ok(val) = OwnedValue::try_from(Value::from(self.payload.clone())) {
            map.insert(COMPANY_ID, val);
        }
        map
    }

    #[zbus(property, name = "Includes")]
    fn includes(&self) -> Vec<String> {
        Vec::new()
    }

    fn release(&self, #[zbus(signal_emitter)] _emitter: SignalEmitter<'_>) {
        log::info!("BLE LE advertisement released by BlueZ");
    }
}

pub async fn register_advertisement(conn: &Connection, route_id: [u8; 8]) -> Result<(), String> {
    let mut payload = Vec::with_capacity(10);
    payload.push(PROTOCOL_FLAG);
    payload.extend_from_slice(&route_id);
    payload.push(0); // No identity/metadata flags, matching Android BleDiscoveryController

    conn.object_server()
        .at(ADVERT_PATH, RelayAdvertisement { payload })
        .await
        .map_err(|e| format!("export advertisement: {e}"))?;

    let adv_mgr = Proxy::new(
        conn,
        "org.bluez",
        ADAPTER_PATH,
        "org.bluez.LEAdvertisingManager1",
    )
    .await
    .map_err(|e| format!("open LEAdvertisingManager1: {e}"))?;

    let opts: HashMap<String, OwnedValue> = HashMap::new();
    let adv_path = zbus::zvariant::ObjectPath::try_from(ADVERT_PATH)
        .map_err(|e| format!("invalid advert path: {e}"))?;
    let _: () = adv_mgr
        .call("RegisterAdvertisement", &(adv_path, opts))
        .await
        .map_err(|e| format!("RegisterAdvertisement: {e}"))?;
    log::info!("BLE LE advertisement registered (company_id=0x{COMPANY_ID:04X})");
    Ok(())
}

pub async fn unregister_advertisement(conn: &Connection) {
    let Ok(adv_mgr) = Proxy::new(
        conn,
        "org.bluez",
        ADAPTER_PATH,
        "org.bluez.LEAdvertisingManager1",
    )
    .await
    else {
        return;
    };
    if let Ok(adv_path) = zbus::zvariant::ObjectPath::try_from(ADVERT_PATH) {
        let _ = adv_mgr
            .call::<_, _, ()>("UnregisterAdvertisement", &(adv_path,))
            .await;
    }
}
