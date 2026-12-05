use super::*;

#[test]
fn qr_group_create_export_join_and_encrypted_delivery() {
    let (alice, bob, _alice_dir, _bob_dir) = engine_pair();
    let group = alice.create_group("Экипаж #1".into()).unwrap();
    assert_eq!(group.group_id.len(), 32);
    assert_eq!(group.group_key.len(), 32);
    assert_eq!(group.name, "Экипаж #1");

    let qr = alice.export_group_qr(group.group_id.clone()).unwrap();
    assert!(qr.starts_with("relay://group?v=2&id="));

    // Bob joins purely from QR without ever adding Alice as a direct contact.
    let joined = bob.join_group_from_qr(qr).unwrap();
    assert_eq!(joined.group_id, group.group_id);
    assert_eq!(joined.group_key, group.group_key);
    assert_eq!(joined.name, "Экипаж #1");

    // Bob's join presence reaches Alice, updating nearby_member_count.
    exchange(&alice, &bob);
    let alice_group = alice
        .list_chats()
        .unwrap()
        .into_iter()
        .find(|c| c.id == group.group_id)
        .expect("Alice has group");
    assert_eq!(alice_group.kind, ChatKind::Group);
    assert_eq!(alice_group.nearby_member_count, 1);

    let sent = alice
        .send_text_message(
            group.group_id.clone(),
            "групповой ключ работает".into(),
            None,
        )
        .unwrap();
    exchange(&alice, &bob);

    let bob_messages = bob.get_messages(group.group_id.clone(), 50, None).unwrap();
    let incoming = bob_messages
        .iter()
        .find(|m| m.text == "групповой ключ работает")
        .expect("Bob receives encrypted group text");
    assert_eq!(incoming.sender_name, "Alice");
    assert_eq!(
        incoming.sender_id,
        alice.get_identity().unwrap().unwrap().user_id
    );

    // Bob replies with reply_to_id.
    bob.send_text_message(
        group.group_id.clone(),
        "принято!".into(),
        Some(sent.id.clone()),
    )
    .unwrap();
    exchange(&alice, &bob);
    let alice_messages = alice
        .get_messages(group.group_id.clone(), 50, None)
        .unwrap();
    let reply = alice_messages
        .iter()
        .find(|m| m.text == "принято!")
        .expect("Alice receives reply");
    assert_eq!(reply.reply_to_id.as_deref(), Some(sent.id.as_str()));
    assert_eq!(reply.sender_name, "Bob");
}

#[test]
fn qr_group_transit_node_relays_without_reading_or_learning_members() {
    let (alice, bob, _a, _b) = engine_pair();
    let carol_dir = tempfile::tempdir().unwrap();
    let carol = open_test_engine(&carol_dir);
    carol.init_identity("Carol".into()).unwrap();

    let group = alice.create_group("Тайный чат".into()).unwrap();
    let qr = alice.export_group_qr(group.group_id.clone()).unwrap();
    bob.join_group_from_qr(qr).unwrap();
    // Drain Bob's initial presence before testing transit.
    let _ = bob.pop_outbound_packets(4096, 64).unwrap();

    alice
        .send_text_message(group.group_id.clone(), "секрет через Кэрол".into(), None)
        .unwrap();
    let frames = alice.pop_outbound_packets(4096, 512).unwrap();
    for frame in frames {
        let events = carol.on_bytes_received("link".into(), frame.bytes).unwrap();
        assert!(events.messages.is_empty());
    }
    // Carol does not have the group or any messages in it.
    assert!(carol
        .list_chats()
        .unwrap()
        .iter()
        .all(|c| c.id != group.group_id));
    assert!(carol
        .get_messages(group.group_id.clone(), 20, None)
        .unwrap()
        .is_empty());
    assert!(carol.get_stats().unwrap().relay_pool_packets >= 1);

    // Carol forwards to Bob.
    let forwarded = flush(&carol, &bob);
    assert!(forwarded > 0);
    let bob_messages = bob.get_messages(group.group_id, 50, None).unwrap();
    assert!(bob_messages.iter().any(|m| m.text == "секрет через Кэрол"));
}

