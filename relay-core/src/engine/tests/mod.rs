use std::sync::atomic::Ordering;

use crate::crypto::{self, blake3_kdf};
use crate::group::decode_group_id_hex;
use crate::models::*;

use super::*;
use tempfile::TempDir;

mod backup_and_ephemeral;
mod compatibility;
mod groups;
mod hardening;
mod messaging;
mod security;

pub(super) fn test_kek_for(db_path: &str) -> Vec<u8> {
    blake3::hash(format!("relay-test-kek:{db_path}").as_bytes())
        .as_bytes()
        .to_vec()
}

pub(super) fn open_test_paths(db: String, media: String) -> Arc<RelayEngine> {
    let kek = test_kek_for(&db);
    RelayEngine::new(db, media, kek).unwrap()
}

pub(super) fn open_test_engine(dir: &TempDir) -> Arc<RelayEngine> {
    open_test_paths(
        dir.path()
            .join("relay.sqlite")
            .to_string_lossy()
            .into_owned(),
        dir.path().join("media").to_string_lossy().into_owned(),
    )
}

pub(super) fn engine_pair() -> (Arc<RelayEngine>, Arc<RelayEngine>, TempDir, TempDir) {
    let alice_dir = tempfile::tempdir().unwrap();
    let bob_dir = tempfile::tempdir().unwrap();
    let alice = open_test_engine(&alice_dir);
    let bob = open_test_engine(&bob_dir);
    alice.init_identity("Alice".into()).unwrap();
    bob.init_identity("Bob".into()).unwrap();
    (alice, bob, alice_dir, bob_dir)
}

pub(super) fn flush(from: &Arc<RelayEngine>, to: &Arc<RelayEngine>) -> usize {
    let mut sent = 0;
    loop {
        let frames = from.pop_outbound_packets(4096, 512).unwrap();
        if frames.is_empty() {
            break;
        }
        for frame in frames {
            let events = to
                .on_bytes_received("simulated-link".into(), frame.bytes)
                .unwrap();
            for warning in &events.warnings {
                eprintln!("transport warning: {warning}");
            }
            sent += 1;
        }
    }
    sent
}

pub(super) fn exchange(a: &Arc<RelayEngine>, b: &Arc<RelayEngine>) {
    for _ in 0..64 {
        let forward = flush(a, b);
        let backward = flush(b, a);
        if forward == 0 && backward == 0 {
            break;
        }
    }
}
