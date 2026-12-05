use rusqlite::{params, OptionalExtension};
use zeroize::Zeroizing;

use crate::error::{RelayError, Result};
use crate::identity::Identity;
use crate::models::KeyRotationCert;

use super::Database;

impl Database {
    pub fn save_identity(&self, identity: &Identity) -> Result<()> {
        let ed_sec = identity.secret_ed25519()?;
        let x_sec = identity.secret_x25519()?;
        let rev_sec = identity.secret_revocation()?;

        let ed_sealed = self.seal_secret(b"identity:ed", &*ed_sec)?;
        let x_sealed = self.seal_secret(b"identity:x", &*x_sec)?;
        let rev_sealed = match rev_sec {
            Some(sec) => Some(self.seal_secret(b"identity:rev", &*sec)?),
            None => None,
        };
        let rev_pub = if identity.revocation_public() != [0u8; 32] {
            Some(identity.revocation_public().to_vec())
        } else {
            None
        };

        let conn = self.conn.lock();
        conn.execute(
            "INSERT INTO identity (id, nickname, created_at_ms, ed_secret, x_secret, ed_public, x_public, revocation_secret, revocation_public, rotation_seq)
             VALUES (1, ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(id) DO UPDATE SET
                nickname=excluded.nickname,
                ed_secret=excluded.ed_secret,
                x_secret=excluded.x_secret,
                ed_public=excluded.ed_public,
                x_public=excluded.x_public,
                revocation_secret=COALESCE(excluded.revocation_secret, identity.revocation_secret),
                revocation_public=COALESCE(excluded.revocation_public, identity.revocation_public),
                rotation_seq=excluded.rotation_seq",
            params![
                identity.nickname,
                identity.created_at_ms,
                ed_sealed,
                x_sealed,
                identity.ed25519_public().to_vec(),
                identity.x25519_public().to_vec(),
                rev_sealed,
                rev_pub,
                identity.rotation_seq as i64,
            ],
        )?;
        Ok(())
    }

    pub fn load_identity(&self) -> Result<Option<Identity>> {
        let conn = self.conn.lock();
        let row = conn
            .query_row(
                "SELECT nickname, created_at_ms, ed_secret, x_secret, revocation_secret, revocation_public, rotation_seq
                 FROM identity WHERE id=1",
                [],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, i64>(1)?,
                        row.get::<_, Vec<u8>>(2)?,
                        row.get::<_, Vec<u8>>(3)?,
                        row.get::<_, Option<Vec<u8>>>(4)?,
                        row.get::<_, Option<Vec<u8>>>(5)?,
                        row.get::<_, i64>(6)?,
                    ))
                },
            )
            .optional()?;
        drop(conn);
        match row {
            None => Ok(None),
            Some((nickname, created_at, ed_blob, x_blob, rev_sec_blob, rev_pub_blob, rot_seq)) => {
                let ed_raw = self.open_secret(b"identity:ed", &ed_blob)?;
                let x_raw = self.open_secret(b"identity:x", &x_blob)?;
                let mut ed = Zeroizing::new([0u8; 32]);
                let mut x = Zeroizing::new([0u8; 32]);
                if ed_raw.len() != 32 || x_raw.len() != 32 {
                    return Err(RelayError::storage("stored identity key has wrong length"));
                }
                ed.copy_from_slice(&ed_raw);
                x.copy_from_slice(&x_raw);

                let rev_sec: Option<Zeroizing<[u8; 32]>> = match rev_sec_blob {
                    Some(blob) => {
                        let raw = self.open_secret(b"identity:rev", &blob)?;
                        if raw.len() != 32 {
                            return Err(RelayError::storage(
                                "stored revocation key has wrong length",
                            ));
                        }
                        let mut arr = Zeroizing::new([0u8; 32]);
                        arr.copy_from_slice(&raw);
                        Some(arr)
                    }
                    None => None,
                };
                let rev_pub = match rev_pub_blob {
                    Some(b) if b.len() == 32 => {
                        let mut arr = [0u8; 32];
                        arr.copy_from_slice(&b);
                        Some(arr)
                    }
                    _ => None,
                };

                Ok(Some(Identity::from_all_secret_parts(
                    nickname,
                    created_at,
                    rot_seq.max(0) as u64,
                    &ed,
                    &x,
                    rev_pub,
                    rev_sec.as_deref(),
                )?))
            }
        }
    }

    pub fn save_rotation_cert(&self, cert: &KeyRotationCert) -> Result<()> {
        let bytes = bincode::serialize(cert)?;
        let conn = self.conn.lock();
        conn.execute(
            "INSERT OR REPLACE INTO key_rotation_history (seq, cert_bytes) VALUES (?1, ?2)",
            params![cert.seq as i64, bytes],
        )?;
        Ok(())
    }

    pub fn list_rotation_certs(&self) -> Result<Vec<KeyRotationCert>> {
        let conn = self.conn.lock();
        let mut stmt =
            conn.prepare("SELECT cert_bytes FROM key_rotation_history ORDER BY seq ASC")?;
        let rows = stmt.query_map([], |row| row.get::<_, Vec<u8>>(0))?;
        let mut out = Vec::new();
        for blob in rows.filter_map(|r| r.ok()) {
            if let Ok(cert) = bincode::deserialize::<KeyRotationCert>(&blob) {
                out.push(cert);
            }
        }
        Ok(out)
    }
}
