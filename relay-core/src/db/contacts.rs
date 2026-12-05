use rusqlite::{params, OptionalExtension};

use crate::error::{RelayError, Result};
use crate::models::Contact;

use super::rows::contact_from_row;
use super::Database;

impl Database {
    pub fn upsert_contact(&self, contact: &Contact) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute(
            "INSERT INTO contacts
                (id, nickname, user_id, ed_public, x_public, revocation_public, direct_chat_id,
                 verified, key_changed_warning, revoked, rotation_seq, added_at_ms, last_seen_ms, capabilities)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14)
             ON CONFLICT(id) DO UPDATE SET
                nickname=excluded.nickname,
                ed_public=excluded.ed_public,
                x_public=excluded.x_public,
                revocation_public=COALESCE(excluded.revocation_public, contacts.revocation_public),
                verified=MAX(contacts.verified, excluded.verified),
                key_changed_warning=excluded.key_changed_warning,
                revoked=excluded.revoked,
                rotation_seq=MAX(contacts.rotation_seq, excluded.rotation_seq),
                last_seen_ms=COALESCE(excluded.last_seen_ms, contacts.last_seen_ms),
                capabilities=CASE WHEN excluded.capabilities != 0 THEN excluded.capabilities ELSE contacts.capabilities END",
            params![
                contact.id,
                contact.nickname,
                contact.user_id,
                contact.ed25519_public_key,
                contact.x25519_public_key,
                contact.revocation_public_key,
                contact.direct_chat_id,
                contact.verified as i32,
                contact.key_changed_warning as i32,
                contact.revoked as i32,
                contact.rotation_seq as i64,
                contact.added_at_ms,
                contact.last_seen_ms,
                contact.capabilities as i64,
            ],
        )?;
        conn.execute(
            "INSERT INTO chats (id, kind, title, ttl, created_at_ms)
             VALUES (?1, 'direct', ?2, 7, ?3)
             ON CONFLICT(id) DO UPDATE SET title=?2",
            params![
                contact.direct_chat_id,
                contact.nickname,
                contact.added_at_ms
            ],
        )?;
        Ok(())
    }

    pub fn contact_for_chat(&self, chat_id: &str) -> Result<Option<Contact>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT id,nickname,user_id,ed_public,x_public,revocation_public,direct_chat_id,
                    verified,key_changed_warning,revoked,rotation_seq,added_at_ms,last_seen_ms,capabilities
             FROM contacts WHERE direct_chat_id=?1 LIMIT 1",
        )?;
        Ok(stmt
            .query_row(params![chat_id], contact_from_row)
            .optional()?)
    }

    pub fn get_contact(&self, user_id: &str) -> Result<Option<Contact>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT id,nickname,user_id,ed_public,x_public,revocation_public,direct_chat_id,
                    verified,key_changed_warning,revoked,rotation_seq,added_at_ms,last_seen_ms,capabilities
             FROM contacts WHERE user_id=?1 OR id=?1 LIMIT 1",
        )?;
        let result = stmt
            .query_row(params![user_id], contact_from_row)
            .optional()?;
        Ok(result)
    }

    pub fn find_contact_by_revocation_key(
        &self,
        revocation_public: &[u8; 32],
    ) -> Result<Option<Contact>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT id,nickname,user_id,ed_public,x_public,revocation_public,direct_chat_id,
                    verified,key_changed_warning,revoked,rotation_seq,added_at_ms,last_seen_ms,capabilities
             FROM contacts WHERE revocation_public=?1 LIMIT 1",
        )?;
        let result = stmt
            .query_row(params![revocation_public.to_vec()], contact_from_row)
            .optional()?;
        Ok(result)
    }

    pub fn list_contacts(&self) -> Result<Vec<Contact>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT id,nickname,user_id,ed_public,x_public,revocation_public,direct_chat_id,
                    verified,key_changed_warning,revoked,rotation_seq,added_at_ms,last_seen_ms,capabilities
             FROM contacts ORDER BY nickname COLLATE NOCASE",
        )?;
        let rows = stmt.query_map([], contact_from_row)?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    pub fn set_contact_verified(
        &self,
        user_id: &str,
        verified: bool,
        clear_warning: bool,
    ) -> Result<()> {
        let conn = self.conn.lock();
        if clear_warning {
            conn.execute(
                "UPDATE contacts SET verified=?2, key_changed_warning=0, revoked=0 WHERE user_id=?1 OR id=?1",
                params![user_id, verified as i32],
            )?;
        } else {
            conn.execute(
                "UPDATE contacts SET verified=?2 WHERE user_id=?1 OR id=?1",
                params![user_id, verified as i32],
            )?;
        }
        Ok(())
    }

    pub fn mark_contact_revoked(&self, user_id: &str) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute(
            "UPDATE contacts SET verified=0, key_changed_warning=1, revoked=1 WHERE user_id=?1 OR id=?1",
            params![user_id],
        )?;
        Ok(())
    }

    /// Migrate local user_id & direct chat IDs across DB tables after local key rotation.
    pub fn migrate_local_identity_in_chats(
        &self,
        old_user_id: &str,
        new_user_id: &str,
        new_nickname: &str,
        new_ed_public: &[u8; 32],
        new_x_public: &[u8; 32],
    ) -> Result<Vec<(String, String)>> {
        let contacts = self.list_contacts()?;
        let mut migrations = Vec::new();
        let conn = self.conn.lock();
        conn.execute("PRAGMA foreign_keys=OFF", [])?;
        let res = (|| -> Result<()> {
            let tx = conn.unchecked_transaction()?;
            for contact in contacts {
                let old_chat_id = contact.direct_chat_id.clone();
                let new_chat_id = crate::identity::direct_chat_id(new_user_id, &contact.user_id);
                if old_chat_id != new_chat_id {
                    tx.execute(
                        "UPDATE contacts SET direct_chat_id=?2 WHERE id=?1",
                        params![contact.id, new_chat_id],
                    )?;
                    tx.execute(
                        "UPDATE chats SET id=?2 WHERE id=?1",
                        params![old_chat_id, new_chat_id],
                    )?;
                    tx.execute(
                        "UPDATE messages SET chat_id=?2 WHERE chat_id=?1",
                        params![old_chat_id, new_chat_id],
                    )?;
                    tx.execute(
                        "UPDATE media SET chat_id=?2 WHERE chat_id=?1",
                        params![old_chat_id, new_chat_id],
                    )?;
                    migrations.push((old_chat_id, new_chat_id));
                }
            }
            tx.execute(
                "UPDATE chats SET creator_id=?2 WHERE creator_id=?1",
                params![old_user_id, new_user_id],
            )?;
            tx.execute(
                "UPDATE chat_members SET user_id=?2, nickname=?3, ed_public=?4, x_public=?5 WHERE user_id=?1",
                params![
                    old_user_id,
                    new_user_id,
                    new_nickname,
                    new_ed_public.to_vec(),
                    new_x_public.to_vec()
                ],
            )?;
            tx.execute(
                "UPDATE group_sender_chains SET sender_id=?2 WHERE sender_id=?1",
                params![old_user_id, new_user_id],
            )?;
            tx.execute(
                "UPDATE group_skipped_keys SET sender_id=?2 WHERE sender_id=?1",
                params![old_user_id, new_user_id],
            )?;
            tx.commit()?;
            Ok(())
        })();
        let _ = conn.execute("PRAGMA foreign_keys=ON", []);
        res?;
        Ok(migrations)
    }

    /// Update a remote contact after verifying a `KeyRotationCert` or manual QR replacement.
    #[allow(clippy::too_many_arguments)]
    pub fn migrate_contact_key(
        &self,
        old_user_id: &str,
        new_user_id: &str,
        new_nickname: &str,
        new_ed_public: &[u8; 32],
        new_x_public: &[u8; 32],
        new_revocation_public: Option<&[u8; 32]>,
        new_direct_chat_id: &str,
        seq: u64,
        verified: bool,
        key_changed_warning: bool,
        revoked: bool,
    ) -> Result<(String, String)> {
        let old_contact =
            self.get_contact(old_user_id)?
                .ok_or_else(|| RelayError::UnknownPeer {
                    peer_id: old_user_id.to_string(),
                })?;
        let old_chat_id = old_contact.direct_chat_id;
        let conn = self.conn.lock();
        conn.execute("PRAGMA foreign_keys=OFF", [])?;
        let res = (|| -> Result<()> {
            let tx = conn.unchecked_transaction()?;
            if old_user_id != new_user_id {
                if let Some(temp_chat_id) = tx
                    .query_row(
                        "SELECT direct_chat_id FROM contacts WHERE user_id=?1 OR id=?1 LIMIT 1",
                        params![new_user_id],
                        |r| r.get::<_, String>(0),
                    )
                    .optional()?
                {
                    tx.execute(
                        "DELETE FROM contacts WHERE user_id=?1 OR id=?1",
                        params![new_user_id],
                    )?;
                    if temp_chat_id != old_chat_id {
                        let msg_count: i64 = tx.query_row(
                            "SELECT COUNT(*) FROM messages WHERE chat_id=?1",
                            params![temp_chat_id],
                            |r| r.get(0),
                        )?;
                        if msg_count == 0 {
                            tx.execute("DELETE FROM chats WHERE id=?1", params![temp_chat_id])?;
                        }
                    }
                }
            }
            tx.execute(
                "UPDATE contacts SET
                    id=?2,
                    user_id=?2,
                    nickname=?3,
                    ed_public=?4,
                    x_public=?5,
                    revocation_public=COALESCE(?6, revocation_public),
                    direct_chat_id=?7,
                    rotation_seq=?8,
                    verified=?9,
                    key_changed_warning=?10,
                    revoked=?11
                 WHERE user_id=?1 OR id=?1",
                params![
                    old_user_id,
                    new_user_id,
                    new_nickname,
                    new_ed_public.to_vec(),
                    new_x_public.to_vec(),
                    new_revocation_public.map(|k| k.to_vec()),
                    new_direct_chat_id,
                    seq as i64,
                    verified as i32,
                    key_changed_warning as i32,
                    revoked as i32,
                ],
            )?;
            if old_chat_id != new_direct_chat_id {
                tx.execute(
                    "UPDATE chats SET id=?2, title=?3 WHERE id=?1",
                    params![old_chat_id, new_direct_chat_id, new_nickname],
                )?;
                tx.execute(
                    "UPDATE messages SET chat_id=?2 WHERE chat_id=?1",
                    params![old_chat_id, new_direct_chat_id],
                )?;
                tx.execute(
                    "UPDATE media SET chat_id=?2 WHERE chat_id=?1",
                    params![old_chat_id, new_direct_chat_id],
                )?;
            }
            tx.execute(
                "UPDATE outbox SET peer_id=?2 WHERE peer_id=?1",
                params![old_user_id, new_user_id],
            )?;
            tx.execute(
                "UPDATE chat_members SET user_id=?2, nickname=?3, ed_public=?4, x_public=?5 WHERE user_id=?1",
                params![
                    old_user_id,
                    new_user_id,
                    new_nickname,
                    new_ed_public.to_vec(),
                    new_x_public.to_vec()
                ],
            )?;
            tx.execute(
                "UPDATE group_sender_chains SET sender_id=?2 WHERE sender_id=?1",
                params![old_user_id, new_user_id],
            )?;
            tx.execute(
                "UPDATE group_skipped_keys SET sender_id=?2 WHERE sender_id=?1",
                params![old_user_id, new_user_id],
            )?;
            tx.commit()?;
            Ok(())
        })();
        let _ = conn.execute("PRAGMA foreign_keys=ON", []);
        res?;
        Ok((old_chat_id, new_direct_chat_id.to_string()))
    }

    pub fn update_group_member_key(
        &self,
        old_user_id: &str,
        new_user_id: &str,
        new_nickname: &str,
        new_ed_public: &[u8; 32],
        new_x_public: &[u8; 32],
    ) -> Result<Vec<String>> {
        let conn = self.conn.lock();
        let mut group_ids = Vec::new();
        {
            let mut stmt = conn.prepare("SELECT chat_id FROM chat_members WHERE user_id=?1")?;
            let rows = stmt.query_map(params![old_user_id], |r| r.get::<_, String>(0))?;
            for gid in rows.filter_map(|r| r.ok()) {
                group_ids.push(gid);
            }
        }
        if !group_ids.is_empty() {
            conn.execute(
                "UPDATE chat_members SET user_id=?2, nickname=?3, ed_public=?4, x_public=?5 WHERE user_id=?1",
                params![
                    old_user_id,
                    new_user_id,
                    new_nickname,
                    new_ed_public.to_vec(),
                    new_x_public.to_vec()
                ],
            )?;
            conn.execute(
                "UPDATE group_sender_chains SET sender_id=?2 WHERE sender_id=?1",
                params![old_user_id, new_user_id],
            )?;
            conn.execute(
                "UPDATE group_skipped_keys SET sender_id=?2 WHERE sender_id=?1",
                params![old_user_id, new_user_id],
            )?;
        }
        Ok(group_ids)
    }

    pub fn touch_contact(&self, user_id: &str, timestamp_ms: i64) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute(
            "UPDATE contacts SET last_seen_ms=?2 WHERE user_id=?1 OR id=?1",
            params![user_id, timestamp_ms],
        )?;
        Ok(())
    }

    pub fn set_contact_capabilities(&self, user_id: &str, capabilities: u32) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute(
            "UPDATE contacts SET capabilities=?2 WHERE user_id=?1 OR id=?1",
            params![user_id, capabilities as i64],
        )?;
        Ok(())
    }
}
