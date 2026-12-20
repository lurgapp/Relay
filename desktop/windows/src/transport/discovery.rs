use std::collections::HashSet;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::time::{Duration, Instant};

use if_addrs::{get_if_addrs, IfAddr};
use serde::{Deserialize, Serialize};
use socket2::{Domain, Protocol, Socket, Type};
use tokio::net::UdpSocket;

use super::{tcp, LanPeer, LanTransport};

const BEACON_MAGIC: &[u8] = b"RLY_LAN1:";

#[derive(Debug, Serialize, Deserialize)]
struct LanBeacon {
    node_id: String,
    nickname: String,
    tcp_port: u16,
}

fn bind_discovery_socket(port: u16) -> std::io::Result<UdpSocket> {
    let sock = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    // Allow clean re-binds on Windows (e.g. quick app restart while TIME_WAIT/socket lingers)
    // and coexistence with other UDP listeners on the discovery port.
    sock.set_reuse_address(true)?;
    sock.set_broadcast(true)?;
    sock.set_nonblocking(true)?;
    let addr = SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, port);
    sock.bind(&addr.into())?;
    let std_sock: std::net::UdpSocket = sock.into();
    UdpSocket::from_std(std_sock)
}

/// Zero-config LAN peer discovery using UDP broadcast beacons.
/// Sends beacons to `255.255.255.255` AND to every active non-loopback IPv4
/// interface's directed subnet broadcast address so Windows laptops reliably
/// discover Android devices on the same Wi-Fi (including multi-NIC setups with
/// VPN, Hyper-V, WSL, or VirtualBox adapters).
pub async fn run_lan_discovery(transport: LanTransport) {
    let socket = match bind_discovery_socket(transport.discovery_port) {
        Ok(s) => s,
        Err(err) => {
            log::warn!(
                "UDP discovery port {} busy ({err}); continuing without auto-discovery",
                transport.discovery_port
            );
            return;
        }
    };
    log::info!(
        "LAN UDP discovery listening on port {} (SO_REUSEADDR + multi-NIC broadcast)",
        transport.discovery_port
    );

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
                .unwrap_or_else(|| "Relay Windows".to_string());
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
        let peer_key = format!("lan:{peer_addr}");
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

/// Enumerates all active IPv4 network interfaces via OS APIs (`GetAdaptersAddresses`
/// on Windows) and returns global broadcast (`255.255.255.255`) plus each subnet's
/// directed broadcast address `(ip & netmask) | !netmask`.
pub fn broadcast_targets(port: u16) -> Vec<SocketAddrV4> {
    let mut seen: HashSet<Ipv4Addr> = HashSet::new();
    let mut targets = Vec::new();

    seen.insert(Ipv4Addr::BROADCAST);
    targets.push(SocketAddrV4::new(Ipv4Addr::BROADCAST, port));

    if let Ok(ifaces) = get_if_addrs() {
        for iface in ifaces {
            if iface.is_loopback() {
                continue;
            }
            if let IfAddr::V4(v4) = iface.addr {
                if v4.ip.is_loopback() || v4.ip.is_unspecified() {
                    continue;
                }
                let bcast = v4.broadcast.unwrap_or_else(|| {
                    let ip_u = u32::from(v4.ip);
                    let mask_u = u32::from(v4.netmask);
                    Ipv4Addr::from((ip_u & mask_u) | !mask_u)
                });
                if !bcast.is_loopback() && !bcast.is_unspecified() && seen.insert(bcast) {
                    targets.push(SocketAddrV4::new(bcast, port));
                }
            }
        }
    }

    // Fallback probe in case interface enumeration returned only limited broadcast
    if targets.len() == 1 {
        if let Ok(probe) = std::net::UdpSocket::bind("0.0.0.0:0") {
            if probe.connect("192.0.2.1:80").is_ok() {
                if let Ok(SocketAddr::V4(local)) = probe.local_addr() {
                    let oct = local.ip().octets();
                    if oct[0] != 127 {
                        let directed = Ipv4Addr::new(oct[0], oct[1], oct[2], 255);
                        if seen.insert(directed) {
                            targets.push(SocketAddrV4::new(directed, port));
                        }
                    }
                }
            }
        }
    }

    targets
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn broadcast_targets_always_includes_global_broadcast() {
        let targets = broadcast_targets(47472);
        assert!(targets.contains(&SocketAddrV4::new(Ipv4Addr::BROADCAST, 47472)));
        assert!(targets.iter().all(|t| t.port() == 47472));
    }
}
