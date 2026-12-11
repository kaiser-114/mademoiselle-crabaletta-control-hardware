use thiserror::Error;

/// Domain, validation, storage, and hardware provider error type.
#[derive(Debug, Error)]
pub enum FurinaError {
    #[error("Validation failed: {0}")]
    Validation(String),

    #[error("Resource not found: {0}")]
    NotFound(String),

    #[error("Built-in profile cannot be deleted: {0}")]
    BuiltInProtected(String),

    #[error("Capability '{capability}' is not controllable: {reason}")]
    CapabilityBlocked { capability: String, reason: String },

    #[error("Provider '{provider}' failed: {message}")]
    Provider { provider: String, message: String },

    #[error("Database error: {0}")]
    Storage(#[from] rusqlite::Error),

    #[error("Serialization error: {0}")]
    Serialization(#[from] serde_json::Error),

    #[error("Internal error: {0}")]
    Internal(String),
}

pub type FurinaResult<T> = Result<T, FurinaError>;
