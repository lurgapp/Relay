use crate::codec::wire_codec::decode_noise_handshake_payload;
use crate::codec::{TlvWriter, WireType};
use crate::group::{build_group_qr, parse_group_qr};
use crate::identity::parse_qr_payload;

use super::*;

fn build_future_v3_packet(packet_id: [u8; 16], ttl: u8, payload_len: usize) -> Vec<u8> {
    let mut hdr = TlvWriter::new();
    hdr.write_u8(1, 3); // wire_version = 3
    hdr.write_u8(2, 99); // unknown WireKind = 99
    hdr.write_bytes(3, &packet_id);
    hdr.write_str(4, "future-sender");
    hdr.write_bytes(5, &[0x44u8; 32]);
    hdr.write_bytes(8, &[0x55u8; 16]);
    hdr.write_i64(10, now_ms() + 60_000);
    hdr.write_u8(11, 9); // unknown CryptoMode = 9
    hdr.write_u32(13, payload_len as u32);
    hdr.write_str(25, "future-extension-field"); // unknown header field

    let mut pkt = TlvWriter::new();
    pkt.write_bytes(1, &hdr.into_vec());
    pkt.write_bytes(2, &vec![0xABu8; payload_len]);
    pkt.write_u8(3, ttl);
    pkt.write_bytes(4, &[0xCCu8; 64]);
    pkt.write_u64(5, 12345);
    pkt.write_varint(20, 777); // unknown packet field

    let mut wire = Vec::from(WIRE_MAGIC.as_slice());
    wire.extend_from_slice(&pkt.into_vec());
    wire
}

#[test]
fn tlv_skips_unknown_fields_and_defaults_missing_fields() {
    let env = Envelope {
        version: CURRENT_WIRE_VERSION,
        sender_id: "alice".into(),
        sender_name: "Alice".into(),
        message_id: "msg-1".into(),
        chat_id: "dm:a:b".into(),
        timestamp_ms: 1_700_000_000_000,
        body: EnvelopeBody::Text {
            text: "привет".into(),
            reply_to: None,
            ttl_after_read_sec: None,
        },
    };
    let mut encoded = env.encode().unwrap();
    // Append unknown TLV fields (Varint, Fixed64, LengthDelimited, Fixed32).
    let mut ext = TlvWriter::new();
    ext.write_u64(50, 42);
    ext.write_tag(51, WireType::Fixed64);
    let mut raw = ext.into_vec();
    raw.extend_from_slice(&[1, 2, 3, 4, 5, 6, 7, 8]);
    let mut ext2 = TlvWriter::new();
    ext2.write_str(52, "future-metadata");
    ext2.write_tag(53, WireType::Fixed32);
    raw.extend_from_slice(&ext2.into_vec());
    raw.extend_from_slice(&[9, 10, 11, 12]);
    encoded.extend_from_slice(&raw);

    let decoded = Envelope::decode(&encoded).unwrap();
    assert_eq!(decoded, env);

    // Unknown body variant tag must decode to EnvelopeBody::Unknown without failing.
    let mut fut_env = TlvWriter::new();
    fut_env.write_u8(1, 3);
    fut_env.write_str(2, "alice");
    fut_env.write_str(3, "Alice");
    fut_env.write_str(4, "m-fut");
    fut_env.write_str(5, "dm:a:b");
    fut_env.write_i64(6, 123);
    fut_env.write_u32(7, 99);
    fut_env.write_bytes(8, b"future-body");
    let decoded_fut = Envelope::decode(&fut_env.into_vec()).unwrap();
    assert!(matches!(
        decoded_fut.body,
        EnvelopeBody::Unknown { kind: 99, .. }
    ));

    // Empty NoiseHandshakePayload -> decodes safely with default 0 caps.
    let (v, caps) = decode_noise_handshake_payload(&[]).unwrap();
    assert_eq!(v, 1);
    assert_eq!(caps, 0);
}

