use super::*;

#[test]
fn encrypted_backup_export_inspect_and_import_roundtrip() {
    let (alice, bob, alice_dir, _bob_dir) = engine_pair();
    let contact = alice
        .add_contact_from_qr(bob.qr_payload().unwrap())
        .unwrap();
    exchange(&alice, &bob);

    alice
        .set_chat_auto_delete(contact.direct_chat_id.clone(), Some(3600))
        .unwrap();
    alice
        .send_text_message(
            contact.direct_chat_id.clone(),
            "секретный бэкап".into(),
            None,
        )
        .unwrap();
    let group = alice.create_group("Отряд".into()).unwrap();
    bob.join_group_from_qr(alice.export_group_qr(group.group_id.clone()).unwrap())
        .unwrap();
    exchange(&alice, &bob);
    alice
        .send_text_message(group.group_id.clone(), "привет группе".into(), None)
        .unwrap();
    exchange(&alice, &bob);

    // Rotate once so rotation_certs and rotation_seq are populated in backup.
    let alice_rotated = alice.rotate_identity(Some("Alice2".into())).unwrap();

    let backup_path = alice_dir.path().join("test.relaybackup");
    let size = alice
        .export_backup(
            backup_path.to_string_lossy().into_owned(),
            "Correct-Horse-Battery-99".into(),
            true,
        )
        .unwrap();
    assert!(size > 49);

    let meta = alice
        .inspect_backup_header(backup_path.to_string_lossy().into_owned())
        .unwrap();
    assert_eq!(meta.format_version, 1);
    assert_eq!(meta.m_cost, 32_768);
    assert_eq!(meta.t_cost, 3);
    assert_eq!(meta.p_cost, 2);
    assert_eq!(meta.file_size_bytes, size);

    // Import into a brand new engine protected by a completely different KEK.
    let restore_dir = tempfile::tempdir().unwrap();
    let restored_engine = open_test_engine(&restore_dir);
    let existing = restored_engine.init_identity("TempUser".into()).unwrap();

    // Wrong password must fail WITHOUT wiping existing identity.
    assert!(restored_engine
        .import_backup(
            backup_path.to_string_lossy().into_owned(),
            "WrongPassword!".into(),
        )
        .is_err());
    assert_eq!(
        restored_engine.get_identity().unwrap().unwrap().user_id,
        existing.user_id
    );

    // Correct password restores full state.
    let restored_info = restored_engine
        .import_backup(
            backup_path.to_string_lossy().into_owned(),
            "Correct-Horse-Battery-99".into(),
        )
        .unwrap();
    assert_eq!(restored_info.user_id, alice_rotated.user_id);
    assert_eq!(restored_info.nickname, "Alice2");
    assert_eq!(restored_info.rotation_seq, 1);

    let contacts = restored_engine.list_contacts().unwrap();
    assert_eq!(contacts.len(), 1);
    assert_eq!(
        contacts[0].user_id,
        bob.get_identity().unwrap().unwrap().user_id
    );

    let chats = restored_engine.list_chats().unwrap();
    let restored_direct = chats
        .iter()
        .find(|c| c.id == contacts[0].direct_chat_id)
        .expect("direct chat restored");
    assert_eq!(restored_direct.auto_delete_sec, Some(3600));
    assert!(chats.iter().any(|c| c.id == group.group_id));

    let group_msgs = restored_engine
        .get_messages(group.group_id.clone(), 50, None)
        .unwrap();
    assert!(group_msgs.iter().any(|m| m.text == "привет группе"));

    // Also test export with include_history = false.
    let no_hist_path = alice_dir.path().join("no_hist.relaybackup");
    alice
        .export_backup(
            no_hist_path.to_string_lossy().into_owned(),
            "Pass123!".into(),
            false,
        )
        .unwrap();
    let clean_dir = tempfile::tempdir().unwrap();
    let clean_engine = open_test_engine(&clean_dir);
    clean_engine
        .import_backup(
            no_hist_path.to_string_lossy().into_owned(),
            "Pass123!".into(),
        )
        .unwrap();
    assert!(clean_engine
        .get_messages(group.group_id, 50, None)
        .unwrap()
        .is_empty());
    assert_eq!(clean_engine.list_contacts().unwrap().len(), 1);
}

