use super::*;

#[test]
fn text_delivery_goes_through_noise_and_ack() {
    let (alice, bob, _alice_dir, _bob_dir) = engine_pair();
    let bob_info = bob.get_identity().unwrap().unwrap();
    let contact = alice
        .add_contact_from_qr(bob.qr_payload().unwrap())
        .unwrap();
    assert_eq!(contact.nickname, "Bob");
    exchange(&alice, &bob);
    assert_eq!(alice.get_stats().unwrap().active_sessions, 1);
    assert_eq!(bob.get_stats().unwrap().active_sessions, 1);

    let sent = alice
        .send_text_message(
            contact.direct_chat_id.clone(),
            "привет из эфира".into(),
            None,
        )
        .unwrap();
    assert_eq!(sent.status, MessageStatus::Queued);
    exchange(&alice, &bob);

    let bob_chats = bob.list_chats().unwrap();
    assert!(
        bob_chats
            .iter()
            .any(|chat| chat.id == contact.direct_chat_id && chat.title == "Alice"),
        "a direct chat must appear on the scanned side as soon as the first message arrives"
    );

    let bob_messages = bob
        .get_messages(contact.direct_chat_id.clone(), 50, None)
        .unwrap();
    let incoming = bob_messages
        .iter()
        .find(|message| message.text == "привет из эфира")
        .expect("Bob must receive the text message");
    assert_eq!(
        incoming.sender_id,
        alice.get_identity().unwrap().unwrap().user_id
    );
    assert!(!incoming.is_outgoing);

    let alice_messages = alice
        .get_messages(contact.direct_chat_id.clone(), 50, None)
        .unwrap();
    assert_eq!(alice_messages[0].status, MessageStatus::Delivered);
    assert!(alice_messages[0].delivered_at_ms.is_some());
    let _ = bob_info;
}

#[test]
fn broadcast_reaches_nearby_without_contact() {
    let (alice, bob, _alice_dir, _bob_dir) = engine_pair();
    alice
        .send_text_message(BROADCAST_CHAT_ID.into(), "всем привет".into(), None)
        .unwrap();
    exchange(&alice, &bob);
    let nearby = bob
        .get_messages(BROADCAST_CHAT_ID.into(), 50, None)
        .unwrap();
    assert!(nearby
        .iter()
        .any(|message| message.text == "всем привет" && message.kind == MessageKind::Broadcast));
}

#[test]
fn media_chunks_reassemble_and_verify_hash() {
    let (alice, bob, _alice_dir, _bob_dir) = engine_pair();
    let contact = alice
        .add_contact_from_qr(bob.qr_payload().unwrap())
        .unwrap();
    exchange(&alice, &bob);

    let work = tempfile::tempdir().unwrap();
    let original = work.path().join("photo.webp");
    let payload: Vec<u8> = (0..12_345u32)
        .map(|n| (n.wrapping_mul(31) % 251) as u8)
        .collect();
    std::fs::write(&original, &payload).unwrap();

    alice
        .send_media_message(
            contact.direct_chat_id.clone(),
            original.to_string_lossy().into_owned(),
            MediaType::Image,
        )
        .unwrap();
    exchange(&alice, &bob);

    let messages = bob
        .get_messages(contact.direct_chat_id.clone(), 50, None)
        .unwrap();
    let media_message = messages
        .iter()
        .find(|message| message.media.is_some())
        .expect("Bob must receive the media manifest");
    let media = media_message.media.as_ref().unwrap();
    assert!(media.complete, "media must be fully assembled");
    assert_eq!(media.size_bytes, payload.len() as u64);
    assert_eq!(media.received_chunks, media.total_chunks);
    let received = std::fs::read(media.file_path.as_ref().unwrap()).unwrap();
    assert_eq!(received, payload);
}

