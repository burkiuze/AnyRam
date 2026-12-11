//! AnyRAM platform adapters.
//!
//! [`default_source`] returns the adapter for the current OS. Adapters
//! depend only on `anyram-core`; they know nothing about analysis rules,
//! storage or user interfaces.

#[cfg(target_os = "linux")]
pub mod linux;
#[cfg(target_os = "macos")]
pub mod macos;
#[cfg(windows)]
pub mod windows;

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
mod fallback;
mod sysinfo_procs;

/// Pure Linux procfs parsers, available on every OS for fixture tests.
#[cfg(not(target_os = "linux"))]
#[path = "linux/parse.rs"]
pub mod linux_parse;
#[cfg(target_os = "linux")]
pub use linux::parse as linux_parse;

use anyram_core::MemorySource;

/// The memory source for the operating system AnyRAM was compiled for.
pub fn default_source() -> Box<dyn MemorySource> {
    #[cfg(target_os = "linux")]
    {
        Box::new(linux::LinuxSource::new())
    }
    #[cfg(target_os = "macos")]
    {
        Box::new(macos::MacSource::new())
    }
    #[cfg(windows)]
    {
        Box::new(windows::WindowsSource::new())
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    {
        Box::new(fallback::GenericSource::new())
    }
}
