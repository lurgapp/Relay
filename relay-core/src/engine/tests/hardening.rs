use crate::crypto::{self, derive_bootstrap_key, mine_pow, sign_packet};
use crate::db::{Database, RelayPacketMeta};

use super::*;

#[test]
fn sqlcipher_encrypts_entire_database_file_and_supports_rekey() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("relay.sqlite");
    let media_dir = dir.path().join("media");
    let key1 = Zeroizing::new(test_kek_for(&db_path.to_string_lossy()));

    let engine = RelayEngine::open(
        db_path.to_string_lossy().into_owned(),
        media_dir.to_string_lossy().into_owned(),
        key1.clone(),
    )
    .unwrap();
    engine.init_identity("CipherVault".into()).unwrap();
    engine
        .send_text_message(
            BROADCAST_CHAT_ID.into(),
            "секретный текст SQLCipher".into(),
            None,
        )
        .unwrap();
    drop(engine);

    let raw = std::fs::read(&db_path).unwrap();
    assert!(!raw.starts_with(b"SQLite format 3\0"));
    assert!(!raw.windows(11).any(|w| w == b"CipherVault"));
    assert!(!raw.windows(12).any(|w| w == b"CREATE TABLE"));
    let needle = "секретный текст SQLCipher".as_bytes();
    assert!(!raw.windows(needle.len()).any(|w| w == needle));

    // Wrong key must fail at open.
    assert!(RelayEngine::open(
        db_path.to_string_lossy().into_owned(),
        media_dir.to_string_lossy().into_owned(),
        Zeroizing::new(vec![0x77u8; 32]),
    )
    .is_err());

    // Rekey database to a new hardware key and verify old key no longer opens it.
    let reopened = RelayEngine::open(
        db_path.to_string_lossy().into_owned(),
        media_dir.to_string_lossy().into_owned(),
        key1.clone(),
    )
    .unwrap();
    let key2 = vec![0x42u8; 32];
    reopened.rekey_database(key2.clone()).unwrap();
    drop(reopened);

    assert!(RelayEngine::open(
        db_path.to_string_lossy().into_owned(),
        media_dir.to_string_lossy().into_owned(),
        key1,
    )
    .is_err());
    let with_new = RelayEngine::open(
        db_path.to_string_lossy().into_owned(),
        media_dir.to_string_lossy().into_owned(),
        Zeroizing::new(key2),
    )
    .unwrap();
    assert_eq!(
        with_new.get_identity().unwrap().unwrap().nickname,
        "CipherVault"
    );
}

#[test]
fn legacy_plaintext_sqlite_migrates_seamlessly_to_sqlcipher() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("legacy.sqlite");
    {
        let conn = rusqlite::Connection::open(&db_path).unwrap();
        conn.execute_batch(
            "CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
             INSERT INTO meta (key, value) VALUES ('legacy', '1');",
        )
        .unwrap();
    }
    let before = std::fs::read(&db_path).unwrap();
    assert!(before.starts_with(b"SQLite format 3\0"));

    let key = Zeroizing::new(vec![0x33u8; 32]);
    let engine = RelayEngine::open(
        db_path.to_string_lossy().into_owned(),
        dir.path().join("media").to_string_lossy().into_owned(),
        key.clone(),
    )
    .unwrap();
    drop(engine);

    let after = std::fs::read(&db_path).unwrap();
    assert!(!after.starts_with(b"SQLite format 3\0"));
    assert!(RelayEngine::open(
        db_path.to_string_lossy().into_owned(),
        dir.path().join("media").to_string_lossy().into_owned(),
        Zeroizing::new(vec![0x99u8; 32]),
    )
    .is_err());
    assert!(RelayEngine::open(
        db_path.to_string_lossy().into_owned(),
        dir.path().join("media").to_string_lossy().into_owned(),
        key,
    )
    .is_ok());
}

