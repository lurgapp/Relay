use thiserror::Error;

/// Every failure that can cross the FFI boundary. Variants intentionally carry
/// human-readable context instead of implementation details so the Kotlin layer
/// can surface actionable messages without knowing the Rust internals.
#[derive(Debug, Error, uniffi::Error)]
pub enum RelayError {
    #[error("invalid input: {detail}")]
    InvalidInput { detail: String },

    #[error("cryptographic failure: {detail}")]
    Crypto { detail: String },

    #[error("storage failure: {detail}")]
    Storage { detail: String },

    #[error("protocol violation: {detail}")]
    Protocol { detail: String },

    #[error("unknown peer: {peer_id}")]
    UnknownPeer { peer_id: String },

    #[error("unknown chat: {chat_id}")]
    UnknownChat { chat_id: String },

    #[error("identity is not initialized")]
    IdentityMissing,

    #[error("a secure session is not available for peer {peer_id}")]
    SessionMissing { peer_id: String },

    #[error("packet has expired or its TTL is exhausted")]
    Expired,
}

impl RelayError {
    pub fn invalid(message: impl Into<String>) -> Self {
        Self::InvalidInput {
            detail: message.into(),
        }
    }

    pub fn crypto(message: impl Into<String>) -> Self {
        Self::Crypto {
            detail: message.into(),
        }
    }

    pub fn storage(message: impl Into<String>) -> Self {
        Self::Storage {
            detail: message.into(),
        }
    }

    pub fn protocol(message: impl Into<String>) -> Self {
        Self::Protocol {
            detail: message.into(),
        }
    }
}

impl From<rusqlite::Error> for RelayError {
    fn from(value: rusqlite::Error) -> Self {
        Self::Storage {
            detail: value.to_string(),
        }
    }
}

impl From<bincode::Error> for RelayError {
    fn from(value: bincode::Error) -> Self {
        Self::Protocol {
            detail: format!("binary codec: {value}"),
        }
    }
}

impl From<std::io::Error> for RelayError {
    fn from(value: std::io::Error) -> Self {
        Self::Storage {
            detail: value.to_string(),
        }
    }
}

pub type Result<T> = std::result::Result<T, RelayError>;
