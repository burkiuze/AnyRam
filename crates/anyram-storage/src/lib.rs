//! AnyRAM local history.
//!
//! * SQLite database in the OS data directory (or in memory);
//! * versioned migrations (`PRAGMA user_version`), WAL journal, time
//!   indexes, batched inserts in transactions;
//! * retention: raw system rows → per-minute aggregates → deletion,
//!   short-lived per-process rows, a size quota including the WAL file;
//! * failures never stop live monitoring: the [`writer::StorageWriter`]
//!   records gaps and keeps going, and a corrupt database is reported,
//!   never silently deleted.

pub mod paths;
mod schema;
pub mod store;
pub mod writer;

pub use store::{MaintenanceReport, Store, StoreStats, StoredMinute, StoredSystemPoint};
pub use writer::{StorageStatus, StorageWriter};

use thiserror::Error;

#[derive(Debug, Error)]
pub enum StorageError {
    #[error("database error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("database integrity check failed ({0}); the file was left untouched")]
    Corrupt(String),
    #[error("database schema version {found} is newer than this AnyRAM supports ({supported})")]
    TooNew { found: u32, supported: u32 },
    #[error("no data directory could be determined for this user")]
    NoDataDir,
}

pub type Result<T, E = StorageError> = std::result::Result<T, E>;
