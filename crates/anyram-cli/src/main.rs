//! `anyram` — understand your memory. Optimize your system. Own your performance.
//!
//! Exit codes: 0 success, 1 runtime error, 2 usage error. Machine output
//! (`--json`) goes to stdout; logs go to stderr. The CLI never starts a GUI.

mod commands;
mod output;
mod runtime;
mod tui;

use clap::{Args, Parser, Subcommand, ValueEnum};
use runtime::{
    CliError, parse_bench_interval_arg, parse_duration_arg, parse_interval_arg, parse_size_arg,
};
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

#[derive(Debug, Parser)]
#[command(
    name = "anyram",
    version,
    about = "Understand your memory. Optimize your system. Own your performance.",
    long_about = "AnyRAM is a local, read-only memory observability tool. It explains memory \
pressure, tracks process behaviour over time and gives evidence-based suggestions. It never \
clears caches, kills processes or changes system settings.\n\nExit codes: 0 success, 1 runtime \
error, 2 usage error.",
    propagate_version = true
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
    /// Use this configuration file instead of the default location.
    #[arg(long, global = true, value_name = "PATH")]
    config: Option<PathBuf>,
    /// Disable coloured output (the NO_COLOR environment variable is honoured too).
    #[arg(long, global = true)]
    no_color: bool,
    /// Log more details to stderr (-v info, -vv debug).
    #[arg(short, long, global = true, action = clap::ArgAction::Count)]
    verbose: u8,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// One-shot system memory status, pressure and top processes.
    Status(JsonArgs),
    /// Sample continuously; `--json` emits NDJSON (one object per line).
    Monitor(MonitorArgs),
    /// Observe briefly and print the full analysis.
    Analyze(AnalyzeArgs),
    /// Read-only recommendations. Nothing is changed (`--preview` is implied).
    Optimize(OptimizeArgs),
    /// Look for suspected sustained memory growth.
    Leaks(LeaksArgs),
    /// List processes.
    Processes(ProcessesArgs),
    /// Show every available metric of one process.
    Inspect(InspectArgs),
    /// Measure a running process (--pid) or a command you launch (after --).
    Benchmark(BenchmarkArgs),
    /// Compare two benchmark reports or two gaming captures.
    Compare(CompareArgs),
    /// Write a report file (json, csv or md).
    Report(ReportArgs),
    /// Inspect, export or delete the local history database.
    History {
        #[command(subcommand)]
        cmd: HistoryCmd,
    },
    /// Gaming Mode: background suggestions and before/after captures.
    Gaming {
        #[command(subcommand)]
        cmd: GamingCmd,
    },
    /// Show or initialise the configuration file.
    Config {
        #[command(subcommand)]
        cmd: ConfigCmd,
    },
    /// Interactive terminal UI.
    Tui(TuiArgs),
    /// Explain platform capabilities, permissions and AnyRAM's own cost.
    Doctor(JsonArgs),
}

