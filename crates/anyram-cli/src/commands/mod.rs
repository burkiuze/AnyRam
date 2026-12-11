//! Command implementations.

mod benchmark;
mod doctor;
mod gaming;
mod history;
mod leaks;
mod monitor;
mod processes;
pub mod render;
mod report;
mod status;

use crate::output::Style;
use crate::runtime::{CliResult, load_ctx};
use crate::{Command, ConfigCmd};
use std::path::PathBuf;

pub fn run(cmd: Command, config: Option<PathBuf>, style: Style) -> CliResult {
    let ctx = load_ctx(config)?;
    match cmd {
        Command::Status(a) => status::run(&ctx, &a, style),
        Command::Monitor(a) => monitor::run(&ctx, &a, style),
        Command::Analyze(a) => report::analyze(&ctx, &a, style),
        Command::Optimize(a) => report::optimize(&ctx, &a, style),
        Command::Leaks(a) => leaks::run(&ctx, &a, style),
        Command::Processes(a) => processes::list(&ctx, &a, style),
        Command::Inspect(a) => processes::inspect(&ctx, &a, style),
        Command::Benchmark(a) => benchmark::run(&ctx, &a, style),
        Command::Compare(a) => benchmark::compare(&a, style),
        Command::Report(a) => report::write(&ctx, &a),
        Command::History { cmd } => history::run(&ctx, cmd, style),
        Command::Gaming { cmd } => gaming::run(&ctx, cmd, style),
        Command::Config { cmd } => config_cmd(&ctx, cmd),
        Command::Tui(a) => crate::tui::run(&ctx, a.interval),
        Command::Doctor(a) => doctor::run(&ctx, &a, style),
    }
}

fn config_cmd(ctx: &crate::runtime::Ctx, cmd: ConfigCmd) -> CliResult {
    use crate::runtime::CliError;
    match cmd {
        ConfigCmd::Path => {
            match &ctx.config_path {
                Some(p) => println!("{}", p.display()),
                None => {
                    return Err(CliError::Runtime(
                        "no configuration directory for this user".into(),
                    ));
                }
            }
            Ok(())
        }
        ConfigCmd::Show => Ok(crate::output::print_json(&ctx.config)?),
        ConfigCmd::Init => {
            let p = ctx.config_path.clone().ok_or_else(|| {
                CliError::Runtime("no configuration directory for this user".into())
            })?;
            if p.exists() {
                return Err(CliError::Usage(format!("{} already exists", p.display())));
            }
            anyram_core::config::Config::default().save(&p)?;
            println!("wrote {}", p.display());
            Ok(())
        }
    }
}
