use super::*;

#[test]
fn simultaneous_qr_scan_converges_noise_handshake() {
    let (alice, bob, _alice_dir, _bob_dir) = engine_pair();
    let bob_contact = alice
        .add_contact_from_qr(bob.qr_payload().unwrap())
        .unwrap();
    let alice_contact = bob
        .add_contact_from_qr(alice.qr_payload().unwrap())
        .unwrap();
    exchange(&alice, &bob);
    assert_eq!(alice.get_stats().unwrap().active_sessions, 1);
    assert_eq!(bob.get_stats().unwrap().active_sessions, 1);

    alice
        .send_text_message(bob_contact.direct_chat_id.clone(), "от Алисы".into(), None)
        .unwrap();
    bob.send_text_message(alice_contact.direct_chat_id.clone(), "от Боба".into(), None)
        .unwrap();
    exchange(&alice, &bob);

    let bob_msgs = bob
        .get_messages(alice_contact.direct_chat_id.clone(), 50, None)
        .unwrap();
    let alice_msgs = alice
        .get_messages(bob_contact.direct_chat_id.clone(), 50, None)
        .unwrap();
    assert!(bob_msgs.iter().any(|m| m.text == "от Алисы"));
    assert!(alice_msgs.iter().any(|m| m.text == "от Боба"));
}

#[test]
fn noise_session_recovers_after_peer_restart() {
    let (alice, bob, _alice_dir, bob_dir) = engine_pair();
    let contact = alice
        .add_contact_from_qr(bob.qr_payload().unwrap())
        .unwrap();
    exchange(&alice, &bob);
    assert_eq!(alice.get_stats().unwrap().active_sessions, 1);
    assert_eq!(bob.get_stats().unwrap().active_sessions, 1);

    // Simulate Bob restarting the app and losing in-memory Noise sessions.
    drop(bob);
    let bob = open_test_engine(&bob_dir);
    assert_eq!(bob.get_stats().unwrap().active_sessions, 0);

    // Alice still has her old Noise session; her first packet triggers
    // automatic Noise recovery on Bob.
    alice
        .send_text_message(contact.direct_chat_id.clone(), "первое".into(), None)
        .unwrap();
    exchange(&alice, &bob);
    assert_eq!(alice.get_stats().unwrap().active_sessions, 1);
    assert_eq!(bob.get_stats().unwrap().active_sessions, 1);

    // Subsequent direct messages flow seamlessly in both directions, and the
    // pre-recovery message queued during restart is also re-encrypted and delivered.
    alice
        .send_text_message(
            contact.direct_chat_id.clone(),
            "после рестарта".into(),
            None,
        )
        .unwrap();
    exchange(&alice, &bob);
    let bob_msgs = bob.get_messages(contact.direct_chat_id, 50, None).unwrap();
    assert!(bob_msgs.iter().any(|m| m.text == "первое"));
    assert!(bob_msgs.iter().any(|m| m.text == "после рестарта"));
}

#[test]
fn sqlite_keys_are_encrypted_with_kek_and_session_can_seal() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("relay.sqlite");
    let engine = open_test_engine(&dir);
    engine.init_identity("Vault".into()).unwrap();
    let me = engine.require_identity().unwrap();
    let ed_sec = me.secret_ed25519().unwrap();
    let x_sec = me.secret_x25519().unwrap();
    drop(me);

    // Raw secret keys must NEVER appear in plaintext inside the SQLite file.
    let sqlite_bytes = std::fs::read(&db_path).unwrap();
    assert!(!sqlite_bytes.windows(32).any(|w| w == *ed_sec));
    assert!(!sqlite_bytes.windows(32).any(|w| w == *x_sec));

    // Wrong KEK cannot open the database.
    let wrong_kek = vec![0x99u8; 32];
    assert!(RelayEngine::new(
        db_path.to_string_lossy().into_owned(),
        dir.path().join("media").to_string_lossy().into_owned(),
        wrong_kek,
    )
    .is_err());

    // Sealing wipes session identity; unlocking restores it.
    engine.seal_session();
    assert!(engine.get_identity().unwrap().is_none());
    let right_kek = test_kek_for(&db_path.to_string_lossy());
    engine.unlock_session(right_kek).unwrap();
    assert_eq!(engine.get_identity().unwrap().unwrap().nickname, "Vault");
}