#[test]
fn qr_group_media_chunks_reassemble_without_contacts() {
    let (alice, bob, _a, _b) = engine_pair();
    let group = alice.create_group("Медиа группа".into()).unwrap();
    let qr = alice.export_group_qr(group.group_id.clone()).unwrap();
    bob.join_group_from_qr(qr).unwrap();
    exchange(&alice, &bob);

    let work = tempfile::tempdir().unwrap();
    let original = work.path().join("voice.m4a");
    let payload: Vec<u8> = (0..9_500u32).map(|n| ((n * 17) % 253) as u8).collect();
    std::fs::write(&original, &payload).unwrap();

    alice
        .send_media_message(
            group.group_id.clone(),
            original.to_string_lossy().into_owned(),
            MediaType::Voice,
        )
        .unwrap();
    exchange(&alice, &bob);

    let bob_msgs = bob.get_messages(group.group_id, 50, None).unwrap();
    let media_msg = bob_msgs
        .iter()
        .find(|m| m.media.is_some())
        .expect("Bob must receive group voice message");
    let media = media_msg.media.as_ref().unwrap();
    assert!(media.complete);
    assert_eq!(media.media_type, MediaType::Voice);
    assert_eq!(
        std::fs::read(media.file_path.as_ref().unwrap()).unwrap(),
        payload
    );
}

#[test]
fn qr_group_rejects_forged_inner_signature() {
    let (alice, bob, _a, _b) = engine_pair();
    let group = alice.create_group("Защита".into()).unwrap();
    let qr = alice.export_group_qr(group.group_id.clone()).unwrap();
    bob.join_group_from_qr(qr).unwrap();

    // Forge a packet where outer packet signature is by Alice, but inner
    // GroupMessageEnvelope claims a tampered sender_pubkey or invalid inner signature.
    let me = alice.require_identity().unwrap();
    let group_id_bytes = decode_group_id_hex(&group.group_id).unwrap();
    let key: [u8; 32] = group.group_key.try_into().unwrap();
    let env = GroupMessageEnvelope {
        version: PROTOCOL_VERSION,
        group_id: group.group_id.clone(),
        message_id: new_message_id(),
        sender_pubkey: me.ed25519_public(),
        sender_nickname: "Alice".into(),
        timestamp_ms: now_ms(),
        reply_to_id: None,
        sender_capabilities: None,
        content: GroupMessageContent::Text {
            text: "подделка".into(),
        },
        ttl_after_read_sec: None,
        signature: [0x55; 64],
    };
    let plaintext = env.encode().unwrap();
    let nonce = crypto::random_nonce();
    let header = PacketHeader {
        wire_version: PROTOCOL_VERSION,
        kind: WireKind::GroupMessage,
        packet_id: new_packet_id(),
        sender_id: me.user_id(),
        sender_ed25519: me.ed25519_public(),
        sender_x25519: me.x25519_public(),
        ephemeral_x25519: [0u8; 32],
        recipient_tag: group_id_bytes,
        created_at_ms: now_ms(),
        expires_at_ms: now_ms() + RELAY_RETENTION_MS,
        crypto: CryptoMode::GroupKey,
        nonce,
        payload_len: (plaintext.len() + 16) as u32,
    };
    let aad = header.encode().unwrap();
    let ciphertext = crypto::aead_encrypt(&key, &nonce, &aad, &plaintext).unwrap();
    let mut packet = me
        .with_signing_key(|sk| crypto::sign_packet(header, ciphertext, sk))
        .unwrap();
    packet.ttl = 5;
    crypto::mine_pow(&mut packet, alice.pow_difficulty.load(Ordering::Relaxed));

    let events = bob
        .on_bytes_received("ble".into(), packet.encode().unwrap())
        .unwrap();
    assert!(!events.warnings.is_empty());
    assert!(bob
        .get_messages(group.group_id, 20, None)
        .unwrap()
        .iter()
        .all(|m| m.text != "подделка"));
}

#[test]
fn qr_group_delete_allowed_only_for_creator() {
    let (alice, bob, _a, _b) = engine_pair();
    let group = alice.create_group("Только создатель".into()).unwrap();
    let qr = alice.export_group_qr(group.group_id.clone()).unwrap();
    bob.join_group_from_qr(qr).unwrap();
    exchange(&alice, &bob);

    let alice_summary = alice
        .list_chats()
        .unwrap()
        .into_iter()
        .find(|c| c.id == group.group_id)
        .unwrap();
    let bob_summary = bob
        .list_chats()
        .unwrap()
        .into_iter()
        .find(|c| c.id == group.group_id)
        .unwrap();
    assert!(alice_summary.can_delete);
    assert!(!bob_summary.can_delete);

    // Non-creator cannot delete the group.
    assert!(bob.delete_chat(group.group_id.clone(), false).is_err());
    assert!(bob.delete_chat(group.group_id.clone(), true).is_err());
    assert!(bob
        .list_chats()
        .unwrap()
        .iter()
        .any(|c| c.id == group.group_id));

    // Creator deletes the group for everyone.
    alice.delete_chat(group.group_id.clone(), true).unwrap();
    assert!(alice
        .list_chats()
        .unwrap()
        .iter()
        .all(|c| c.id != group.group_id));

    exchange(&alice, &bob);
    assert!(bob
        .list_chats()
        .unwrap()
        .iter()
        .all(|c| c.id != group.group_id));
}

