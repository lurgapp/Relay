use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use relay_core::{EngineEvents, MessageStatus, RelayEngine, RelayError};
use tokio::sync::mpsc;
use zeroize::Zeroizing;

use super::{tcp, LanTransport};

fn temp_engine(label: &str) -> (Arc<RelayEngine>, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!(
        "relay-desktop-e2e-{label}-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let db = dir.join("relay.db");
    let media = dir.join("media");
    let key = Zeroizing::new(vec![0x42u8; 32]);
    let engine = RelayEngine::open(
        db.to_string_lossy().to_string(),
        media.to_string_lossy().to_string(),
        key,
    )
    .unwrap();
    (engine, dir)
}

#[tokio::test]
async fn tcp_framing_broadcast_and_noise_e2ee_roundtrip() {
    let (eng_a, dir_a) = temp_engine("alice");
    let (eng_b, dir_b) = temp_engine("bob");

    eng_a.init_identity("Alice".into()).unwrap();
    eng_b.init_identity("Bob".into()).unwrap();

    // Pick two ephemeral localhost ports
    let probe_b = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port_b = probe_b.local_addr().unwrap().port();
    drop(probe_b);
    let probe_a = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port_a = probe_a.local_addr().unwrap().port();
    drop(probe_a);

    let (ev_tx_a, mut ev_rx_a) = mpsc::unbounded_channel::<EngineEvents>();
    let (rf_tx_a, _rf_rx_a) = mpsc::unbounded_channel::<()>();
    let (ev_tx_b, mut ev_rx_b) = mpsc::unbounded_channel::<EngineEvents>();
    let (rf_tx_b, _rf_rx_b) = mpsc::unbounded_channel::<()>();

    let tr_a = LanTransport::new(Arc::clone(&eng_a), port_a, 0, ev_tx_a, rf_tx_a);
    let tr_b = LanTransport::new(Arc::clone(&eng_b), port_b, 0, ev_tx_b, rf_tx_b);

    let srv_b = tr_b.clone();
    let srv_task = tokio::spawn(async move { tcp::run_tcp_server(srv_b).await });
    let pump_a = tokio::spawn(super::run_outbound_pump(tr_a.clone()));
    let pump_b = tokio::spawn(super::run_outbound_pump(tr_b.clone()));

    let deadline = Instant::now() + Duration::from_secs(3);
    while !tr_b.is_listening() && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(tr_b.is_listening(), "Bob TCP server failed to start");

    let addr_b: SocketAddr = format!("127.0.0.1:{port_b}").parse().unwrap();
    let cli_a = tr_a.clone();
    let cli_task = tokio::spawn(async move { tcp::connect_peer(cli_a, addr_b).await });

    let deadline = Instant::now() + Duration::from_secs(3);
    while (tr_a.active_peer_ids().await.is_empty() || tr_b.active_peer_ids().await.is_empty())
        && Instant::now() < deadline
    {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(!tr_a.active_peer_ids().await.is_empty());
    assert!(!tr_b.active_peer_ids().await.is_empty());

    // 1. Test Local Broadcast ("nearby"): Alice -> Bob
    eng_a
        .send_text_message("nearby".into(), "Ping nearby A->B".into(), None)
        .unwrap();
    tr_a.wake_outbound();

    let mut got_nearby_b = false;
    let deadline = Instant::now() + Duration::from_secs(6);
    while Instant::now() < deadline && !got_nearby_b {
        if let Ok(Some(ev)) = tokio::time::timeout(Duration::from_millis(250), ev_rx_b.recv()).await {
            if ev.messages.iter().any(|m| m.text == "Ping nearby A->B" && m.chat_id == "nearby") {
                got_nearby_b = true;
            }
        }
    }
    assert!(got_nearby_b, "Bob did not receive Alice's Local Broadcast");

    // 2. Test QR exchange + Noise_XX E2EE handshake + Direct E2EE messages both ways
    let qr_a = eng_a.qr_payload().unwrap();
    let qr_b = eng_b.qr_payload().unwrap();
    let contact_b_on_a = eng_a.add_contact_from_qr(qr_b).unwrap();
    let contact_a_on_b = eng_b.add_contact_from_qr(qr_a).unwrap();

    // First send triggers SessionMissing and queues Noise_XX step 1
    let first = eng_a.send_text_message(
        contact_b_on_a.direct_chat_id.clone(),
        "Secret A->B".into(),
        None,
    );
    assert!(matches!(first, Err(RelayError::SessionMissing { .. })));
    tr_a.wake_outbound();

    // Wait for Noise_XX handshake to establish on both ends
    let deadline = Instant::now() + Duration::from_secs(8);
    let mut a_ready = false;
    let mut b_ready = false;
    while Instant::now() < deadline && !(a_ready && b_ready) {
        if let Ok(Some(ev)) = tokio::time::timeout(Duration::from_millis(120), ev_rx_a.recv()).await {
            if !ev.peers.is_empty() {
                a_ready = true;
            }
        }
        if let Ok(Some(ev)) = tokio::time::timeout(Duration::from_millis(120), ev_rx_b.recv()).await {
            if !ev.peers.is_empty() {
                b_ready = true;
            }
        }
    }
    assert!(a_ready && b_ready, "Noise_XX E2EE handshake failed (a={a_ready}, b={b_ready})");

    // Send encrypted Direct message Alice -> Bob and Bob -> Alice
    let sent_a = eng_a
        .send_text_message(
            contact_b_on_a.direct_chat_id.clone(),
            "Secret A->B".into(),
            None,
        )
        .unwrap();
    tr_a.wake_outbound();

    let mut got_direct_b = false;
    let mut ack_a = false;
    let deadline = Instant::now() + Duration::from_secs(8);
    while Instant::now() < deadline && !(got_direct_b && ack_a) {
        if let Ok(Some(ev)) = tokio::time::timeout(Duration::from_millis(120), ev_rx_b.recv()).await {
            if ev.messages.iter().any(|m| m.text == "Secret A->B") {
                got_direct_b = true;
            }
        }
        if let Ok(Some(ev)) = tokio::time::timeout(Duration::from_millis(120), ev_rx_a.recv()).await {
            if ev
                .receipts
                .iter()
                .any(|r| r.message_id == sent_a.id && r.status == MessageStatus::Delivered)
            {
                ack_a = true;
            }
        }
    }
    assert!(got_direct_b, "Bob did not receive Alice's E2EE message");
    assert!(ack_a, "Alice did not receive E2EE ACK for delivered message");

    eng_b
        .send_text_message(
            contact_a_on_b.direct_chat_id.clone(),
            "Secret B->A".into(),
            None,
        )
        .unwrap();
    tr_b.wake_outbound();

    let mut got_direct_a = false;
    let deadline = Instant::now() + Duration::from_secs(8);
    while Instant::now() < deadline && !got_direct_a {
        if let Ok(Some(ev)) = tokio::time::timeout(Duration::from_millis(150), ev_rx_a.recv()).await {
            if ev.messages.iter().any(|m| m.text == "Secret B->A") {
                got_direct_a = true;
            }
        }
    }
    assert!(got_direct_a, "Alice did not receive Bob's E2EE message");

    srv_task.abort();
    cli_task.abort();
    pump_a.abort();
    pump_b.abort();
    let _ = std::fs::remove_dir_all(&dir_a);
    let _ = std::fs::remove_dir_all(&dir_b);
}
