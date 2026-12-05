use std::fs::File;
use std::io::Read;
use std::path::Path;

use rusqlite::{Connection, OptionalExtension};
use zeroize::Zeroizing;

use crate::crypto;
use crate::error::{RelayError, Result};

const SQLITE_PLAINTEXT_HEADER: &[u8; 16] = b"SQLite format 3\0";

pub(super) fn derive_sqlcipher_key(kek: &[u8; 32]) -> Zeroizing<[u8; 32]> {
    crypto::blake3_kdf(kek, b"relay-sqlcipher-db-key-v1")
}

pub(super) fn apply_sqlcipher_key(conn: &Connection, sqlcipher_key: &[u8; 32]) -> Result<()> {
    let pragma = Zeroizing::new(format!(
        "PRAGMA key = \"x'{}'\";",
        hex::encode(sqlcipher_key)
    ));
    conn.execute_batch(&pragma)?;
    conn.execute_batch("PRAGMA cipher_memory_security = ON;")?;
    conn.query_row("SELECT count(*) FROM sqlite_master", [], |r| {
        r.get::<_, i64>(0)
    })
    .map_err(|err| RelayError::crypto(format!("SQLCipher key verification failed: {err}")))?;
    Ok(())
}

pub(super) fn rekey_sqlcipher(conn: &Connection, new_sqlcipher_key: &[u8; 32]) -> Result<()> {
    let pragma = Zeroizing::new(format!(
        "PRAGMA rekey = \"x'{}'\";",
        hex::encode(new_sqlcipher_key)
    ));
    conn.execute_batch(&pragma)?;
    conn.execute_batch("VACUUM;")?;
    Ok(())
}

/// Re-encrypt all KEK-sealed columns (`RKE1`) when rotating the hardware key.
pub(super) fn rekey_sealed_secrets(
    conn: &Connection,
    old_kek: &[u8; 32],
    new_kek: &[u8; 32],
) -> Result<()> {
    use rusqlite::params;
    let re_seal = |aad: &[u8], blob: &[u8]| -> Result<Vec<u8>> {
        let plain = if crypto::is_sealed_blob(blob) {
            crypto::open_with_kek(old_kek, aad, blob)?
        } else {
            Zeroizing::new(blob.to_vec())
        };
        crypto::seal_with_kek(new_kek, aad, &plain)
    };

    let tx = conn.unchecked_transaction()?;
    {
        let mut stmt =
            tx.prepare("SELECT ed_secret, x_secret, revocation_secret FROM identity WHERE id=1")?;
        if let Some((ed, x, rev)) = stmt
            .query_row([], |r| {
                Ok((
                    r.get::<_, Vec<u8>>(0)?,
                    r.get::<_, Vec<u8>>(1)?,
                    r.get::<_, Option<Vec<u8>>>(2)?,
                ))
            })
            .optional()?
        {
            let new_ed = re_seal(b"identity:ed", &ed)?;
            let new_x = re_seal(b"identity:x", &x)?;
            let new_rev = rev
                .as_deref()
                .map(|b| re_seal(b"identity:rev", b))
                .transpose()?;
            tx.execute(
                "UPDATE identity SET ed_secret=?1, x_secret=?2, revocation_secret=?3 WHERE id=1",
                params![new_ed, new_x, new_rev],
            )?;
        }
    }
    {
        let mut stmt =
            tx.prepare("SELECT id, sender_key FROM chats WHERE sender_key IS NOT NULL")?;
        let rows: Vec<(String, Vec<u8>)> = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .filter_map(|r| r.ok())
            .collect();
        for (id, blob) in rows {
            let new_blob = re_seal(format!("group:{id}").as_bytes(), &blob)?;
            tx.execute(
                "UPDATE chats SET sender_key=?2 WHERE id=?1",
                params![id, new_blob],
            )?;
        }
    }
    {
        let mut stmt =
            tx.prepare("SELECT chat_id, sender_id, epoch, chain_key FROM group_sender_chains")?;
        let rows: Vec<(String, String, i64, Vec<u8>)> = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
            .filter_map(|r| r.ok())
            .collect();
        for (cid, sid, epoch, blob) in rows {
            let aad = format!("gchain:{cid}:{sid}:{epoch}");
            let new_blob = re_seal(aad.as_bytes(), &blob)?;
            tx.execute(
                "UPDATE group_sender_chains SET chain_key=?4 WHERE chat_id=?1 AND sender_id=?2 AND epoch=?3",
                params![cid, sid, epoch, new_blob],
            )?;
        }
    }
    {
        let mut stmt = tx.prepare(
            "SELECT chat_id, sender_id, epoch, msg_index, message_key FROM group_skipped_keys",
        )?;
        let rows: Vec<(String, String, i64, i64, Vec<u8>)> = stmt
            .query_map([], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })?
            .filter_map(|r| r.ok())
            .collect();
        for (cid, sid, epoch, idx, blob) in rows {
            let aad = format!("gskip:{cid}:{sid}:{epoch}:{idx}");
            let new_blob = re_seal(aad.as_bytes(), &blob)?;
            tx.execute(
                "UPDATE group_skipped_keys SET message_key=?5
                 WHERE chat_id=?1 AND sender_id=?2 AND epoch=?3 AND msg_index=?4",
                params![cid, sid, epoch, idx, new_blob],
            )?;
        }
    }
    tx.commit()?;
    Ok(())
}

pub(super) fn is_plaintext_sqlite(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if meta.len() < 16 {
        return false;
    }
    let Ok(mut file) = File::open(path) else {
        return false;
    };
    let mut header = [0u8; 16];
    file.read_exact(&mut header).is_ok() && &header == SQLITE_PLAINTEXT_HEADER
}

/// Transparently encrypt an existing legacy plaintext SQLite file using
/// SQLCipher's `sqlcipher_export` and atomically swap it into place.
pub(super) fn migrate_plaintext_to_sqlcipher(path: &Path, sqlcipher_key: &[u8; 32]) -> Result<()> {
    let tmp_path = path.with_extension("sqlite.sqlcipher.tmp");
    let _ = std::fs::remove_file(&tmp_path);

    {
        let plain_conn = Connection::open(path)?;
        plain_conn.busy_timeout(std::time::Duration::from_secs(5))?;
        let user_version: i64 = plain_conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        let escaped_tmp = tmp_path.to_string_lossy().replace('\'', "''");
        let attach = Zeroizing::new(format!(
            "ATTACH DATABASE '{escaped_tmp}' AS encrypted KEY \"x'{}'\";
             SELECT sqlcipher_export('encrypted');
             PRAGMA encrypted.user_version = {user_version};
             DETACH DATABASE encrypted;",
            hex::encode(sqlcipher_key)
        ));
        plain_conn.execute_batch(&attach)?;
    }

    for suffix in ["-wal", "-shm", "-journal"] {
        let sidecar = Path::new(&format!("{}{}", path.to_string_lossy(), suffix)).to_path_buf();
        let _ = std::fs::remove_file(sidecar);
    }
    std::fs::rename(&tmp_path, path)?;
    Ok(())
}
