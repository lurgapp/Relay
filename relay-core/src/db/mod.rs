use std::path::Path;

use parking_lot::{Mutex, RwLock};
use rusqlite::Connection;
use zeroize::Zeroizing;

use crate::crypto::{self, is_sealed_blob, open_with_kek, seal_with_kek};
use crate::error::{RelayError, Result};

mod backup_export;
mod backup_restore;
mod chats;
mod contacts;
mod groups;
mod identity;
mod maintenance;
mod media;
mod messages;
mod outbox;
mod relay;
mod rows;
mod schema;
mod sqlcipher;
mod types;

#[allow(unused_imports)]
pub use rows::media_type_str;
#[allow(unused_imports)]
pub use types::{
    RelayPacketMeta, StoredPacket, StoredRelayPacket, RELAY_POOL_PER_ENTITY_PERCENT,
    RELAY_POOL_QUOTA_BYTES,
};

pub struct Database {
    conn: Mutex<Connection>,
    kek: RwLock<Option<Zeroizing<[u8; 32]>>>,
}

impl Database {
    pub fn open_with_kek(path: &Path, kek: [u8; 32]) -> Result<Self> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        let sqlcipher_key = sqlcipher::derive_sqlcipher_key(&kek);
        if sqlcipher::is_plaintext_sqlite(path) {
            sqlcipher::migrate_plaintext_to_sqlcipher(path, &sqlcipher_key)?;
        }
        let conn = Connection::open(path)?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        sqlcipher::apply_sqlcipher_key(&conn, &sqlcipher_key)?;
        Self::configure(&conn)?;
        let db = Self {
            conn: Mutex::new(conn),
            kek: RwLock::new(Some(Zeroizing::new(kek))),
        };
        db.migrate()?;
        db.migrate_plaintext_secrets_to_kek()?;
        Ok(db)
    }

    #[allow(dead_code)]
    pub fn open_in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory()?;
        Self::configure(&conn)?;
        let db = Self {
            conn: Mutex::new(conn),
            kek: RwLock::new(Some(crypto::secure_random_zeroizing::<32>())),
        };
        db.migrate()?;
        Ok(db)
    }

    pub fn lock_kek(&self) {
        *self.kek.write() = None;
    }

    pub fn unlock_kek(&self, kek: [u8; 32]) {
        *self.kek.write() = Some(Zeroizing::new(kek));
    }

    pub fn rekey_with_kek(&self, new_kek: [u8; 32]) -> Result<()> {
        // After `panic_wipe` the session is sealed (no KEK in RAM) and every
        // secret-bearing table is empty, so there is nothing to re-seal.
        let old_kek = self.require_kek().ok();
        let new_sqlcipher_key = sqlcipher::derive_sqlcipher_key(&new_kek);
        {
            let conn = self.conn.lock();
            if let Some(old_kek) = old_kek.as_ref() {
                sqlcipher::rekey_sealed_secrets(&conn, old_kek, &new_kek)?;
            }
            sqlcipher::rekey_sqlcipher(&conn, &new_sqlcipher_key)?;
        }
        *self.kek.write() = Some(Zeroizing::new(new_kek));
        Ok(())
    }

    fn require_kek(&self) -> Result<Zeroizing<[u8; 32]>> {
        self.kek
            .read()
            .as_ref()
            .map(|k| Zeroizing::new(**k))
            .ok_or_else(|| RelayError::crypto("hardware master key session is locked"))
    }

    fn seal_secret(&self, aad: &[u8], secret: &[u8]) -> Result<Vec<u8>> {
        let kek = self.require_kek()?;
        seal_with_kek(&kek, aad, secret)
    }

    fn open_secret(&self, aad: &[u8], stored: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
        if is_sealed_blob(stored) {
            let kek = self.require_kek()?;
            open_with_kek(&kek, aad, stored)
        } else if stored.len() == 32 {
            // Legacy plaintext secret row: accept so migration can re-seal it.
            Ok(Zeroizing::new(stored.to_vec()))
        } else {
            Err(RelayError::storage("stored key blob is malformed"))
        }
    }

    fn configure(conn: &Connection) -> Result<()> {
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        conn.execute_batch(
            "PRAGMA journal_mode=WAL;
             PRAGMA synchronous=NORMAL;
             PRAGMA foreign_keys=ON;
             PRAGMA temp_store=MEMORY;
             PRAGMA cache_size=-8192;",
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{Message, MessageKind, MessageStatus, BROADCAST_CHAT_ID};

    fn text_message(id: &str, timestamp_ms: i64) -> Message {
        Message {
            id: id.to_string(),
            chat_id: BROADCAST_CHAT_ID.to_string(),
            sender_id: "peer".to_string(),
            sender_name: "peer".to_string(),
            kind: MessageKind::Broadcast,
            text: id.to_string(),
            media: None,
            reply_to_id: None,
            status: MessageStatus::Received,
            is_outgoing: false,
            timestamp_ms,
            delivered_at_ms: None,
            packet_id: Some(id.to_string()),
            ttl_after_read_sec: None,
            delete_at_ms: None,
        }
    }

    #[test]
    fn messages_are_listed_by_arrival_order_not_sender_clock() {
        let db = Database::open_in_memory().expect("in-memory db");
        // The second packet arrives later but carries an older sender clock.
        // It must still render after the first packet, at the bottom.
        assert!(db
            .insert_message(&text_message("first", 2_000), None)
            .unwrap());
        assert!(db
            .insert_message(&text_message("second", 1_000), None)
            .unwrap());

        let messages = db.list_messages(BROADCAST_CHAT_ID, 10, None).unwrap();
        let ids: Vec<&str> = messages.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, vec!["first", "second"]);
    }

    #[test]
    fn chat_summary_uses_local_arrival_order_for_late_messages() {
        let db = Database::open_in_memory().expect("in-memory db");
        db.insert_message(&text_message("first", 2_000), None)
            .unwrap();
        db.insert_message(&text_message("second", 1_000), None)
            .unwrap();

        let chats = db.list_chats("peer").unwrap();
        let broadcast = chats
            .iter()
            .find(|c| c.id == BROADCAST_CHAT_ID)
            .expect("broadcast chat");
        assert_eq!(broadcast.last_message_preview, "second");
    }
}