#[test]
fn relay_node_forwards_without_reading() {
    let (alice, bob, _a, _b) = engine_pair();
    let carol_dir = tempfile::tempdir().unwrap();
    let carol = open_test_engine(&carol_dir);
    carol.init_identity("Carol".into()).unwrap();
    let contact = alice
        .add_contact_from_qr(bob.qr_payload().unwrap())
        .unwrap();
    exchange(&alice, &bob);

    let frames = {
        alice
            .send_text_message(contact.direct_chat_id.clone(), "через Кэрол".into(), None)
            .unwrap();
        alice.pop_outbound_packets(4096, 512).unwrap()
    };
    for frame in frames {
        carol
            .on_bytes_received("link-carol".into(), frame.bytes)
            .unwrap();
    }
    assert!(carol
        .get_messages(contact.direct_chat_id.clone(), 10, None)
        .unwrap()
        .is_empty());
    let forwarded = flush(&carol, &bob);
    assert!(forwarded > 0);
    let messages = bob.get_messages(contact.direct_chat_id, 50, None).unwrap();
    assert!(messages.iter().any(|m| m.text == "через Кэрол"));
}

#[test]
fn fragments_survive_a_tiny_ble_mtu() {
    let (alice, bob, _alice_dir, _bob_dir) = engine_pair();
    let contact = alice
        .add_contact_from_qr(bob.qr_payload().unwrap())
        .unwrap();
    for _ in 0..64 {
        let forward = {
            let mut n = 0;
            loop {
                let frames = alice.pop_outbound_packets(64, 512).unwrap();
                if frames.is_empty() {
                    break;
                }
                for frame in frames {
                    bob.on_bytes_received("ble".into(), frame.bytes).unwrap();
                    n += 1;
                }
            }
            n
        };
        let backward = {
            let mut n = 0;
            loop {
                let frames = bob.pop_outbound_packets(64, 512).unwrap();
                if frames.is_empty() {
                    break;
                }
                for frame in frames {
                    alice.on_bytes_received("ble".into(), frame.bytes).unwrap();
                    n += 1;
                }
            }
            n
        };
        if forward == 0 && backward == 0 {
            break;
        }
    }
    alice
        .send_text_message(contact.direct_chat_id.clone(), "мтu 64".into(), None)
        .unwrap();
    for _ in 0..64 {
        let f = alice.pop_outbound_packets(64, 512).unwrap();
        if f.is_empty()
            && bob
                .get_messages(contact.direct_chat_id.clone(), 20, None)
                .unwrap()
                .iter()
                .any(|m| m.text == "мтu 64")
        {
            break;
        }
        for frame in f {
            bob.on_bytes_received("ble".into(), frame.bytes).unwrap();
        }
        let b = bob.pop_outbound_packets(64, 512).unwrap();
        for frame in b {
            alice.on_bytes_received("ble".into(), frame.bytes).unwrap();
        }
    }
    let messages = bob.get_messages(contact.direct_chat_id, 50, None).unwrap();
    assert!(messages.iter().any(|m| m.text == "мтu 64"));
}

#[test]
fn broadcast_is_relayed_for_two_hops() {
    let (alice, bob, _alice_dir, _bob_dir) = engine_pair();
    let carol_dir = tempfile::tempdir().unwrap();
    let carol = open_test_engine(&carol_dir);
    carol.init_identity("Carol".into()).unwrap();
    alice
        .send_text_message(BROADCAST_CHAT_ID.into(), "два прыжка".into(), None)
        .unwrap();
    // Alice -> Bob.
    exchange(&alice, &bob);
    assert!(bob
        .get_messages(BROADCAST_CHAT_ID.into(), 20, None)
        .unwrap()
        .iter()
        .any(|m| m.text == "два прыжка"));
    // Bob's store-carry-forward queue must reach Carol when a new link
    // opens.
    bob.on_link_up("carol-link".into()).unwrap();
    exchange(&bob, &carol);
    assert!(carol
        .get_messages(BROADCAST_CHAT_ID.into(), 20, None)
        .unwrap()
        .iter()
        .any(|m| m.text == "два прыжка"));
}

