use std::path::Path;
use std::sync::Arc;

use zeroize::{Zeroize, Zeroizing};

use crate::backup::{inspect_backup_header, read_encrypted_backup, write_encrypted_backup};
use crate::error::{RelayError, Result};
use crate::models::{BackupMetadata, EngineEvents, IdentityInfo};

use super::RelayEngine;

#[uniffi::export]
impl RelayEngine {
    pub fn export_backup(
        &self,
        dest_path: String,
        mut password: String,
        include_history: bool,
    ) -> Result<u64> {
        let pw_bytes = Zeroizing::new(password.as_bytes().to_vec());
        password.zeroize();
        if dest_path.trim().is_empty() {
            return Err(RelayError::invalid("backup destination path is empty"));
        }
        let identity = self.require_identity()?;
        let payload = self.db.export_backup_payload(&identity, include_history)?;
        write_encrypted_backup(Path::new(&dest_path), pw_bytes, &payload)
    }

    pub fn inspect_backup_header(&self, src_path: String) -> Result<BackupMetadata> {
        if src_path.trim().is_empty() {
            return Err(RelayError::invalid("backup source path is empty"));
        }
        inspect_backup_header(Path::new(&src_path))
    }

    pub fn import_backup(&self, src_path: String, mut password: String) -> Result<IdentityInfo> {
        let pw_bytes = Zeroizing::new(password.as_bytes().to_vec());
        password.zeroize();
        if src_path.trim().is_empty() {
            return Err(RelayError::invalid("backup source path is empty"));
        }
        // Decrypt & authenticate completely before mutating any local DB state.
        let payload = read_encrypted_backup(Path::new(&src_path), pw_bytes)?;
        let restored = self.db.restore_backup_payload(&payload)?;
        let info = restored.info();

        *self.identity.write() = Some(Arc::new(restored));
        self.sessions.lock().clear();
        self.pending_handshakes.lock().clear();
        self.noise_recovery_at.lock().clear();
        self.fragments.lock().clear();
        self.pending_frames.lock().clear();
        self.spray_history.lock().clear();
        self.last_group_presence_at.lock().clear();
        self.bloom.lock().clear();
        *self.event_queue.lock() = EngineEvents::default();

        if let Ok(entries) = std::fs::read_dir(&self.media_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_file() {
                    let _ = std::fs::remove_file(path);
                }
            }
        }
        Ok(info)
    }
}
