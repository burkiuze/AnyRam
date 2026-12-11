//! AnyRAM core: data model, units, configuration and the shared sampler.
//!
//! This crate has no dependency on any platform API, analysis rule, storage
//! backend or user interface. Every other AnyRAM crate builds on it.
//!
//! Conventions used throughout:
//! * memory amounts are `u64` **bytes**; formatting to IEC units (KiB, MiB,
//!   GiB) is a presentation concern ([`units::format_bytes`]);
//! * timestamps are UTC ([`time::UtcTime`]); durations are measured with the
//!   monotonic clock ([`std::time::Instant`]);
//! * a value that could not be measured is never reported as `0`: see
//!   [`metric::Metric`] and [`metric::Availability`].

pub mod config;
pub mod error;
pub mod metric;
pub mod model;
pub mod ring;
pub mod sampler;
pub mod source;
pub mod time;
pub mod units;

pub use error::{CoreError, Result};
pub use metric::{Availability, Metric, Quality};
pub use model::*;
pub use source::{MemorySource, SampleRequest};

/// Version of every JSON document AnyRAM emits (CLI output, reports, exports).
///
/// Bump the minor version for additive changes and the major version for
/// breaking ones. See `docs/json-schema.md`.
pub const SCHEMA_VERSION: &str = "1.0";

/// The AnyRAM version string, shared by every binary.
pub const ANYRAM_VERSION: &str = env!("CARGO_PKG_VERSION");
