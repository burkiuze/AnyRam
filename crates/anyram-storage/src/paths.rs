//! OS-appropriate locations for AnyRAM's files.
//!
//! | OS | data (history.db) | config (config.json) |
//! |---|---|---|
//! | Linux | `$XDG_DATA_HOME/anyram` (`~/.local/share/anyram`) | `$XDG_CONFIG_HOME/anyram` |
//! | Windows | `%APPDATA%\AnyRAM\data` | `%APPDATA%\AnyRAM\config` |
//! | macOS | `~/Library/Application Support/AnyRAM` | same |
//!
//! `ANYRAM_DATA_DIR` and `ANYRAM_CONFIG_DIR` override the defaults (used by
//! tests and portable installs).

use directories::ProjectDirs;
use std::path::PathBuf;

fn project() -> Option<ProjectDirs> {
    ProjectDirs::from("", "", "AnyRAM")
}

pub fn data_dir() -> Option<PathBuf> {
    if let Some(d) = std::env::var_os("ANYRAM_DATA_DIR") {
        return Some(PathBuf::from(d));
    }
    project().map(|p| p.data_dir().to_path_buf())
}

pub fn config_dir() -> Option<PathBuf> {
    if let Some(d) = std::env::var_os("ANYRAM_CONFIG_DIR") {
        return Some(PathBuf::from(d));
    }
    project().map(|p| p.config_dir().to_path_buf())
}

pub fn database_path() -> Option<PathBuf> {
    data_dir().map(|d| d.join("history.db"))
}

pub fn config_path() -> Option<PathBuf> {
    config_dir().map(|d| d.join("config.json"))
}
