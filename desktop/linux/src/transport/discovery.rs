use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tokio::net::UdpSocket;

use super::{tcp, LanPeer, LanTransport};

const BEACON_MAGIC: &[u8] = b"RLY_LAN1:";

#[derive(Debug, Serialize, Deserialize)]
struct LanBeacon {
    node_id: String,
    nickname: String,
    tcp_port: u16,
}

/// Zero-config LAN peer discovery using UDP broadcast beacons.
/// When another Relay desktop instance is detected on the local subnet,
/// it automatically opens a framed TCP session on `tcp_port` (default 47471).
pub async fn run_lan_discovery(transport: LanTransport) {
    let bind_addr = SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, transport.discovery_port);
    let Ok(socket) = UdpSocket::bind(bind_addr).await else {
        log::warn!(
            "UDP discovery port {} busy; continuing without auto-discovery",
            transport.discovery_port
        );
        return;
    };
    let _ = socket.set_broadcast(true);
    log::info!("LAN UDP discovery listening on port {}", transport.discovery_port);

    let local_id = loop {
        if let Ok(Some(id)) = transport.engine.get_identity() {
            break id.user_id;
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    };

    let recv_socket = std::sync::Arc::new(socket);
    let send_socket = recv_socket.clone();
    let tx_transport = transport.clone();
    let tx_local_id = local_id.clone();

    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_secs(3));
        loop {
            ticker.tick().await;
            let nickname = tx_transport
                .engine
                .get_identity()
                .ok()
                .flatten()
                .map(|i| i.nickname)
                .unwrap_or_else(|| "Relay Linux".to_string());
            let beacon = LanBeacon {
                node_id: tx_local_id.clone(),
                nickname,
                tcp_port: tx_transport.lan_port,
            };
            if let Ok(json) = serde_json::to_vec(&beacon) {
                let mut payload = Vec::with_capacity(BEACON_MAGIC.len() + json.len());
                payload.extend_from_slice(BEACON_MAGIC);
                payload.extend_from_slice(&json);
                for target in broadcast_targets(tx_transport.discovery_port) {
                    let _ = send_socket.send_to(&payload, target).await;
                }
            }
        }
    });

    let mut buf = [0u8; 1024];
    loop {
        let Ok((len, src)) = recv_socket.recv_from(&mut buf).await else {
            tokio::time::sleep(Duration::from_millis(200)).await;
            continue;
        };
        let packet = &buf[..len];
        if !packet.starts_with(BEACON_MAGIC) {
            continue;
        }
        let Ok(beacon) = serde_json::from_slice::<LanBeacon>(&packet[BEACON_MAGIC.len()..]) else {
            continue;
        };
        if beacon.node_id == local_id {
            continue;
        }

        let peer_addr = SocketAddr::new(src.ip(), beacon.tcp_port);
        let peer_key = format!("lan:{}", peer_addr);
        let ip_prefix = format!("lan:{}:", src.ip());
        let already_connected = transport
            .outgoing
            .read()
            .await
            .keys()
            .any(|k| k.starts_with(&ip_prefix));

        {
            let mut peers = transport.peers.write().await;
            peers.insert(
                peer_key.clone(),
                LanPeer {
                    id: peer_key.clone(),
                    name: beacon.nickname,
                    endpoint: peer_addr,
                    active: already_connected,
                    last_seen: Instant::now(),
                },
            );
        }
        let _ = transport.refresh_tx.send(());

        // Deterministic tie-breaker so only one side initiates the TCP connection
        if !already_connected && local_id < beacon.node_id {
            let t = transport.clone();
            tokio::spawn(async move {
                tcp::connect_peer(t, peer_addr).await;
            });
        }
    }
}

/// Returns both global broadcast (`255.255.255.255`) and the active LAN `/24`
/// directed broadcast (e.g. `192.168.1.255`) so routers that filter limited
/// broadcasts still pass Relay beacons seamlessly between PC and Android.
fn broadcast_targets(port: u16) -> Vec<SocketAddrV4> {
    let mut targets = vec![SocketAddrV4::new(Ipv4Addr::BROADCAST, port)];
    if let Ok(probe) = std::net::UdpSocket::bind("0.0.0.0:0") {
        if probe.connect("192.0.2.1:80").is_ok() {
            if let Ok(SocketAddr::V4(local)) = probe.local_addr() {
                let oct = local.ip().octets();
                if oct[0] != 127 {
                    let directed = Ipv4Addr::new(oct[0], oct[1], oct[2], 255);
                    if directed != Ipv4Addr::BROADCAST {
                        targets.push(SocketAddrV4::new(directed, port));
                    }
                }
            }
        }
    }
    targets
}