#[test]
fn bootstrap_rejects_application_frames_until_noise_transport_state() {
    let (alice, bob, _a, _b) = engine_pair();
    let carol_dir = tempfile::tempdir().unwrap();
    let carol = open_test_engine(&carol_dir);
    carol.init_identity("Carol".into()).unwrap();

    let bob_contact = alice
        .add_contact_from_qr(bob.qr_payload().unwrap())
        .unwrap();
    let _alice_contact = bob
        .add_contact_from_qr(alice.qr_payload().unwrap())
        .unwrap();

    // Before Noise_XX completes, sending TEXT or MEDIA must fail with SessionMissing.
    let err = alice
        .send_text_message(bob_contact.direct_chat_id.clone(), "early".into(), None)
        .unwrap_err();
    assert!(matches!(err, RelayError::SessionMissing { .. }));
    assert!(alice
        .get_messages(bob_contact.direct_chat_id.clone(), 10, None)
        .unwrap()
        .is_empty());

    // Only NoiseHandshake packets are allowed in outbox during Bootstrap.
    let outbound = alice.pop_outbound_packets(4096, 64).unwrap();
    assert!(!outbound.is_empty());
    assert!(outbound.iter().all(|p| p.kind == "NOISE"));

    // Craft a valid signed + PoW TEXT packet encrypted with CryptoMode::Bootstrap.
    let alice_id = alice.require_identity().unwrap();
    let bob_x: [u8; 32] = bob_contact.x25519_public_key.clone().try_into().unwrap();
    let bob_pub = x25519_dalek::PublicKey::from(bob_x);
    let eph = x25519_dalek::StaticSecret::from(crypto::secure_random::<32>());
    let shared = eph.diffie_hellman(&bob_pub);
    let tag = crypto::routing_tag(&shared);
    let env = Envelope {
        version: PROTOCOL_VERSION,
        sender_id: alice_id.user_id(),
        sender_name: "Alice".into(),
        message_id: new_message_id(),
        chat_id: bob_contact.direct_chat_id.clone(),
        timestamp_ms: now_ms(),
        body: EnvelopeBody::Text {
            text: "forged-bootstrap-text".into(),
            reply_to: None,
            ttl_after_read_sec: None,
        },
    };
    let padded = crypto::pad_iso7816_4(&env.encode().unwrap(), 16).unwrap();
    let nonce = crypto::random_nonce();
    let header = PacketHeader {
        version: PROTOCOL_VERSION,
        kind: WireKind::Text,
        packet_id: new_packet_id(),
        sender_id: alice_id.user_id(),
        sender_ed25519: alice_id.ed25519_public(),
        sender_x25519: alice_id.x25519_public(),
        ephemeral_x25519: x25519_dalek::PublicKey::from(&eph).to_bytes(),
        recipient_tag: tag,
        created_at_ms: now_ms(),
        expires_at_ms: now_ms() + RELAY_RETENTION_MS,
        crypto: CryptoMode::Bootstrap,
        nonce,
        payload_len: (padded.len() + 16) as u32,
    };
    let aad = bincode::serialize(&header).unwrap();
    let key = alice_id
        .with_x25519_secret(|xs| Ok(derive_bootstrap_key(xs, &bob_pub)))
        .unwrap();
    let ct = crypto::aead_encrypt(&key, &nonce, &aad, &padded).unwrap();
    let mut forged = alice_id
        .with_signing_key(|sk| sign_packet(header, ct, sk))
        .unwrap();
    forged.ttl = 5;
    mine_pow(&mut forged, 14);
    let wire = forged.encode().unwrap();

    // Neither recipient (Bob) nor transit relay (Carol) may accept Bootstrap TEXT.
    let bob_events = bob.on_bytes_received("ble".into(), wire.clone()).unwrap();
    assert!(!bob_events.warnings.is_empty());
    assert!(bob
        .get_messages(bob_contact.direct_chat_id.clone(), 10, None)
        .unwrap()
        .is_empty());

    let carol_events = carol.on_bytes_received("ble".into(), wire).unwrap();
    assert!(!carol_events.warnings.is_empty());
    assert_eq!(carol.get_stats().unwrap().relay_pool_packets, 0);
}

