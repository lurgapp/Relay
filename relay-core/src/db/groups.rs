use rusqlite::{params, OptionalExtension};
use zeroize::Zeroizing;

use crate::error::{RelayError, Result};
use crate::models::{now_ms, GroupInfo, MemberDescriptor};

use super::Database;

const MAX_SKIPPED_KEYS_PER_CHAIN: usize = 256;

impl Database {
    pub fn ensure_group_chat(
        &self,
        chat_id: &str,
        title: &str,
        key: &[u8; 32],
        epoch: u64,
    ) -> Result<()> {
        let sealed = self.seal_secret(format!("group:{chat_id}").as_bytes(), key)?;
        let conn = self.conn.lock();
        conn.execute(
            "INSERT INTO chats (id, kind, title, ttl, sender_key, sender_key_epoch, created_at_ms)
             VALUES (?1, 'group', ?2, 5, ?3, ?4, ?5)
             ON CONFLICT(id) DO UPDATE SET title=?2, sender_key=?3, sender_key_epoch=?4",
            params![chat_id, title, sealed, epoch as i64, now_ms()],
        )?;
        Ok(())
    }

    pub fn ensure_qr_group_chat(
        &self,
        group_id: &str,
        name: &str,
        group_key: &[u8; 32],
        creator_id: Option<&str>,
        created_at: i64,
        capabilities: u32,
    ) -> Result<()> {
        let sealed = self.seal_secret(format!("group:{group_id}").as_bytes(), group_key)?;
        let conn = self.conn.lock();
        conn.execute(
            "INSERT INTO chats (id, kind, title, ttl, sender_key, sender_key_epoch, creator_id, created_at_ms, capabilities)
             VALUES (?1, 'group', ?2, 5, ?3, 1, ?4, ?5, ?6)
             ON CONFLICT(id) DO UPDATE SET
                title=?2,
                creator_id=COALESCE(chats.creator_id, excluded.creator_id),
                capabilities=CASE WHEN chats.capabilities != 0 THEN (chats.capabilities & excluded.capabilities) ELSE excluded.capabilities END",
            params![group_id, name, sealed, creator_id, created_at, capabilities as i64],
        )?;
        Ok(())
    }