#[test]
fn key_rotation_cross_signing_preserves_trust_and_continues_chat() {
    let (alice, bob, _a, _b) = engine_pair();
    let bob_contact = alice
        .add_contact_from_qr(bob.qr_payload().unwrap())
        .unwrap();
    let alice_contact = bob
        .add_contact_from_qr(alice.qr_payload().unwrap())
        .unwrap();
    assert!(alice_contact.verified);
    exchange(&alice, &bob);
    alice
        .send_text_message(
            bob_contact.direct_chat_id.clone(),
            "до ротации".into(),
            None,
        )
        .unwrap();
    exchange(&alice, &bob);

    let old_alice_id = alice.get_identity().unwrap().unwrap().user_id;
    // One-tap fast rotation!
    let rotated = alice.rotate_identity(None).unwrap();
    assert_ne!(rotated.user_id, old_alice_id);
    assert_eq!(rotated.rotation_seq, 1);

    // Deliver KeyRotationCert to Bob.
    exchange(&alice, &bob);
    let bob_contacts = bob.list_contacts().unwrap();
    let alice_on_bob = bob_contacts
        .iter()
        .find(|c| c.user_id == rotated.user_id)
        .expect("Bob must seamlessly update Alice's key via Cross-Signing");
    assert!(
        alice_on_bob.verified,
        "trust must be preserved without losing verified status"
    );
    assert!(!alice_on_bob.key_changed_warning);

    let bob_msgs = bob
        .get_messages(alice_on_bob.direct_chat_id.clone(), 50, None)
        .unwrap();
    assert!(bob_msgs.iter().any(|m| m.text == "до ротации"));
    assert!(bob_msgs
        .iter()
        .any(|m| m.kind == MessageKind::System && m.text.contains("Cross-Signing")));

    // Subsequent message with new key works seamlessly.
    alice
        .send_text_message(
            alice
                .list_contacts()
                .unwrap()
                .into_iter()
                .find(|c| c.nickname == "Bob")
                .unwrap()
                .direct_chat_id,
            "после ротации".into(),
            None,
        )
        .unwrap();
    exchange(&alice, &bob);
    let bob_msgs_after = bob
        .get_messages(alice_on_bob.direct_chat_id.clone(), 50, None)
        .unwrap();
    assert!(bob_msgs_after.iter().any(|m| m.text == "после ротации"));
}

#[test]
fn emergency_revocation_and_manual_qr_reverification() {
    let (alice, bob, _a, _b) = engine_pair();
    let contact_on_alice = alice
        .add_contact_from_qr(bob.qr_payload().unwrap())
        .unwrap();
    let contact_on_bob = bob
        .add_contact_from_qr(alice.qr_payload().unwrap())
        .unwrap();
    assert!(contact_on_bob.verified);
    exchange(&alice, &bob);

    // Alice saved her offline Revocation Key at profile creation.
    let revoke_bundle = alice.export_revocation_key().unwrap();
    // Device stolen -> Alice revokes with offline bundle on a new identity.
    let new_alice = alice
        .revoke_identity_with_key(revoke_bundle, "Телефон украден".into())
        .unwrap();
    assert_ne!(new_alice.user_id, contact_on_bob.user_id);
    let _ = contact_on_alice;

    exchange(&alice, &bob);
    let bob_contacts = bob.list_contacts().unwrap();
    let flagged = bob_contacts
        .iter()
        .find(|c| c.user_id == new_alice.user_id)
        .expect("Bob must see replacement key flagged as revoked/unverified");
    assert!(!flagged.verified);
    assert!(flagged.key_changed_warning);
    assert!(flagged.revoked);

    // Inspecting new QR warns about revoked key.
    let inspection = bob.inspect_qr_payload(alice.qr_payload().unwrap()).unwrap();
    assert_eq!(inspection.status, QrContactStatus::KeyRevoked);

    // Manual QR re-verification clears warning and restores trust.
    let verified = bob
        .verify_contact_qr(flagged.user_id.clone(), alice.qr_payload().unwrap(), true)
        .unwrap();
    assert!(verified.verified);
    assert!(!verified.key_changed_warning);
    assert!(!verified.revoked);
}