#[test]
fn future_wire_version_is_transparently_relayed_unmodified() {
    let (carol, bob, _c, _b) = engine_pair();
    let pid = new_packet_id();
    let v3_packet = build_future_v3_packet(pid, 4, 256);

    let events = carol
        .on_bytes_received("alice-v3".into(), v3_packet.clone())
        .unwrap();
    assert!(
        events.warnings.is_empty(),
        "valid v3 transit packet must not warn: {:?}",
        events.warnings
    );
    assert_eq!(carol.get_stats().unwrap().relay_pool_packets, 1);

    let stored = carol.db.next_relay_packets(now_ms(), 16).unwrap();
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0].packet_id, pid);
    assert_eq!(stored[0].bytes, v3_packet);
    assert_eq!(stored[0].ttl, 3);

    // Relaying forwards the exact unmodified v3 packet bytes.
    let frames = carol.pop_outbound_packets(65536, 16).unwrap();
    assert_eq!(frames.len(), 1);
    let (_, forwarded) = decode_frame(&frames[0].bytes).unwrap();
    assert_eq!(forwarded, v3_packet.as_slice());

    // Duplicate arrival of the same future packet_id is deduplicated.
    let dup_events = carol
        .on_bytes_received("other-peer".into(), v3_packet)
        .unwrap();
    assert!(dup_events.warnings.is_empty());

    // Invalid size bucket (123 bytes not in PADDING_BUCKETS) must be rejected.
    let bad_bucket = build_future_v3_packet(new_packet_id(), 4, 123);
    let bad_events = bob.on_bytes_received("peer".into(), bad_bucket).unwrap();
    assert!(!bad_events.warnings.is_empty());
    assert_eq!(bob.get_stats().unwrap().relay_pool_packets, 0);

    // Impossible TTL (> MAX_RELAY_TTL) must be rejected.
    let bad_ttl = build_future_v3_packet(new_packet_id(), 99, 256);
    let ttl_events = bob.on_bytes_received("peer".into(), bad_ttl).unwrap();
    assert!(!ttl_events.warnings.is_empty());
    assert_eq!(bob.get_stats().unwrap().relay_pool_packets, 0);
}

#[test]
fn noise_xx_negotiates_capabilities_and_guards_disappearing_messages() {
    let (alice, bob, _a, _b) = engine_pair();
    // Simulate Bob running an older build without CAP_DISAPPEARING or CAP_REVOKE.
    bob.set_local_capabilities_for_test(CAP_TEXT | CAP_MEDIA_CHUNKS | CAP_GROUP_RATCHET);

    let bob_qr = bob.qr_payload().unwrap();
    let contact = alice.add_contact_from_qr(bob_qr).unwrap();
    exchange(&alice, &bob);

    let alice_view = alice
        .list_contacts()
        .unwrap()
        .into_iter()
        .find(|c| c.user_id == contact.user_id)
        .unwrap();
    assert_eq!(
        alice_view.capabilities,
        CAP_TEXT | CAP_MEDIA_CHUNKS | CAP_GROUP_RATCHET
    );
    assert_eq!(alice_view.capabilities & CAP_DISAPPEARING, 0);

    // Enabling auto-delete must be blocked with the expected message.
    let err = alice
        .set_chat_auto_delete(contact.direct_chat_id.clone(), Some(60))
        .unwrap_err();
    assert!(
        err.to_string()
            .contains("Собеседник использует старую версию Relay"),
        "unexpected error: {err}"
    );

    // ChatSummary also exposes the peer's capabilities.
    let summary = alice
        .list_chats()
        .unwrap()
        .into_iter()
        .find(|c| c.id == contact.direct_chat_id)
        .unwrap();
    assert_eq!(summary.capabilities & CAP_DISAPPEARING, 0);

    // Regular text messaging still works seamlessly across versions.
    alice
        .send_text_message(
            contact.direct_chat_id.clone(),
            "совместимое ЛС".into(),
            None,
        )
        .unwrap();
    exchange(&alice, &bob);
    let bob_msgs = bob.get_messages(contact.direct_chat_id, 20, None).unwrap();
    assert!(bob_msgs.iter().any(|m| m.text == "совместимое ЛС"));
}