    pub fn rotate_group_epoch(
        &self,
        group_id: &str,
        new_key: &[u8; 32],
        new_epoch: u64,
    ) -> Result<()> {
        let sealed = self.seal_secret(format!("group:{group_id}").as_bytes(), new_key)?;
        let conn = self.conn.lock();
        let tx = conn.unchecked_transaction()?;
        tx.execute(
            "UPDATE chats SET sender_key=?2, sender_key_epoch=?3 WHERE id=?1 AND kind='group'",
            params![group_id, sealed, new_epoch as i64],
        )?;
        tx.execute(
            "DELETE FROM group_sender_chains WHERE chat_id=?1 AND epoch < ?2",
            params![group_id, new_epoch as i64],
        )?;
        tx.execute(
            "DELETE FROM group_skipped_keys WHERE chat_id=?1 AND epoch < ?2",
            params![group_id, new_epoch as i64],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn save_sender_chain(
        &self,
        chat_id: &str,
        sender_id: &str,
        epoch: u64,
        chain_index: u32,
        chain_key: &[u8; 32],
    ) -> Result<()> {
        let aad = format!("chain:{chat_id}:{sender_id}:{epoch}");
        let sealed = self.seal_secret(aad.as_bytes(), chain_key)?;
        let conn = self.conn.lock();
        conn.execute(
            "INSERT INTO group_sender_chains (chat_id, sender_id, epoch, chain_index, chain_key, updated_at_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(chat_id, sender_id, epoch) DO UPDATE SET
                chain_index=excluded.chain_index,
                chain_key=excluded.chain_key,
                updated_at_ms=excluded.updated_at_ms",
            params![
                chat_id,
                sender_id,
                epoch as i64,
                chain_index as i64,
                sealed,
                now_ms()
            ],
        )?;
        Ok(())
    }

    pub fn load_sender_chain(
        &self,
        chat_id: &str,
        sender_id: &str,
        epoch: u64,
    ) -> Result<Option<(u32, Zeroizing<[u8; 32]>)>> {
        let conn = self.conn.lock();
        let row: Option<(i64, Vec<u8>)> = conn
            .query_row(
                "SELECT chain_index, chain_key FROM group_sender_chains
                 WHERE chat_id=?1 AND sender_id=?2 AND epoch=?3",
                params![chat_id, sender_id, epoch as i64],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        drop(conn);
        match row {
            None => Ok(None),
            Some((idx, blob)) => {
                let aad = format!("chain:{chat_id}:{sender_id}:{epoch}");
                let raw = self.open_secret(aad.as_bytes(), &blob)?;
                if raw.len() != 32 {
                    return Err(RelayError::storage("stored chain key has wrong length"));
                }
                let mut key = Zeroizing::new([0u8; 32]);
                key.copy_from_slice(&raw);
                Ok(Some((idx.max(0) as u32, key)))
            }
        }
    }

    pub fn store_skipped_message_key(
        &self,
        chat_id: &str,
        sender_id: &str,
        epoch: u64,
        msg_index: u32,
        msg_key: &[u8; 32],
    ) -> Result<()> {
        let aad = format!("skip:{chat_id}:{sender_id}:{epoch}:{msg_index}");
        let sealed = self.seal_secret(aad.as_bytes(), msg_key)?;
        let conn = self.conn.lock();
        conn.execute(
            "INSERT OR IGNORE INTO group_skipped_keys
                (chat_id, sender_id, epoch, msg_index, message_key, created_at_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                chat_id,
                sender_id,
                epoch as i64,
                msg_index as i64,
                sealed,
                now_ms()
            ],
        )?;
        // Cap stored skipped keys per sender chain to bound storage.
        conn.execute(
            "DELETE FROM group_skipped_keys
             WHERE chat_id=?1 AND sender_id=?2 AND epoch=?3
               AND msg_index NOT IN (
                   SELECT msg_index FROM group_skipped_keys
                   WHERE chat_id=?1 AND sender_id=?2 AND epoch=?3
                   ORDER BY msg_index DESC LIMIT ?4
               )",
            params![
                chat_id,
                sender_id,
                epoch as i64,
                MAX_SKIPPED_KEYS_PER_CHAIN as i64
            ],
        )?;
        Ok(())
    }

    pub fn take_skipped_message_key(
        &self,
        chat_id: &str,
        sender_id: &str,
        epoch: u64,
        msg_index: u32,
    ) -> Result<Option<Zeroizing<[u8; 32]>>> {
        let conn = self.conn.lock();
        let blob: Option<Vec<u8>> = conn
            .query_row(
                "SELECT message_key FROM group_skipped_keys
                 WHERE chat_id=?1 AND sender_id=?2 AND epoch=?3 AND msg_index=?4",
                params![chat_id, sender_id, epoch as i64, msg_index as i64],
                |r| r.get(0),
            )
            .optional()?;
        if blob.is_some() {
            conn.execute(
                "DELETE FROM group_skipped_keys
                 WHERE chat_id=?1 AND sender_id=?2 AND epoch=?3 AND msg_index=?4",
                params![chat_id, sender_id, epoch as i64, msg_index as i64],
            )?;
        }
        drop(conn);
        match blob {
            None => Ok(None),
            Some(b) => {
                let aad = format!("skip:{chat_id}:{sender_id}:{epoch}:{msg_index}");
                let raw = self.open_secret(aad.as_bytes(), &b)?;
                if raw.len() != 32 {
                    return Err(RelayError::storage("skipped message key has wrong length"));
                }
                let mut key = Zeroizing::new([0u8; 32]);
                key.copy_from_slice(&raw);
                Ok(Some(key))
            }
        }
    }

    pub fn group_creator(&self, group_id: &str) -> Result<Option<String>> {
        let conn = self.conn.lock();
        let creator: Option<Option<String>> = conn
            .query_row(
                "SELECT creator_id FROM chats WHERE id=?1 AND kind='group'",
                params![group_id],
                |row| row.get(0),
            )
            .optional()?;
        Ok(creator.flatten())
    }

    pub fn remove_group_member(&self, chat_id: &str, user_id: &str) -> Result<u32> {
        let conn = self.conn.lock();
        conn.execute(
            "DELETE FROM chat_members WHERE chat_id=?1 AND user_id=?2",
            params![chat_id, user_id],
        )?;
        let remaining: i64 = conn.query_row(
            "SELECT COUNT(*) FROM chat_members WHERE chat_id=?1",
            params![chat_id],
            |row| row.get(0),
        )?;
        Ok(remaining.max(0) as u32)
    }

    pub fn get_group(&self, group_id: &str) -> Result<Option<GroupInfo>> {
        let conn = self.conn.lock();
        let row = conn
            .query_row(
                "SELECT id, title, sender_key, created_at_ms, capabilities FROM chats WHERE id=?1 AND kind='group'",
                params![group_id],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, Option<Vec<u8>>>(2)?,
                        row.get::<_, i64>(3)?,
                        row.get::<_, i64>(4)?.max(0) as u32,
                    ))
                },
            )
            .optional()?;
        drop(conn);
        match row {
            Some((id, name, Some(blob), created_at, capabilities)) => {
                let raw = self.open_secret(format!("group:{id}").as_bytes(), &blob)?;
                if raw.len() != 32 {
                    return Ok(None);
                }
                Ok(Some(GroupInfo {
                    group_id: id,
                    name,
                    group_key: raw.to_vec(),
                    created_at,
                    capabilities,
                }))
            }
            _ => Ok(None),
        }
    }