#[test]
fn relay_pool_enforces_five_percent_per_sender_and_per_tag_quota() {
    let db = Database::open_in_memory().unwrap();
    let quota = 100_000u64; // 5% = 5_000 bytes
    let sender_a = [0x11u8; 32];
    let sender_b = [0x22u8; 32];
    let shared_tag = [0xAAu8; 16];
    let expires = now_ms() + 60_000;
    let payload = vec![0x5Au8; 1_000];

    // Sender A fills exactly 5 * 1000 = 5000 bytes (5%).
    for i in 0..5u8 {
        let mut pid = [i; 16];
        pid[15] = i;
        let mut tag = [0x30u8; 16];
        tag[0] = i;
        assert!(db
            .store_relay_packet(RelayPacketMeta {
                packet_id: &pid,
                bytes: &payload,
                kind: "TEXT",
                ttl: 5,
                sender_ed25519: &sender_a,
                routing_tag: &tag,
                pow_bits: 14,
                link_peer_id: "peer-a",
                quota_bytes: quota,
                expires_at_ms: expires,
            })
            .unwrap());
    }
    // 6th packet from Sender A exceeds 5% per-sender quota -> rejected.
    assert!(!db
        .store_relay_packet(RelayPacketMeta {
            packet_id: &[0x99u8; 16],
            bytes: &payload,
            kind: "TEXT",
            ttl: 5,
            sender_ed25519: &sender_a,
            routing_tag: &[0x99u8; 16],
            pow_bits: 14,
            link_peer_id: "peer-a",
            quota_bytes: quota,
            expires_at_ms: expires,
        })
        .unwrap());

    // Multiple senders targeting the same routing_tag also hit 5% per-tag quota.
    for i in 0..5u8 {
        let mut pid = [0x70u8; 16];
        pid[0] = i;
        let mut sender = [0x40u8; 32];
        sender[0] = i;
        assert!(db
            .store_relay_packet(RelayPacketMeta {
                packet_id: &pid,
                bytes: &payload,
                kind: "TEXT",
                ttl: 5,
                sender_ed25519: &sender,
                routing_tag: &shared_tag,
                pow_bits: 14,
                link_peer_id: "peer-b",
                quota_bytes: quota,
                expires_at_ms: expires,
            })
            .unwrap());
    }
    assert!(!db
        .store_relay_packet(RelayPacketMeta {
            packet_id: &[0x88u8; 16],
            bytes: &payload,
            kind: "TEXT",
            ttl: 5,
            sender_ed25519: &sender_b,
            routing_tag: &shared_tag,
            pow_bits: 14,
            link_peer_id: "peer-b",
            quota_bytes: quota,
            expires_at_ms: expires,
        })
        .unwrap());
}