#[test]
fn group_capabilities_downgrade_when_old_member_joins() {
    let (alice, bob, _a, _b) = engine_pair();
    bob.set_local_capabilities_for_test(CAP_TEXT | CAP_MEDIA_CHUNKS | CAP_GROUP_RATCHET);

    let group = alice.create_group("Смешанная группа".into()).unwrap();
    assert_ne!(group.capabilities & CAP_DISAPPEARING, 0);

    let qr = alice.export_group_qr(group.group_id.clone()).unwrap();
    bob.join_group_from_qr(qr).unwrap();
    exchange(&alice, &bob);

    let alice_summary = alice
        .list_chats()
        .unwrap()
        .into_iter()
        .find(|c| c.id == group.group_id)
        .unwrap();
    assert_eq!(alice_summary.capabilities & CAP_DISAPPEARING, 0);

    let err = alice
        .set_chat_auto_delete(group.group_id.clone(), Some(3600))
        .unwrap_err();
    assert!(err
        .to_string()
        .contains("Собеседник использует старую версию Relay"));

    // Group messaging works between old and new clients.
    alice
        .send_text_message(group.group_id.clone(), "привет старой версии".into(), None)
        .unwrap();
    exchange(&alice, &bob);
    assert!(bob
        .get_messages(group.group_id, 20, None)
        .unwrap()
        .iter()
        .any(|m| m.text == "привет старой версии"));
}

#[test]
fn qr_v1_v2_and_incompatible_version_handling() {
    let (alice, bob, _a, _b) = engine_pair();
    let alice_qr = alice.qr_payload().unwrap();
    assert!(alice_qr.starts_with("relay://peer?v=2&"));
    let parsed_v2 = parse_qr_payload(&alice_qr).unwrap();
    assert_eq!(parsed_v2.capabilities, LOCAL_CAPABILITIES);

    // v1 peer link without `v=` parameter (static key + basic capabilities).
    let bob_info = bob.get_identity().unwrap().unwrap();
    let bob_ed_hex = hex::encode(&bob_info.ed25519_public_key);
    let bob_x_hex = hex::encode(&bob_info.x25519_public_key);
    let v1_peer_qr = format!("relay://peer?ed={bob_ed_hex}&x={bob_x_hex}&name=LegacyBob");
    let parsed_v1 = parse_qr_payload(&v1_peer_qr).unwrap();
    assert_eq!(parsed_v1.nickname, "LegacyBob");
    assert_eq!(parsed_v1.capabilities, LEGACY_V1_CAPABILITIES);
    let added_v1 = alice.add_contact_from_qr(v1_peer_qr).unwrap();
    assert_eq!(added_v1.capabilities, LEGACY_V1_CAPABILITIES);

    // v1 group QR without `v=` parameter.
    let group_id = "0123456789abcdef0123456789abcdef";
    let key_b64 =
        base64::Engine::encode(&base64::engine::general_purpose::URL_SAFE_NO_PAD, [7u8; 32]);
    let v1_group_qr = format!("relay://group?id={group_id}&key={key_b64}&name=LegacyGroup");
    let parsed_g_v1 = parse_group_qr(&v1_group_qr).unwrap();
    assert_eq!(parsed_g_v1.version, 1);
    assert_eq!(parsed_g_v1.capabilities, LEGACY_V1_CAPABILITIES);
    let joined_v1 = bob.join_group_from_qr(v1_group_qr).unwrap();
    assert_eq!(joined_v1.capabilities & CAP_DISAPPEARING, 0);

    // v2 group QR includes v=2.
    let g2 = alice.create_group("NewGroup".into()).unwrap();
    let g2_qr = build_group_qr(&g2).unwrap();
    assert!(g2_qr.starts_with("relay://group?v=2&"));

    // Incompatible future QR versions must return "Требуется обновить Relay".
    let err_peer = alice
        .add_contact_from_qr("relay://peer?v=3&ed=abcd".into())
        .unwrap_err();
    assert!(err_peer.to_string().contains("Требуется обновить Relay"));

    let err_id = parse_qr_payload("relay://id/v3/abc").unwrap_err();
    assert!(err_id.to_string().contains("Требуется обновить Relay"));

    let err_group = bob
        .join_group_from_qr("relay://group?v=3&unknown=1".into())
        .unwrap_err();
    assert!(err_group.to_string().contains("Требуется обновить Relay"));
}