#[test]
fn group_hash_ratchet_forward_secrecy_and_out_of_order_delivery() {
    let (alice, bob, _a, _b) = engine_pair();
    let group = alice.create_group("Храповик".into()).unwrap();
    let qr = alice.export_group_qr(group.group_id.clone()).unwrap();
    bob.join_group_from_qr(qr).unwrap();
    exchange(&alice, &bob);

    // Deliver msg-0 first so Bob initializes Alice's receiving chain at index 1.
    alice
        .send_text_message(group.group_id.clone(), "msg-0".into(), None)
        .unwrap();
    let frames_0 = alice.pop_outbound_packets(65536, 64).unwrap();
    let (_, raw_pkt_0) = decode_frame(&frames_0[0].bytes).unwrap();
    let pkt_0 = MeshPacket::decode(raw_pkt_0).unwrap();
    for f in frames_0 {
        bob.on_bytes_received("ble".into(), f.bytes).unwrap();
    }

    // Now send msg-1, msg-2, msg-3 and deliver msg-3 BEFORE msg-1 and msg-2!
    alice
        .send_text_message(group.group_id.clone(), "msg-1".into(), None)
        .unwrap();
    let frames_1 = alice.pop_outbound_packets(65536, 64).unwrap();
    alice
        .send_text_message(group.group_id.clone(), "msg-2".into(), None)
        .unwrap();
    let frames_2 = alice.pop_outbound_packets(65536, 64).unwrap();
    alice
        .send_text_message(group.group_id.clone(), "msg-3".into(), None)
        .unwrap();
    let frames_3 = alice.pop_outbound_packets(65536, 64).unwrap();

    for f in frames_3 {
        bob.on_bytes_received("ble".into(), f.bytes).unwrap();
    }
    for f in frames_1 {
        bob.on_bytes_received("ble".into(), f.bytes).unwrap();
    }
    for f in frames_2 {
        bob.on_bytes_received("ble".into(), f.bytes).unwrap();
    }

    let msgs = bob.get_messages(group.group_id.clone(), 50, None).unwrap();
    assert!(msgs.iter().any(|m| m.text == "msg-0"));
    assert!(msgs.iter().any(|m| m.text == "msg-1"));
    assert!(msgs.iter().any(|m| m.text == "msg-2"));
    assert!(msgs.iter().any(|m| m.text == "msg-3"));

    // Verify Alice's ChainKey advanced to >= 4 and leaked ChainKey_4 cannot decrypt msg-0!
    let alice_id = alice.get_identity().unwrap().unwrap().user_id;
    let (idx, ck4) = alice
        .db
        .load_sender_chain(&group.group_id, &alice_id, 1)
        .unwrap()
        .unwrap();
    assert!(idx >= 4);
    let mk4 = blake3_kdf(&ck4, b"msg");
    let payload_0 = GroupCipherPayload::decode(&pkt_0.payload).unwrap();
    let aad_0 = bincode::serialize(&pkt_0.header).unwrap();
    assert!(
        crypto::aead_decrypt(&mk4, &pkt_0.header.nonce, &aad_0, &payload_0.ciphertext).is_err()
    );
    // Verify skipped keys for 1 and 2 were consumed and erased from DB.
    assert!(bob
        .db
        .take_skipped_message_key(&group.group_id, &alice_id, 1, 1)
        .unwrap()
        .is_none());
    assert!(bob
        .db
        .take_skipped_message_key(&group.group_id, &alice_id, 1, 2)
        .unwrap()
        .is_none());
}