#[derive(Debug, Args)]
pub struct JsonArgs {
    /// Print one JSON object instead of text.
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct MonitorArgs {
    /// Sampling interval (1s–60s). Defaults to the configured interval (2s).
    #[arg(long, value_parser = parse_interval_arg)]
    pub interval: Option<Duration>,
    /// Emit NDJSON: one JSON object per sample.
    #[arg(long)]
    pub json: bool,
    /// Stop after this many samples (default: run until Ctrl+C).
    #[arg(long)]
    pub count: Option<u64>,
    /// Include the top N processes in each sample.
    #[arg(long, value_name = "N")]
    pub processes: Option<usize>,
    /// Persist samples to the local history database.
    #[arg(long)]
    pub record: bool,
}

#[derive(Debug, Args)]
pub struct AnalyzeArgs {
    /// How long to observe before analysing.
    #[arg(long, default_value = "10s", value_parser = parse_duration_arg)]
    pub duration: Duration,
    #[arg(long, value_parser = parse_interval_arg)]
    pub interval: Option<Duration>,
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct OptimizeArgs {
    /// Explicit dry run. Optimize is always read-only; this flag is accepted for clarity.
    #[arg(long)]
    pub preview: bool,
    /// How long to observe before recommending.
    #[arg(long, default_value = "6s", value_parser = parse_duration_arg)]
    pub duration: Duration,
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct LeaksArgs {
    /// Observation time. Detection needs long observation; 10m or more is recommended.
    #[arg(long, default_value = "10m", value_parser = parse_duration_arg)]
    pub duration: Duration,
    #[arg(long, value_parser = parse_interval_arg)]
    pub interval: Option<Duration>,
    /// Analyse stored history instead of observing live (needs `monitor --record` or the desktop app).
    #[arg(long)]
    pub from_history: bool,
    /// Override the minimum growth threshold (e.g. 16MiB).
    #[arg(long, value_parser = parse_size_arg)]
    pub min_growth: Option<u64>,
    /// Also list processes without suspected growth.
    #[arg(long)]
    pub all: bool,
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum SortKey {
    Memory,
    Private,
    Cpu,
    Pid,
    Name,
}

#[derive(Debug, Args)]
pub struct ProcessesArgs {
    #[arg(long, value_enum, default_value_t = SortKey::Memory)]
    pub sort: SortKey,
    /// Maximum rows (0 = all).
    #[arg(long, default_value_t = 20)]
    pub limit: usize,
    /// Only processes whose name contains this text (case-insensitive).
    #[arg(long)]
    pub filter: Option<String>,
    /// Only processes of the current user.
    #[arg(long)]
    pub mine: bool,
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct InspectArgs {
    #[arg(long)]
    pub pid: u32,
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Clone, Copy, ValueEnum, PartialEq, Eq)]
pub enum BenchFormat {
    Json,
    Csv,
}

#[derive(Debug, Args)]
pub struct BenchmarkArgs {
    /// Attach to an existing process.
    #[arg(long, conflicts_with = "command")]
    pub pid: Option<u32>,
    /// How long to measure.
    #[arg(long, default_value = "60s", value_parser = parse_duration_arg)]
    pub duration: Duration,
    /// Sampling interval (100ms–60s).
    #[arg(long, default_value = "1s", value_parser = parse_bench_interval_arg)]
    pub interval: Duration,
    /// Write the report here.
    #[arg(long, short)]
    pub output: Option<PathBuf>,
    #[arg(long, value_enum, default_value_t = BenchFormat::Json)]
    pub format: BenchFormat,
    /// When the duration elapses, terminate the command AnyRAM launched.
    /// Without it, AnyRAM only stops measuring and leaves it running.
    #[arg(long)]
    pub kill_on_timeout: bool,
    /// Print the report summary as JSON on stdout.
    #[arg(long)]
    pub json: bool,
    /// Program and arguments to launch (executed directly, not via a shell).
    #[arg(last = true, value_name = "COMMAND")]
    pub command: Vec<String>,
}

#[derive(Debug, Args)]
pub struct CompareArgs {
    pub a: PathBuf,
    pub b: PathBuf,
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Clone, Copy, ValueEnum, PartialEq, Eq)]
pub enum ReportFormat {
    Json,
    Csv,
    Md,
}

#[derive(Debug, Args)]
pub struct ReportArgs {
    #[arg(long, value_enum, default_value_t = ReportFormat::Json)]
    pub format: ReportFormat,
    #[arg(long, short)]
    pub output: PathBuf,
    #[arg(long, default_value = "10s", value_parser = parse_duration_arg)]
    pub duration: Duration,
}

#[derive(Debug, Clone, Copy, ValueEnum, PartialEq, Eq)]
pub enum ExportFormat {
    Json,
    Csv,
}

#[derive(Debug, Subcommand)]
pub enum HistoryCmd {
    /// Show database location, size and row counts.
    Stats(JsonArgs),
    /// Export history (contains process names: share with care).
    Export {
        #[arg(long, value_enum, default_value_t = ExportFormat::Json)]
        format: ExportFormat,
        /// Output file (CSV writes <name>-system.csv and <name>-processes.csv).
        #[arg(long, short)]
        output: PathBuf,
    },
    /// Delete all stored history. Requires --yes.
    Delete {
        #[arg(long)]
        yes: bool,
    },
    /// Apply retention and quota now.
    Prune,
}

#[derive(Debug, Subcommand)]
pub enum GamingCmd {
    /// Current memory state and background applications you could close yourself.
    Check {
        /// Process name(s) of the game/workload to exclude from suggestions.
        #[arg(long)]
        workload: Vec<String>,
        #[arg(long)]
        json: bool,
    },
    /// Record a before/after capture over an observation window.
    Capture {
        #[arg(long)]
        label: String,
        #[arg(long)]
        workload: Vec<String>,
        #[arg(long, default_value = "30s", value_parser = parse_duration_arg)]
        duration: Duration,
        #[arg(long, short)]
        output: PathBuf,
    },
}

#[derive(Debug, Subcommand)]
pub enum ConfigCmd {
    /// Print the configuration file path.
    Path,
    /// Print the effective configuration as JSON.
    Show,
    /// Write a default configuration file (fails if one exists).
    Init,
}

#[derive(Debug, Args)]
pub struct TuiArgs {
    #[arg(long, value_parser = parse_interval_arg)]
    pub interval: Option<Duration>,
}

fn init_logging(verbose: u8) {
    let default = match verbose {
        0 => "warn",
        1 => "info",
        _ => "debug",
    };
    let filter = tracing_subscriber::EnvFilter::try_from_env("ANYRAM_LOG")
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new(default));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .with_ansi(false)
        .try_init();
}

#[cfg(unix)]
fn reset_sigpipe() {
    // Behave like standard Unix tools when piped into `head`: exit quietly
    // on a closed pipe instead of panicking on write.
    // SAFETY: setting the default disposition for SIGPIPE has no
    // memory-safety preconditions.
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
    }
}

#[cfg(not(unix))]
fn reset_sigpipe() {}

fn main() -> ExitCode {
    reset_sigpipe();
    let cli = match Cli::try_parse() {
        Ok(c) => c,
        Err(e) => {
            let code = if e.use_stderr() { 2 } else { 0 };
            let _ = e.print();
            return ExitCode::from(code);
        }
    };
    init_logging(cli.verbose);
    runtime::install_ctrlc();
    let style = output::Style::detect(cli.no_color);
    match commands::run(cli.command, cli.config, style) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("anyram: error: {e}");
            ExitCode::from(e.exit_code())
        }
    }
}

impl From<clap::Error> for CliError {
    fn from(e: clap::Error) -> Self {
        CliError::Usage(e.to_string())
    }
}
