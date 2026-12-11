//! AnyRAM analysis engine.
//!
//! Depends only on `anyram-core`. The CLI, TUI and desktop app all use the
//! same rules from this crate, so they always agree.

pub mod benchmark;
pub mod engine;
pub mod export;
pub mod gaming;
pub mod history;
pub mod leak;
pub mod predict;
pub mod pressure;
pub mod protected;
pub mod recommend;
pub mod stats;

pub use engine::{AlertEvent, AnalysisReport, Analyzer, ProcessView};
pub use leak::{LeakFinding, LeakVerdict, SUSPECTED_LABEL};
pub use predict::PredictionOutcome;
pub use pressure::{PressureAssessment, PressureEvaluator, PressureSignal};