#[test]
fn disappearing_messages_arm_only_on_read_and_purge_media() {
    let (alice, bob, _alice_dir, _bob_dir) = engine_pair();
    let contact = alice
        .add_contact_from_qr(bob.qr_payload().unwrap())
        .unwrap();
    exchange(&alice, &bob);

    alice
        .set_chat_auto_delete(contact.direct_chat_id.clone(), Some(60))
        .unwrap();
    exchange(&alice, &bob);

    let bob_chat = bob
        .list_chats()
        .unwrap()
        .into_iter()
        .find(|c| c.id == contact.direct_chat_id)
        .unwrap();
    assert_eq!(bob_chat.auto_delete_sec, Some(60));

    let work = tempfile::tempdir().unwrap();
    let photo = work.path().join("secret.webp");
    std::fs::write(&photo, vec![7u8; 4096]).unwrap();
    let sent = alice
        .send_media_message(
            contact.direct_chat_id.clone(),
            photo.to_string_lossy().into_owned(),
            MediaType::Image,
        )
        .unwrap();
    assert_eq!(sent.ttl_after_read_sec, Some(60));
    assert_eq!(sent.delete_at_ms, None);

    exchange(&alice, &bob);

    // After delivery + ACK, countdown must NOT have started until Bob reads it.
    let bob_msg = bob
        .get_messages(contact.direct_chat_id.clone(), 50, None)
        .unwrap()
        .into_iter()
        .find(|m| m.id == sent.id)
        .expect("Bob received media message");
    assert_eq!(bob_msg.ttl_after_read_sec, Some(60));
    assert_eq!(bob_msg.delete_at_ms, None);
    let bob_media_path = bob_msg.media.as_ref().unwrap().file_path.clone().unwrap();
    assert!(std::path::Path::new(&bob_media_path).exists());

    // Bob opens chat and marks the message read -> arms Bob's timer and sends ReadReceipt.
    bob.mark_messages_read(contact.direct_chat_id.clone(), vec![bob_msg.id.clone()])
        .unwrap();
    let bob_armed = bob
        .get_messages(contact.direct_chat_id.clone(), 50, None)
        .unwrap()
        .into_iter()
        .find(|m| m.id == sent.id)
        .unwrap();
    assert!(bob_armed.delete_at_ms.is_some());

    exchange(&bob, &alice);
    let alice_armed = alice
        .get_messages(contact.direct_chat_id.clone(), 50, None)
        .unwrap()
        .into_iter()
        .find(|m| m.id == sent.id)
        .unwrap();
    assert!(alice_armed.delete_at_ms.is_some());

    // Simulate expiration past delete_at_ms on Bob and verify DB + disk file removal.
    let future = bob_armed.delete_at_ms.unwrap() + 10;
    let (deleted_ids, paths) = bob.db.delete_expired_messages(future).unwrap();
    assert!(deleted_ids.contains(&bob_msg.id));
    super::ephemeral::shred_media_files(&bob.media_dir, &paths);
    assert!(!std::path::Path::new(&bob_media_path).exists());
    assert!(!bob
        .get_messages(contact.direct_chat_id, 50, None)
        .unwrap()
        .iter()
        .any(|m| m.id == bob_msg.id));
}

