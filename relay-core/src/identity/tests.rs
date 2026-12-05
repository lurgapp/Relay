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
    tampered.push(if last == 'A' { 'B' } else { 'A' });
    assert!(parse_qr_payload(&tampered).is_err());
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