#[test]
fn direct_chat_delete_for_self_and_for_both() {
    let (alice, bob, _a, _b) = engine_pair();
    let bob_contact = alice
        .add_contact_from_qr(bob.qr_payload().unwrap())
        .unwrap();
    exchange(&alice, &bob);
    let chat_id = bob_contact.direct_chat_id;

    alice
        .send_text_message(chat_id.clone(), "сообщение 1".into(), None)
        .unwrap();
    exchange(&alice, &bob);

    // Bob deletes only for himself.
    bob.delete_chat(chat_id.clone(), false).unwrap();
    assert!(bob.list_chats().unwrap().iter().all(|c| c.id != chat_id));
    assert!(alice.list_chats().unwrap().iter().any(|c| c.id == chat_id));

    // Alice sends another message, which recreates the direct chat on Bob.
    alice
        .send_text_message(chat_id.clone(), "сообщение 2".into(), None)
        .unwrap();
    exchange(&alice, &bob);
    assert!(bob.list_chats().unwrap().iter().any(|c| c.id == chat_id));

    // Bob deletes for both participants.
    bob.delete_chat(chat_id.clone(), true).unwrap();
    assert!(bob.list_chats().unwrap().iter().all(|c| c.id != chat_id));
    exchange(&bob, &alice);
    assert!(alice.list_chats().unwrap().iter().all(|c| c.id != chat_id));
}

#[test]
fn qr_group_any_member_can_leave_and_zero_members_auto_deletes() {
    let (alice, bob, _a, _b) = engine_pair();
    let group = alice.create_group("Отряд".into()).unwrap();
    let qr = alice.export_group_qr(group.group_id.clone()).unwrap();
    bob.join_group_from_qr(qr).unwrap();
    exchange(&alice, &bob);

    // Bob (regular member) leaves the group.
    bob.leave_group(group.group_id.clone()).unwrap();
    assert!(bob
        .list_chats()
        .unwrap()
        .iter()
        .all(|c| c.id != group.group_id));

    // Alice receives Bob's leave notification; group still exists for Alice.
    exchange(&bob, &alice);
    let alice_msgs = alice
        .get_messages(group.group_id.clone(), 50, None)
        .unwrap();
    assert!(alice_msgs
        .iter()
        .any(|m| m.kind == MessageKind::System && m.text.contains("Bob")));
    let alice_group = alice
        .list_chats()
        .unwrap()
        .into_iter()
        .find(|c| c.id == group.group_id)
        .unwrap();
    assert_eq!(alice_group.member_count, 1);

    // Alice (creator) also leaves -> now 0 members remain -> group is deleted everywhere.
    alice.leave_group(group.group_id.clone()).unwrap();
    assert!(alice
        .list_chats()
        .unwrap()
        .iter()
        .all(|c| c.id != group.group_id));

    // Also verify automatic deletion when chat_members drops to 0 on a node.
    let (carol_a, carol_b, _ca, _cb) = engine_pair();
    let g2 = carol_a.create_group("Пустая".into()).unwrap();
    let qr2 = carol_a.export_group_qr(g2.group_id.clone()).unwrap();
    carol_b.join_group_from_qr(qr2).unwrap();
    exchange(&carol_a, &carol_b);
    // Simulate carol_b's local membership row removed while carol_a leaves.
    let _ = carol_b
        .db
        .remove_group_member(&g2.group_id, &carol_b.require_identity().unwrap().user_id())
        .unwrap();
    carol_a.leave_group(g2.group_id.clone()).unwrap();
    exchange(&carol_a, &carol_b);
    assert!(carol_b
        .list_chats()
        .unwrap()
        .iter()
        .all(|c| c.id != g2.group_id));
}
