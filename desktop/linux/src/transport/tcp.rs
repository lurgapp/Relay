use std::net::SocketAddr;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Instant;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;

use super::{LanPeer, LanTransport, MAX_WIRE_FRAME};

/// Runs the length-prefixed TCP server matching Android `WifiDirectTransport.kt`:
/// each frame is `[u32 big-endian length][RF/RLY1 payload bytes]`.
pub async fn run_tcp_server(transport: LanTransport) {
    let bind_addr = format!("0.0.0.0:{}", transport.lan_port);
    let listener = match TcpListener::bind(&bind_addr).await {
        Ok(l) => l,
        Err(err) => {
            log::warn!("Failed to bind TCP transport on {bind_addr}: {err}");
            return;
        }
    };
    transport.listening.store(true, Ordering::Relaxed);
    let _ = transport.refresh_tx.send(());
    log::info!("LAN TCP mesh transport listening on {bind_addr}");

    loop {
        let Ok((stream, addr)) = listener.accept().await else {
            continue;
        };
        let t = transport.clone();
        tokio::spawn(async move {
            handle_stream(t, stream, addr).await;
        });
    }
}

pub async fn connect_peer(transport: LanTransport, addr: SocketAddr) {
    let key = format!("lan:{addr}");
    if transport.outgoing.read().await.contains_key(&key) {
        return;
    }
    match tokio::time::timeout(
        std::time::Duration::from_secs(4),
        TcpStream::connect(addr),
    )
    .await
    {
        Ok(Ok(stream)) => {
            log::info!("Connected to LAN peer {addr}");
            handle_stream(transport, stream, addr).await;
        }
        Ok(Err(err)) => {
            log::debug!("LAN TCP connect to {addr} failed: {err}");
        }
        Err(_) => {
            log::debug!("LAN TCP connect to {addr} timed out");
        }
    }
}

async fn handle_stream(transport: LanTransport, stream: TcpStream, addr: SocketAddr) {
    let _ = stream.set_nodelay(true);
    let peer_key = format!("lan:{addr}");
    let (mut reader, mut writer) = stream.into_split();
    let (out_tx, mut out_rx) = mpsc::unbounded_channel::<Vec<u8>>();

    transport
        .outgoing
        .write()
        .await
        .insert(peer_key.clone(), out_tx);
    {
        let mut peers = transport.peers.write().await;
        peers
            .entry(peer_key.clone())
            .and_modify(|p| {
                p.active = true;
                p.last_seen = Instant::now();
            })
            .or_insert_with(|| LanPeer {
                id: peer_key.clone(),
                name: format!("Узел {}", addr.ip()),
                endpoint: addr,
                active: true,
                last_seen: Instant::now(),
            });
    }

    let eng = Arc::clone(&transport.engine);
    let pk_up = peer_key.clone();
    let _ = tokio::task::spawn_blocking(move || eng.on_link_up(pk_up)).await;
    transport.wake_outbound();
    let _ = transport.refresh_tx.send(());

    let writer_task = tokio::spawn(async move {
        while let Some(frame) = out_rx.recv().await {
            if frame.len() > MAX_WIRE_FRAME {
                continue;
            }
            let len = frame.len() as u32;
            if writer.write_all(&len.to_be_bytes()).await.is_err() {
                break;
            }
            if writer.write_all(&frame).await.is_err() {
                break;
            }
        }
    });

    let mut len_buf = [0u8; 4];
    loop {
        if reader.read_exact(&mut len_buf).await.is_err() {
            break;
        }
        let len = u32::from_be_bytes(len_buf) as usize;
        if len == 0 || len > MAX_WIRE_FRAME {
            log::warn!("Dropped malformed LAN frame length {len} from {peer_key}");
            break;
        }
        let mut frame = vec![0u8; len];
        if reader.read_exact(&mut frame).await.is_err() {
            break;
        }

        let eng = Arc::clone(&transport.engine);
        let pk = peer_key.clone();
        let rx_len = frame.len();
        match tokio::task::spawn_blocking(move || eng.on_bytes_received(pk, frame)).await {
            Ok(Ok(events)) => {
                log::debug!(
                    "RX frame from {peer_key} bytes={rx_len} msgs={} peers={} receipts={} warnings={:?}",
                    events.messages.len(),
                    events.peers.len(),
                    events.receipts.len(),
                    events.warnings
                );
                let _ = transport.events_tx.send(events);
                transport.wake_outbound();
            }
            Ok(Err(err)) => {
                log::warn!("on_bytes_received error from {peer_key}: {err}");
            }
            Err(_) => break,
        }
    }

    writer_task.abort();
    transport.outgoing.write().await.remove(&peer_key);
    if let Some(peer) = transport.peers.write().await.get_mut(&peer_key) {
        peer.active = false;
        peer.last_seen = Instant::now();
    }
    let _ = transport.refresh_tx.send(());
}