#[test]
fn padding_buckets_and_jitter_mask_traffic_metadata() {
    let (alice, bob, _a, _b) = engine_pair();
    let contact = alice
        .add_contact_from_qr(bob.qr_payload().unwrap())
        .unwrap();
    exchange(&alice, &bob);

    alice
        .send_text_message(contact.direct_chat_id.clone(), "ок".into(), None)
        .unwrap();
    let ok_frames = alice.pop_outbound_packets(65536, 16).unwrap();
    assert!(!ok_frames.is_empty());
    assert!(
        (50..=400).contains(&ok_frames[0].jitter_delay_ms),
        "jitter must be in 50..=400ms, got {}",
        ok_frames[0].jitter_delay_ms
    );
    let (_, raw_ok) = decode_frame(&ok_frames[0].bytes).unwrap();
    let pkt_ok = MeshPacket::decode(raw_ok).unwrap();
    assert!(
        crypto::PADDING_BUCKETS.contains(&pkt_ok.payload.len()),
        "padded payload size {} must be a fixed bucket",
        pkt_ok.payload.len()
    );
}

#[test]
fn adaptive_pow_and_spray_reputation_work() {
    let (alice, bob, _a, _b) = engine_pair();
    assert_eq!(alice.get_stats().unwrap().pow_difficulty_bits, 14);
    assert_eq!(alice.get_stats().unwrap().transit_pow_difficulty_bits, 14);

    // Simulate flood on Bob to trigger adaptive PoW escalation.
    for i in 0..45 {
        let _ = bob.on_bytes_received(format!("flooder-{i}"), b"bad".to_vec());
        bob.record_inbound_traffic_and_update_pow();
    }
    assert!(bob.get_stats().unwrap().transit_pow_difficulty_bits >= 18);

    // Verify K-disjoint spray (K=3) picks top-3 highest reputation neighbors.
    let contact = alice
        .add_contact_from_qr(bob.qr_payload().unwrap())
        .unwrap();
    exchange(&alice, &bob);
    alice.db.record_peer_ack_or_progress("peer-good-1").unwrap();
    alice.db.record_peer_ack_or_progress("peer-good-2").unwrap();
    alice.db.record_peer_ack_or_progress("peer-good-3").unwrap();
    alice.db.record_peer_drop("peer-blackhole").unwrap();
    alice.db.record_peer_drop("peer-blackhole").unwrap();

    alice
        .send_text_message(contact.direct_chat_id, "spray".into(), None)
        .unwrap();
    let peers = vec![
        "peer-blackhole".into(),
        "peer-good-1".into(),
        "peer-good-2".into(),
        "peer-good-3".into(),
    ];
    let out = alice.pop_outbound_for_peers(4096, 64, peers).unwrap();
    let first_text = out.iter().find(|p| p.kind == "TEXT").unwrap();
    assert_eq!(first_text.target_peers.len(), 3);
    assert!(!first_text
        .target_peers
        .contains(&"peer-blackhole".to_string()));
}

#[test]
fn rotate_identity_handles_deleted_direct_chat_without_fk_error() {
    let (alice, bob, _a, _b) = engine_pair();
    let bob_contact = alice
        .add_contact_from_qr(bob.qr_payload().unwrap())
        .unwrap();
    // User deletes the direct chat locally, leaving the contact row intact.
    alice
        .delete_chat(bob_contact.direct_chat_id, false)
        .unwrap();
    // Fast 1-tap rotation must still succeed without FOREIGN KEY error!
    let rotated = alice.rotate_identity(None).unwrap();
    assert_eq!(rotated.rotation_seq, 1);
}
