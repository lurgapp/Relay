use rusqlite::{params, OptionalExtension};

use crate::error::{RelayError, Result};
use crate::models::{MediaInfo, MediaManifest};

use super::rows::{media_from_row, media_type_str};
use super::Database;

impl Database {
    pub fn insert_media(
        &self,
        manifest: &MediaManifest,
        message_id: &str,
        chat_id: &str,
        file_path: Option<&str>,
        complete: bool,
    ) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute(
            "INSERT OR REPLACE INTO media
                (id,message_id,chat_id,media_type,mime_type,file_name,file_path,size_bytes,
                 duration_ms,width,height,chunk_size,total_chunks,received_chunks,complete,sha256_hex)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16)",
            params![
                manifest.media_id,
                message_id,
                chat_id,
                media_type_str(manifest.media_type),
                manifest.mime_type,
                manifest.file_name,
                file_path,
                manifest.size_bytes as i64,
                manifest.duration_ms,
                manifest.width,
                manifest.height,
                manifest.chunk_size,
                manifest.total_chunks,
                if complete { manifest.total_chunks } else { 0 },
                complete as i32,
                manifest.sha256_hex,
            ],
        )?;
        conn.execute(
            "UPDATE messages SET media_id=?2 WHERE id=?1",
            params![message_id, manifest.media_id],
        )?;
        Ok(())
    }

    pub fn media_message_id(&self, media_id: &str) -> Result<Option<String>> {
        let conn = self.conn.lock();
        Ok(conn
            .query_row(
                "SELECT message_id FROM media WHERE id=?1",
                params![media_id],
                |row| row.get(0),
            )
            .optional()?)
    }

    pub fn store_media_chunk(
        &self,
        media_id: &str,
        index: u32,
        data: &[u8],
    ) -> Result<(u32, u32, bool)> {
        let conn = self.conn.lock();
        let total: u32 = conn
            .query_row(
                "SELECT total_chunks FROM media WHERE id=?1",
                params![media_id],
                |row| row.get::<_, i64>(0),
            )
            .optional()?
            .ok_or_else(|| RelayError::protocol("media chunk for unknown media id"))?
            .clamp(0, u32::MAX as i64) as u32;
        conn.execute(
            "INSERT OR IGNORE INTO media_chunks (media_id,chunk_index,data) VALUES (?1,?2,?3)",
            params![media_id, index, data],
        )?;
        let received: u32 = conn.query_row(
            "SELECT COUNT(*) FROM media_chunks WHERE media_id=?1",
            params![media_id],
            |row| row.get::<_, i64>(0),
        )? as u32;
        let complete = received >= total && total > 0;
        conn.execute(
            "UPDATE media SET received_chunks=?2, complete=?3 WHERE id=?1",
            params![media_id, received, complete as i32],
        )?;
        Ok((received.min(total), total, complete))
    }

    pub fn media_chunks(&self, media_id: &str) -> Result<Vec<(u32, Vec<u8>)>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT chunk_index,data FROM media_chunks WHERE media_id=?1 ORDER BY chunk_index",
        )?;
        let rows = stmt.query_map(params![media_id], |row| {
            Ok((row.get::<_, i64>(0)? as u32, row.get::<_, Vec<u8>>(1)?))
        })?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    pub fn media(&self, media_id: &str) -> Result<Option<MediaInfo>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT id,media_type,mime_type,file_name,file_path,size_bytes,duration_ms,width,height,
                    chunk_size,total_chunks,received_chunks,complete,sha256_hex
             FROM media WHERE id=?1",
        )?;
        Ok(stmt
            .query_row(params![media_id], media_from_row)
            .optional()?)
    }

    pub fn media_for_message(&self, message_id: &str) -> Result<Option<MediaInfo>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT id,media_type,mime_type,file_name,file_path,size_bytes,duration_ms,width,height,
                    chunk_size,total_chunks,received_chunks,complete,sha256_hex
             FROM media WHERE message_id=?1",
        )?;
        Ok(stmt
            .query_row(params![message_id], media_from_row)
            .optional()?)
    }

    pub fn set_media_path(&self, media_id: &str, file_path: &str) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute(
            "UPDATE media SET file_path=?2 WHERE id=?1",
            params![media_id, file_path],
        )?;
        Ok(())
    }

    pub fn complete_media(&self, media_id: &str, file_path: &str) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute(
            "UPDATE media SET file_path=?2, complete=1, received_chunks=total_chunks WHERE id=?1",
            params![media_id, file_path],
        )?;
        Ok(())
    }

    pub fn clear_media_chunks(&self, media_id: &str) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute(
            "DELETE FROM media_chunks WHERE media_id=?1",
            params![media_id],
        )?;
        conn.execute(
            "UPDATE media SET received_chunks=0, complete=0 WHERE id=?1",
            params![media_id],
        )?;
        Ok(())
    }

    pub fn delete_media_chunks(&self, media_id: &str) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute(
            "DELETE FROM media_chunks WHERE media_id=?1",
            params![media_id],
        )?;
        Ok(())
    }

    pub fn media_storage_bytes(&self) -> Result<u64> {
        let conn = self.conn.lock();
        let size: i64 = conn.query_row(
            "SELECT COALESCE(SUM(LENGTH(data)),0) FROM media_chunks",
            [],
            |row| row.get(0),
        )?;
        Ok(size.max(0) as u64)
    }
}
