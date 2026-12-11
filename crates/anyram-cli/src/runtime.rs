//! Shared CLI plumbing: errors, configuration, interruption, sampling.

use anyram_analysis::Analyzer;
use anyram_core::config::Config;
use anyram_core::sampler::{Sampler, SamplerConfig};
use anyram_core::source::Sample;
use anyram_core::{CoreError, MemorySource, SampleRequest};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// CLI failure, mapped to the documented exit codes.
#[derive(Debug)]
pub enum CliError {
    /// Wrong usage (exit code 2).
    Usage(String),
    /// Runtime failure (exit code 1).
    Runtime(String),
}

impl CliError {
    pub fn exit_code(&self) -> u8 {
        match self {
            CliError::Usage(_) => 2,
            CliError::Runtime(_) => 1,
        }
    }
}

impl std::fmt::Display for CliError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CliError::Usage(m) | CliError::Runtime(m) => f.write_str(m),
        }
    }
}

impl From<CoreError> for CliError {
    fn from(e: CoreError) -> Self {
        match e {
            CoreError::InvalidConfig(_) | CoreError::Parse { .. } => CliError::Usage(e.to_string()),
            other => CliError::Runtime(other.to_string()),
        }
    }
}

impl From<anyram_storage::StorageError> for CliError {
    fn from(e: anyram_storage::StorageError) -> Self {
        CliError::Runtime(e.to_string())
    }
}

impl From<std::io::Error> for CliError {
    fn from(e: std::io::Error) -> Self {
        CliError::Runtime(e.to_string())
    }
}

impl From<serde_json::Error> for CliError {
    fn from(e: serde_json::Error) -> Self {
        CliError::Runtime(e.to_string())
    }
}

pub type CliResult<T = ()> = Result<T, CliError>;

static INTERRUPTED: AtomicBool = AtomicBool::new(false);

/// Install the Ctrl+C handler once. The first Ctrl+C requests a clean
/// shutdown (loops finish, history is flushed); a second one exits.
pub fn install_ctrlc() {
    let result = ctrlc::set_handler(|| {
        if INTERRUPTED.swap(true, Ordering::SeqCst) {
            std::process::exit(130);
        }
    });
    if let Err(e) = result {
        tracing::debug!("could not install Ctrl+C handler: {e}");
    }
}

pub fn interrupted() -> bool {
    INTERRUPTED.load(Ordering::SeqCst)
}

/// Sleep up to `d`, returning early (with `true`) if interrupted.
pub fn sleep_interruptible(d: Duration) -> bool {
    let end = Instant::now() + d;
    while Instant::now() < end {
        if interrupted() {
            return true;
        }
        std::thread::sleep((end - Instant::now()).min(Duration::from_millis(50)));
    }
    interrupted()
}

/// Effective configuration and where it came from.
#[derive(Debug, Clone)]
pub struct Ctx {
    pub config: Config,
    pub config_path: Option<PathBuf>,
}

pub fn load_ctx(path: Option<PathBuf>) -> CliResult<Ctx> {
    let path = path.or_else(anyram_storage::paths::config_path);
    let config = match &path {
        Some(p) => Config::load(p)
            .map_err(|e| CliError::Usage(format!("config file {}: {e}", p.display())))?,
        None => Config::default(),
    };
    Ok(Ctx {
        config,
        config_path: path,
    })
}

pub fn parse_duration_arg(s: &str) -> Result<Duration, String> {
    anyram_core::units::parse_duration(s).map_err(|e| e.to_string())
}

/// Interval for system-wide sampling: 1–60 s.
pub fn parse_interval_arg(s: &str) -> Result<Duration, String> {
    let d = parse_duration_arg(s)?;
    if d < Duration::from_secs(1) || d > Duration::from_secs(60) {
        return Err("interval must be between 1s and 60s".into());
    }
    Ok(d)
}

/// Interval for single-process benchmarks: 100 ms – 60 s.
pub fn parse_bench_interval_arg(s: &str) -> Result<Duration, String> {
    let d = parse_duration_arg(s)?;
    if d < Duration::from_millis(100) || d > Duration::from_secs(60) {
        return Err("interval must be between 100ms and 60s".into());
    }
    Ok(d)
}

pub fn parse_size_arg(s: &str) -> Result<u64, String> {
    anyram_core::units::parse_size(s).map_err(|e| e.to_string())
}

/// Two quick samples ~0.5 s apart so CPU percentages and rates exist.
pub fn quick_samples(source: &mut dyn MemorySource, processes: bool) -> (Sample, Sample) {
    let req = SampleRequest {
        processes,
        deep: Vec::new(),
    };
    let first = source.sample(&req);
    std::thread::sleep(Duration::from_millis(500));
    let mut second = source.sample(&req);
    second.seq = 1;
    (first, second)
}

/// Run the shared sampler for `duration`, feeding every sample to
/// `analyzer` and `on_sample`. Stops early on Ctrl+C.
pub fn observe(
    source: Box<dyn MemorySource>,
    analyzer: &mut Analyzer,
    interval: Duration,
    duration: Duration,
    mut on_sample: impl FnMut(&Sample, &Analyzer),
) -> CliResult<bool> {
    let sampler = Sampler::spawn(
        source,
        SamplerConfig {
            interval,
            ..SamplerConfig::default()
        },
    )?;
    let started = Instant::now();
    let mut interrupted_early = false;
    loop {
        if interrupted() {
            interrupted_early = true;
            break;
        }
        if started.elapsed() >= duration {
            break;
        }
        if let Some(s) = sampler.recv_timeout(Duration::from_millis(100))? {
            let copy = s.clone();
            analyzer.ingest(s);
            on_sample(&copy, analyzer);
        }
    }
    sampler.stop();
    Ok(interrupted_early)
}