#[test]
fn nearby_chat_is_visible_before_keys_exist() {
    let dir = tempfile::tempdir().unwrap();
    let engine = open_test_engine(&dir);
    assert!(engine.get_identity().unwrap().is_none());
    let chats = engine.list_chats().unwrap();
    assert!(chats.iter().any(|chat| chat.id == BROADCAST_CHAT_ID));
}

#[test]
fn identity_survives_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir
        .path()
        .join("relay.sqlite")
        .to_string_lossy()
        .into_owned();
    let media = dir.path().join("media").to_string_lossy().into_owned();
    let first = open_test_paths(db.clone(), media.clone());
    let info = first.init_identity("Mira".into()).unwrap();
    drop(first);
    let second = open_test_paths(db, media);
    let restored = second.get_identity().unwrap().unwrap();
    assert_eq!(restored.user_id, info.user_id);
    assert_eq!(restored.nickname, "Mira");
}

#[test]
fn packets_survive_offline_clock_skew() {
    let (alice, bob, _alice_dir, _bob_dir) = engine_pair();
    let me = alice.require_identity().unwrap();
    let future_ms = now_ms() + 15 * 60 * 1000;
    let envelope = Envelope {
        version: PROTOCOL_VERSION,
        sender_id: me.user_id(),
        sender_name: me.nickname.clone(),
        message_id: new_message_id(),
        chat_id: BROADCAST_CHAT_ID.to_string(),
        timestamp_ms: future_ms,
        body: EnvelopeBody::Broadcast {
            text: "часы спешат на 15 минут".into(),
            reply_to: None,
        },
    };
    let plaintext = crypto::pad_iso7816_4(&envelope.encode().unwrap(), 0).unwrap();
    let header = PacketHeader {
        wire_version: PROTOCOL_VERSION,
        kind: WireKind::Broadcast,
        packet_id: new_packet_id(),
        sender_id: me.user_id(),
        sender_ed25519: me.ed25519_public(),
        sender_x25519: me.x25519_public(),
        ephemeral_x25519: crypto::secure_random::<32>(),
        recipient_tag: BROADCAST_TAG,
        created_at_ms: future_ms,
        expires_at_ms: future_ms + 24 * 60 * 60 * 1000,
        crypto: CryptoMode::SignedCleartext,
        nonce: [0u8; 12],
        payload_len: plaintext.len() as u32,
    };
    let mut packet = me
        .with_signing_key(|sk| crypto::sign_packet(header, plaintext.to_vec(), sk))
        .unwrap();
    packet.ttl = 2;
    crypto::mine_pow(&mut packet, alice.pow_difficulty.load(Ordering::Relaxed));
    let wire = packet.encode().unwrap();

    let events = bob.on_bytes_received("ble".into(), wire).unwrap();
    assert!(
        events.warnings.is_empty(),
        "unexpected warnings: {:?}",
        events.warnings
    );
    let nearby = bob
        .get_messages(BROADCAST_CHAT_ID.into(), 50, None)
        .unwrap();
    assert!(nearby.iter().any(|m| m.text == "часы спешат на 15 минут"));
}

#[test]
fn ack_and_broadcast_do_not_clog_outbox_forever() {
    let (alice, bob, _alice_dir, _bob_dir) = engine_pair();
    let contact = alice
        .add_contact_from_qr(bob.qr_payload().unwrap())
        .unwrap();
    exchange(&alice, &bob);
    alice
        .send_text_message(BROADCAST_CHAT_ID.into(), "эфир".into(), None)
        .unwrap();
    alice
        .send_text_message(contact.direct_chat_id.clone(), "личное".into(), None)
        .unwrap();
    exchange(&alice, &bob);
    // Simulate a retry cycle 31s later for any remaining broadcast attempt.
    let _ = alice.pop_outbound_packets(4096, 64).unwrap();
    let alice_stats = alice.get_stats().unwrap();
    let bob_stats = bob.get_stats().unwrap();
    assert_eq!(bob_stats.outbox_packets, 0);
    assert!(alice_stats.outbox_packets <= 1);
}
