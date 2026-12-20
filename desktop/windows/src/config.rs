use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DesktopConfig {
    /// 0 = Light, 1 = Dark, 2 = AMOLED Dark (default matches Android ThemeController)
    pub theme_mode: i32,
    pub relay_enabled: bool,
    pub broadcast_visible: bool,
    pub ack_enabled: bool,
    pub close_to_tray: bool,
    pub lan_port: u16,
    pub discovery_port: u16,
}

impl Default for DesktopConfig {
    fn default() -> Self {
        Self {
            theme_mode: 2,
            relay_enabled: true,
            broadcast_visible: true,
            ack_enabled: true,
            close_to_tray: true,
            // Matches Android WifiDirectTransport.PORT
            lan_port: 47471,
            discovery_port: 47472,
        }
    }
}

impl DesktopConfig {
    /// `%APPDATA%\Relay\settings.json` on Windows.
    pub fn config_path() -> PathBuf {
        dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("Relay")
            .join("settings.json")
    }

    /// `%LOCALAPPDATA%\Relay\` on Windows (SQLCipher DB, media cache, logs).
    pub fn data_dir() -> PathBuf {
        dirs::data_local_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("Relay")
    }

    pub fn load() -> Self {
        let path = Self::config_path();
        let mut cfg: Self = std::fs::read_to_string(path)
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default();
        if let Ok(port) = std::env::var("RELAY_TCP_PORT")
            .and_then(|v| v.parse().map_err(|_| std::env::VarError::NotPresent))
        {
            cfg.lan_port = port;
        }
        if let Ok(port) = std::env::var("RELAY_DISCOVERY_PORT")
            .and_then(|v| v.parse().map_err(|_| std::env::VarError::NotPresent))
        {
            cfg.discovery_port = port;
        }
        cfg
    }

    pub fn save(&self) {
        let path = Self::config_path();
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(path, json);
        }
    }
}
