use super::*;

#[test]
fn qr_roundtrip_and_tamper() {
    let identity = Identity::generate("Nora").unwrap();
    let parsed = parse_qr_payload(&identity.qr_payload()).unwrap();
    assert_eq!(parsed.nickname, "Nora");
    assert_eq!(parsed.ed25519_public_key, identity.ed25519_public());
    assert_eq!(
        parsed.revocation_public_key,
        Some(identity.revocation_public())
    );

    let mut tampered = identity.qr_payload();
    let last = tampered.pop().unwrap();
    // Signature is case-insensitive hex; flip to a guaranteed different nibble.
    tampered.push(if last == '0' { '1' } else { '0' });
    assert!(parse_qr_payload(&tampered).is_err());

    // Legacy v1 base64url(JSON) QR format remains supported.
    let mut legacy_env = serde_json::json!({
        "v": 1,
        "nickname": "LegacyUser",
        "ed25519_public_key": hex::encode(identity.ed25519_public()),
        "x25519_public_key": hex::encode(identity.x25519_public()),
        "created_at_ms": identity.created_at_ms,
        "signature": ""
    });
    let signed_v1 = format!(
        "relay-identity-v1|LegacyUser|{}|{}|{}",
        hex::encode(identity.ed25519_public()),
        hex::encode(identity.x25519_public()),
        identity.created_at_ms
    );
    legacy_env["signature"] = serde_json::Value::String(hex::encode(
        identity.sign_bytes(signed_v1.as_bytes()).unwrap(),
    ));
    let legacy_qr = format!(
        "{QR_PREFIX}{}",
        base64::Engine::encode(
            &base64::engine::general_purpose::URL_SAFE_NO_PAD,
            serde_json::to_vec(&legacy_env).unwrap()
        )
    );
    let parsed_legacy = parse_qr_payload(&legacy_qr).unwrap();
    assert_eq!(parsed_legacy.nickname, "LegacyUser");
    assert_eq!(
        parsed_legacy.capabilities,
        crate::models::LEGACY_V1_CAPABILITIES
    );
}

#[test]
fn rotation_cross_signing_and_revocation_bundle_roundtrip() {
    let old_id = Identity::generate("Alice").unwrap();
    let (new_id, cert) = old_id.rotate(None).unwrap();
    assert_eq!(cert.old_ed25519, old_id.ed25519_public());
    assert_eq!(cert.new_ed25519, new_id.ed25519_public());
    assert_eq!(cert.seq, 1);
    verify_rotation_cert(&cert).unwrap();

    let bundle = new_id.export_revocation_bundle().unwrap();
    let parsed = parse_revocation_bundle(&bundle).unwrap();
    assert_eq!(parsed.revocation_public, old_id.revocation_public());
    let rev_cert = sign_revocation_cert(
        new_id.ed25519_public(),
        &parsed.revocation_secret,
        None,
        None,
        "device stolen",
    )
    .unwrap();
    verify_revocation_cert(&rev_cert).unwrap();
}

#[test]
fn direct_chat_id_is_symmetric() {
    assert_eq!(direct_chat_id("a", "b"), direct_chat_id("b", "a"));
}
