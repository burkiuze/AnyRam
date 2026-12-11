use thiserror::Error;

/// Errors shared by AnyRAM crates.
#[derive(Debug, Error)]
pub enum CoreError {
    #[error("invalid configuration: {0}")]
    InvalidConfig(String),
    #[error("invalid value `{value}`: {reason}")]
    Parse { value: String, reason: String },
    #[error("process {pid} not found")]
    ProcessNotFound { pid: u32 },
    #[error("platform error: {0}")]
    Platform(String),
    #[error("sampler is not running")]
    SamplerStopped,
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
}

pub type Result<T, E = CoreError> = std::result::Result<T, E>;