    pub fn list_group_ids(&self) -> Result<Vec<String>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare("SELECT id FROM chats WHERE kind='group'")?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    pub fn upsert_group_member_seen(
        &self,
        chat_id: &str,
        user_id: &str,
        nickname: &str,
        ed_public: &[u8; 32],
        x_public: &[u8; 32],
        last_seen_ms: i64,
        capabilities: u32,
    ) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute(
            "INSERT INTO chat_members (chat_id, user_id, nickname, ed_public, x_public, last_seen_ms, capabilities)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(chat_id, user_id) DO UPDATE SET
                nickname = excluded.nickname,
                ed_public = excluded.ed_public,
                last_seen_ms = MAX(COALESCE(chat_members.last_seen_ms, 0), excluded.last_seen_ms),
                capabilities = CASE WHEN excluded.capabilities != 0 THEN excluded.capabilities ELSE chat_members.capabilities END",
            params![
                chat_id,
                user_id,
                nickname,
                ed_public.to_vec(),
                x_public.to_vec(),
                last_seen_ms,
                capabilities as i64,
            ],
        )?;
        Ok(())
    }

    pub fn recompute_group_capabilities(
        &self,
        chat_id: &str,
        my_user_id: &str,
        local_caps: u32,
    ) -> Result<u32> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT capabilities FROM chat_members WHERE chat_id=?1 AND user_id!=?2 AND capabilities > 0",
        )?;
        let member_caps: Vec<u32> = stmt
            .query_map(params![chat_id, my_user_id], |r| {
                Ok(r.get::<_, i64>(0)?.max(0) as u32)
            })?
            .filter_map(|r| r.ok())
            .collect();
        drop(stmt);
        if member_caps.is_empty() {
            let current: u32 = conn
                .query_row(
                    "SELECT capabilities FROM chats WHERE id=?1",
                    params![chat_id],
                    |r| Ok(r.get::<_, i64>(0)?.max(0) as u32),
                )
                .optional()?
                .unwrap_or(local_caps);
            return Ok(current);
        }
        let mut agg = local_caps;
        for c in member_caps {
            agg &= c;
        }
        conn.execute(
            "UPDATE chats SET capabilities=?2 WHERE id=?1",
            params![chat_id, agg as i64],
        )?;
        Ok(agg)
    }

    pub fn replace_group_members(&self, chat_id: &str, members: &[MemberDescriptor]) -> Result<()> {
        let conn = self.conn.lock();
        let tx = conn.unchecked_transaction()?;
        tx.execute(
            "DELETE FROM chat_members WHERE chat_id=?1",
            params![chat_id],
        )?;
        for member in members {
            tx.execute(
                "INSERT OR REPLACE INTO chat_members
                    (chat_id,user_id,nickname,ed_public,x_public)
                 VALUES (?1,?2,?3,?4,?5)",
                params![
                    chat_id,
                    member.user_id,
                    member.nickname,
                    member.ed25519_public_key.to_vec(),
                    member.x25519_public_key.to_vec(),
                ],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn add_group_member(&self, chat_id: &str, member: &MemberDescriptor) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute(
            "INSERT OR REPLACE INTO chat_members
                (chat_id,user_id,nickname,ed_public,x_public)
             VALUES (?1,?2,?3,?4,?5)",
            params![
                chat_id,
                member.user_id,
                member.nickname,
                member.ed25519_public_key.to_vec(),
                member.x25519_public_key.to_vec(),
            ],
        )?;
        Ok(())
    }

    pub fn group_key(&self, chat_id: &str) -> Result<Option<(Zeroizing<[u8; 32]>, u64)>> {
        let conn = self.conn.lock();
        let row = conn
            .query_row(
                "SELECT sender_key, sender_key_epoch FROM chats WHERE id=?1 AND kind='group'",
                params![chat_id],
                |row| Ok((row.get::<_, Option<Vec<u8>>>(0)?, row.get::<_, i64>(1)?)),
            )
            .optional()?;
        drop(conn);
        match row {
            Some((Some(blob), epoch)) => {
                let raw = self.open_secret(format!("group:{chat_id}").as_bytes(), &blob)?;
                if raw.len() != 32 {
                    return Err(RelayError::storage("stored group key has wrong length"));
                }
                let mut key = Zeroizing::new([0u8; 32]);
                key.copy_from_slice(&raw);
                Ok(Some((key, epoch.max(1) as u64)))
            }
            _ => Ok(None),
        }
    }
}