#[test]
fn relay_pool_evicts_min_pow_and_lowest_reputation_protecting_trusted() {
    let dir = tempfile::tempdir().unwrap();
    let engine = open_test_engine(&dir);
    engine.init_identity("Transit".into()).unwrap();

    let friend_dir = tempfile::tempdir().unwrap();
    let friend = open_test_engine(&friend_dir);
    friend.init_identity("Friend".into()).unwrap();
    let friend_contact = engine
        .add_contact_from_qr(friend.qr_payload().unwrap())
        .unwrap();
    let trusted_ed: [u8; 32] = friend_contact.ed25519_public_key.try_into().unwrap();
    let group = engine.create_group("ProtectedGroup".into()).unwrap();
    let group_tag: [u8; 16] = hex::decode(&group.group_id).unwrap().try_into().unwrap();

    engine.db.record_peer_drop("low-rep").unwrap();
    engine.db.record_peer_drop("low-rep").unwrap();
    engine.db.record_peer_ack_or_progress("high-rep").unwrap();
    engine.db.record_peer_ack_or_progress("high-rep").unwrap();

    // Quota = 20_000 bytes => 5% = 1_000 bytes; 4 * 500 = 2_000 (Wait: 4 * 1000? Let's use quota 40_000 => 5% = 2000, 20 packets? Better: 100_000 quota with 5_000-byte packets => 20 packets fill buffer).
    // Here: quota = 50_000, 5% = 2_500, each packet = 2_500 bytes -> 20 packets fill 50_000 bytes.
    let quota = 50_000u64;
    let pkt_bytes = vec![0x33u8; 2_500];
    let expires = now_ms() + 60_000;

    let trusted_pid = [0x01u8; 16];
    assert!(engine
        .db
        .store_relay_packet(RelayPacketMeta {
            packet_id: &trusted_pid,
            bytes: &pkt_bytes,
            kind: "TEXT",
            ttl: 5,
            sender_ed25519: &trusted_ed,
            routing_tag: &[0x10u8; 16],
            pow_bits: 14,
            link_peer_id: "low-rep",
            quota_bytes: quota,
            expires_at_ms: expires,
        })
        .unwrap());

    let group_pid = [0x02u8; 16];
    assert!(engine
        .db
        .store_relay_packet(RelayPacketMeta {
            packet_id: &group_pid,
            bytes: &pkt_bytes,
            kind: "GROUP_MESSAGE",
            ttl: 5,
            sender_ed25519: &[0xEEu8; 32],
            routing_tag: &group_tag,
            pow_bits: 14,
            link_peer_id: "low-rep",
            quota_bytes: quota,
            expires_at_ms: expires,
        })
        .unwrap());

    let low_pow_low_rep_pid = [0x03u8; 16];
    assert!(engine
        .db
        .store_relay_packet(RelayPacketMeta {
            packet_id: &low_pow_low_rep_pid,
            bytes: &pkt_bytes,
            kind: "TEXT",
            ttl: 5,
            sender_ed25519: &[0x81u8; 32],
            routing_tag: &[0x81u8; 16],
            pow_bits: 14,
            link_peer_id: "low-rep",
            quota_bytes: quota,
            expires_at_ms: expires,
        })
        .unwrap());

    let low_pow_high_rep_pid = [0x04u8; 16];
    assert!(engine
        .db
        .store_relay_packet(RelayPacketMeta {
            packet_id: &low_pow_high_rep_pid,
            bytes: &pkt_bytes,
            kind: "TEXT",
            ttl: 5,
            sender_ed25519: &[0x82u8; 32],
            routing_tag: &[0x82u8; 16],
            pow_bits: 14,
            link_peer_id: "high-rep",
            quota_bytes: quota,
            expires_at_ms: expires,
        })
        .unwrap());

    // Fill the remaining 16 slots (16 * 2500 = 40_000 -> total 50_000) with higher PoW (18 bits).
    for i in 5u8..21 {
        let pid = [i; 16];
        let key = [i + 100; 32];
        let tag = [i + 100; 16];
        assert!(engine
            .db
            .store_relay_packet(RelayPacketMeta {
                packet_id: &pid,
                bytes: &pkt_bytes,
                kind: "TEXT",
                ttl: 5,
                sender_ed25519: &key,
                routing_tag: &tag,
                pow_bits: 18,
                link_peer_id: "high-rep",
                quota_bytes: quota,
                expires_at_ms: expires,
            })
            .unwrap());
    }

    // Incoming 18-bit PoW packet triggers eviction: must evict low_pow_low_rep_pid first!
    let newcomer_pid = [0xF1u8; 16];
    assert!(engine
        .db
        .store_relay_packet(RelayPacketMeta {
            packet_id: &newcomer_pid,
            bytes: &pkt_bytes,
            kind: "TEXT",
            ttl: 5,
            sender_ed25519: &[0xF1u8; 32],
            routing_tag: &[0xF1u8; 16],
            pow_bits: 18,
            link_peer_id: "high-rep",
            quota_bytes: quota,
            expires_at_ms: expires,
        })
        .unwrap());

    let remaining: Vec<[u8; 16]> = engine
        .db
        .next_relay_packets(now_ms(), 64)
        .unwrap()
        .into_iter()
        .map(|p| p.packet_id)
        .collect();
    assert!(!remaining.contains(&low_pow_low_rep_pid));
    assert!(remaining.contains(&low_pow_high_rep_pid));
    assert!(remaining.contains(&trusted_pid));
    assert!(remaining.contains(&group_pid));
    assert!(remaining.contains(&newcomer_pid));

    // Next eviction evicts low_pow_high_rep_pid while keeping trusted_pid and group_pid.
    assert!(engine
        .db
        .store_relay_packet(RelayPacketMeta {
            packet_id: &[0xF2u8; 16],
            bytes: &pkt_bytes,
            kind: "TEXT",
            ttl: 5,
            sender_ed25519: &[0xF2u8; 32],
            routing_tag: &[0xF2u8; 16],
            pow_bits: 18,
            link_peer_id: "high-rep",
            quota_bytes: quota,
            expires_at_ms: expires,
        })
        .unwrap());
    let remaining2: Vec<[u8; 16]> = engine
        .db
        .next_relay_packets(now_ms(), 64)
        .unwrap()
        .into_iter()
        .map(|p| p.packet_id)
        .collect();
    assert!(!remaining2.contains(&low_pow_high_rep_pid));
    assert!(remaining2.contains(&trusted_pid));
    assert!(remaining2.contains(&group_pid));
}

#[test]
fn panic_wipe_then_rekey_keeps_database_openable_with_fresh_key_only() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir
        .path()
        .join("relay.sqlite")
        .to_string_lossy()
        .into_owned();
    let media = dir.path().join("media").to_string_lossy().into_owned();
    let old_key = Zeroizing::new(vec![0x11u8; 32]);
    let engine = RelayEngine::open(db_path.clone(), media.clone(), old_key.clone()).unwrap();
    engine.init_identity("Wipe".into()).unwrap();
    engine.panic_wipe().unwrap();

    let fresh = vec![0x22u8; 32];
    engine.rekey_database(fresh.clone()).unwrap();
    drop(engine);

    assert!(RelayEngine::open(db_path.clone(), media.clone(), old_key).is_err());
    let reopened = RelayEngine::open(db_path, media, Zeroizing::new(fresh)).unwrap();
    assert!(reopened.get_identity().unwrap().is_none());
}
