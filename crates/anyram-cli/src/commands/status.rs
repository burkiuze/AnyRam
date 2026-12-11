use super::render;
use crate::JsonArgs;
use crate::output::{Style, envelope, print_json};
use crate::runtime::{CliResult, Ctx, quick_samples};
use anyram_analysis::Analyzer;

pub fn run(ctx: &Ctx, args: &JsonArgs, style: Style) -> CliResult {
    let mut source = anyram_platform::default_source();
    let platform = source.platform();
    let (a, b) = quick_samples(source.as_mut(), true);
    let mut analyzer = Analyzer::new(&ctx.config, &platform);
    analyzer.ingest(a);
    analyzer.ingest(b);
    let snap = analyzer
        .latest_snapshot()
        .cloned()
        .ok_or_else(|| crate::runtime::CliError::Runtime("no sample collected".into()))?;
    let pressure = analyzer.pressure().cloned();
    let top = analyzer.top_processes(5);
    let notes = vec![
        "Based on two samples 0.5 s apart; use `anyram monitor` or `anyram analyze` for trends.",
        "Process RSS includes shared pages; do not sum it to get system usage.",
    ];
    if args.json {
        print_json(&envelope(
            "status",
            serde_json::json!({
                "platform": platform,
                "snapshot": snap,
                "pressure": pressure,
                "top_processes": top,
                "self_usage": analyzer.self_usage(),
                "notes": notes,
            }),
        ))?;
        return Ok(());
    }
    let mut out = render::header(&platform, style);
    out.push('\n');
    out.push_str(&render::snapshot(&snap, style));
    if let Some(p) = &pressure {
        out.push_str(&render::pressure(p, style));
    }
    out.push('\n');
    out.push_str(&style.bold("Top processes by resident memory"));
    out.push_str(&style.dim("  (RSS includes shared pages; do not sum)\n"));
    let list: Vec<&anyram_core::ProcessSample> = top.iter().map(|v| &v.sample).collect();
    out.push_str(&render::process_table(&list, None));
    out.push('\n');
    out.push_str(&render::self_usage(analyzer.self_usage(), style));
    print!("{out}");
    Ok(())
}