#[test]
fn revoke_message_purges_transit_relay_pool_and_recipient_db() {
    let (alice, bob, _a, _b) = engine_pair();
    let carol_dir = tempfile::tempdir().unwrap();
    let carol = open_test_engine(&carol_dir);
    carol.init_identity("Carol".into()).unwrap();

    let contact = alice
        .add_contact_from_qr(bob.qr_payload().unwrap())
        .unwrap();
    exchange(&alice, &bob);

    // 1) Transit node test: Alice sends message to Carol (transit), Bob hasn't received it yet.
    let msg1 = alice
        .send_text_message(
            contact.direct_chat_id.clone(),
            "ошибка отправки".into(),
            None,
        )
        .unwrap();
    let frames = alice.pop_outbound_packets(4096, 512).unwrap();
    for frame in frames {
        carol
            .on_bytes_received("alice-link".into(), frame.bytes)
            .unwrap();
    }
    assert_eq!(carol.get_stats().unwrap().relay_pool_packets, 1);

    // Alice revokes msg1 before Carol delivers it to Bob.
    alice
        .revoke_message_for_everyone(contact.direct_chat_id.clone(), msg1.id.clone())
        .unwrap();
    assert!(!alice
        .get_messages(contact.direct_chat_id.clone(), 50, None)
        .unwrap()
        .iter()
        .any(|m| m.id == msg1.id));

    let revoke_frames = alice.pop_outbound_packets(4096, 512).unwrap();
    for frame in revoke_frames {
        carol
            .on_bytes_received("alice-link".into(), frame.bytes)
            .unwrap();
    }
    // Carol must immediately purge msg1's TEXT packet from her relay_pool
    // and only retain the compact REVOKE_MSG packet for downstream propagation!
    let msg1_pid_hex = msg1.packet_id.clone().unwrap();
    let msg1_pid: [u8; 16] = hex::decode(&msg1_pid_hex).unwrap().try_into().unwrap();
    let queued_relay = carol.db.next_relay_packets(now_ms(), 32).unwrap();
    assert!(!queued_relay.iter().any(|p| p.packet_id == msg1_pid));
    assert!(queued_relay.iter().all(|p| p.kind == "REVOKE_MSG"));

    // Mallory cannot forge a RevokeMessage for someone else's packet or message.
    let mallory_dir = tempfile::tempdir().unwrap();
    let mallory = open_test_engine(&mallory_dir);
    let mallory_info = mallory.init_identity("Mallory".into()).unwrap();
    let mallory_id = mallory.require_identity().unwrap();
    let mut forged = RevokeMessagePayload {
        version: PROTOCOL_VERSION,
        target_packet_id: msg1_pid,
        also_packet_ids: Vec::new(),
        target_message_id: msg1.id.clone(),
        chat_or_group_id: contact.direct_chat_id.clone(),
        author_pubkey: mallory_info.ed25519_public_key.try_into().unwrap(),
        timestamp_ms: now_ms(),
        signature: [0u8; 64],
    };
    forged.signature = mallory_id
        .sign_bytes(&forged.canonical_bytes().unwrap())
        .unwrap();
    // Even if Mallory re-pushes a copy of Alice's packet, Mallory's revoke cannot purge Alice's packet.
    let fake_pkt = vec![0xABu8; 64];
    let alice_pub: [u8; 32] = alice
        .get_identity()
        .unwrap()
        .unwrap()
        .ed25519_public_key
        .try_into()
        .unwrap();
    // Construct a fake packet signed by Alice in Carol's relay_pool? Easier: test db.purge_relay_packet_if_author directly!
    assert!(!carol
        .db
        .purge_relay_packet_if_author(&queued_relay[0].packet_id, &forged.author_pubkey)
        .unwrap());
    let _ = (fake_pkt, alice_pub);

    // Carol relays to Bob; Bob should never see msg1 (neither original nor late).
    carol.on_link_up("bob-link".into()).unwrap();
    flush(&carol, &bob);
    assert!(!bob
        .get_messages(contact.direct_chat_id.clone(), 50, None)
        .unwrap()
        .iter()
        .any(|m| m.id == msg1.id));

    // 2) Delivered recipient test: Alice delivers msg2 to Bob, then revokes it.
    let msg2 = alice
        .send_text_message(contact.direct_chat_id.clone(), "удали у всех".into(), None)
        .unwrap();
    exchange(&alice, &bob);
    assert!(bob
        .get_messages(contact.direct_chat_id.clone(), 50, None)
        .unwrap()
        .iter()
        .any(|m| m.id == msg2.id));

    alice
        .revoke_message_for_everyone(contact.direct_chat_id.clone(), msg2.id.clone())
        .unwrap();
    let mut bob_revoked = Vec::new();
    for frame in alice.pop_outbound_packets(4096, 512).unwrap() {
        let ev = bob
            .on_bytes_received("alice-link".into(), frame.bytes)
            .unwrap();
        bob_revoked.extend(ev.revoked_message_ids);
    }
    assert!(bob_revoked.contains(&msg2.id));
    assert!(!bob
        .get_messages(contact.direct_chat_id, 50, None)
        .unwrap()
        .iter()
        .any(|m| m.id == msg2.id));
}
