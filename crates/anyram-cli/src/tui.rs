//! Ratatui terminal UI. Uses the same sampler and analyzer as every other
//! command; one sampler thread, bounded history.

use crate::runtime::{CliError, CliResult, Ctx, interrupted};
use anyram_analysis::Analyzer;
use anyram_analysis::history::Trend;
use anyram_core::sampler::{Sampler, SamplerConfig};
use anyram_core::units::{format_bytes, format_opt_bytes, ratio};
use anyram_core::{PressureLevel, ProcessSample};
use ratatui::crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Cell, Gauge, Paragraph, Row, Sparkline, Table, TableState};
use ratatui::{DefaultTerminal, Frame};
use std::io::IsTerminal;
use std::time::Duration;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Sort {
    Memory,
    Cpu,
    Pid,
    Name,
}

struct App {
    analyzer: Analyzer,
    sort: Sort,
    table: TableState,
    paused: bool,
    interval: Duration,
}

const MINT: Color = Color::Rgb(0x6f, 0xcf, 0x97);

fn level_style(l: PressureLevel) -> (Style, &'static str) {
    match l {
        PressureLevel::Unknown => (Style::default().fg(Color::Gray), "? Unknown"),
        PressureLevel::Normal => (Style::default().fg(MINT), "● Normal"),
        PressureLevel::Elevated => (Style::default().fg(Color::Yellow), "▲ Elevated"),
        PressureLevel::High => (Style::default().fg(Color::LightRed), "▲▲ High"),
        PressureLevel::Critical => (
            Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
            "■ Critical",
        ),
    }
}

impl App {
    fn sorted(&self) -> Vec<ProcessSample> {
        let mut v: Vec<ProcessSample> = self
            .analyzer
            .latest_processes()
            .map(<[_]>::to_vec)
            .unwrap_or_default();
        match self.sort {
            Sort::Memory => v.sort_by_key(|p| std::cmp::Reverse(p.rss_bytes.unwrap_or(0))),
            Sort::Cpu => v.sort_by(|a, b| {
                b.cpu_percent
                    .unwrap_or(-1.0)
                    .total_cmp(&a.cpu_percent.unwrap_or(-1.0))
            }),
            Sort::Pid => v.sort_by_key(ProcessSample::pid),
            Sort::Name => v.sort_by_key(|p| p.name.to_lowercase()),
        }
        v
    }

    fn draw(&mut self, f: &mut Frame<'_>) {
        let [head, gauges, spark, procs, detail, foot] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Length(5),
            Constraint::Length(5),
            Constraint::Min(5),
            Constraint::Length(2),
            Constraint::Length(1),
        ])
        .areas(f.area());

        let platform = self.analyzer.platform().adapter.clone();
        let snap = self.analyzer.latest_snapshot().cloned();
        let updated = snap
            .as_ref()
            .map_or("waiting for first sample".into(), |s| {
                format!("last update {}", &s.timestamp.to_rfc3339()[11..19])
            });
        let state = if self.paused { "paused" } else { "sampling" };
        f.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled(
                    " AnyRAM ",
                    Style::default()
                        .fg(Color::Black)
                        .bg(MINT)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::raw(format!(
                    " {platform} · {state} every {:?} · {updated} (UTC)",
                    self.interval
                )),
            ])),
            head,
        );

        let [mem_area, side] =
            Layout::horizontal([Constraint::Percentage(60), Constraint::Percentage(40)])
                .areas(gauges);
        if let Some(s) = &snap {
            let total = s.total_bytes.value();
            let used = s.used_estimate_bytes.value();
            let r = match (used, total) {
                (Some(u), Some(t)) => ratio(u, t).unwrap_or(0.0),
                _ => 0.0,
            };
            let label = match (used, total) {
                (Some(u), Some(t)) => format!(
                    "used (est.) {} of {} · {:.1}%",
                    format_bytes(u),
                    format_bytes(t),
                    r * 100.0
                ),
                _ => "used estimate unavailable".into(),
            };
            let block = Block::default().borders(Borders::ALL).title(" Memory ");
            let inner = block.inner(mem_area);
            f.render_widget(block, mem_area);
            let [g, l1, l2] = Layout::vertical([
                Constraint::Length(1),
                Constraint::Length(1),
                Constraint::Length(1),
            ])
            .areas(inner);
            f.render_widget(
                Gauge::default()
                    .gauge_style(Style::default().fg(MINT))
                    .ratio(r)
                    .label(label),
                g,
            );
            f.render_widget(
                Paragraph::new(format!(
                    "available {} · free {}",
                    format_opt_bytes(s.available_bytes.value()),
                    format_opt_bytes(s.free_bytes.value())
                )),
                l1,
            );
            f.render_widget(
                Paragraph::new(Line::from(vec![
                    Span::raw(format!(
                        "cache {} ",
                        format_opt_bytes(s.cache_bytes.value())
                    )),
                    Span::styled(
                        "(reclaimable, overlaps available)",
                        Style::default().fg(Color::Gray),
                    ),
                ])),
                l2,
            );

            let (ps, pl) = level_style(
                self.analyzer
                    .pressure()
                    .map_or(PressureLevel::Unknown, |p| p.level),
            );
            let swap = match (s.swap_used_bytes.value(), s.swap_total_bytes.value()) {
                (Some(u), Some(t)) => format!("swap {} of {}", format_bytes(u), format_bytes(t)),
                _ => "swap n/a".into(),
            };
            let commit = match (s.commit_used_bytes.value(), s.commit_limit_bytes.value()) {
                (Some(u), Some(l)) => format!("commit {} of {}", format_bytes(u), format_bytes(l)),
                _ => "commit n/a".into(),
            };
            let me = self.analyzer.self_usage().map_or("".into(), |u| {
                format!(
                    "AnyRAM {} · {}% CPU",
                    format_opt_bytes(u.rss_bytes),
                    crate::output::opt_pct(u.cpu_percent)
                )
            });
            f.render_widget(
                Paragraph::new(vec![
                    Line::from(vec![Span::raw("pressure "), Span::styled(pl, ps)]),
                    Line::from(swap),
                    Line::from(commit),
                ])
                .block(
                    Block::default()
                        .borders(Borders::ALL)
                        .title(format!(" Status · {me} ")),
                ),
                side,
            );
        } else {
            f.render_widget(
                Paragraph::new("collecting…").block(Block::default().borders(Borders::ALL)),
                gauges,
            );
        }

        let width = spark.width.saturating_sub(2) as usize;
        let hist: Vec<u64> = self
            .analyzer
            .system_history()
            .iter()
            .filter_map(|p| p.used_estimate)
            .collect();
        let tail = &hist[hist.len().saturating_sub(width)..];
        let max = snap
            .as_ref()
            .and_then(|s| s.total_bytes.value())
            .unwrap_or(1);
        f.render_widget(
            Sparkline::default()
                .block(
                    Block::default()
                        .borders(Borders::ALL)
                        .title(" Used memory (est.), scale 0 – total "),
                )
                .data(tail.iter().copied())
                .max(max)
                .style(Style::default().fg(MINT)),
            spark,
        );

        self.draw_table(f, procs);
        self.draw_detail(f, detail);
        f.render_widget(
            Paragraph::new(
                " q quit · ↑/↓ select · m memory · c cpu · p pid · n name · space pause ",
            )
            .style(Style::default().fg(Color::Gray)),
            foot,
        );
    }

    fn draw_table(&mut self, f: &mut Frame<'_>, area: Rect) {
        let list = self.sorted();
        let hdr = |s: &str, k: Sort| {
            let text = if self.sort == k {
                format!("{s} ▼")
            } else {
                s.to_string()
            };
            Cell::from(text).style(Style::default().add_modifier(Modifier::BOLD))
        };
        let rows: Vec<Row> = list
            .iter()
            .map(|p| {
                let trend = match self.analyzer.process_history().trend(&p.identity) {
                    Some(Trend::Rising) => "↑",
                    Some(Trend::Falling) => "↓",
                    Some(Trend::Stable) => "→",
                    None => "",
                };
                Row::new(vec![
                    Cell::from(p.pid().to_string()),
                    Cell::from(p.name.clone()),
                    Cell::from(format_opt_bytes(p.rss_bytes)),
                    Cell::from(format_opt_bytes(
                        p.private_commit_bytes.or(p.anon_rss_bytes),
                    )),
                    Cell::from(crate::output::opt_pct(p.cpu_percent)),
                    Cell::from(trend),
                ])
            })
            .collect();
        let table = Table::new(
            rows,
            [
                Constraint::Length(8),
                Constraint::Min(16),
                Constraint::Length(11),
                Constraint::Length(13),
                Constraint::Length(6),
                Constraint::Length(5),
            ],
        )
        .header(Row::new(vec![
            hdr("PID", Sort::Pid),
            hdr("NAME", Sort::Name),
            hdr("RSS", Sort::Memory),
            Cell::from("PRIVATE/ANON").style(Style::default().add_modifier(Modifier::BOLD)),
            hdr("CPU%", Sort::Cpu),
            Cell::from("TREND").style(Style::default().add_modifier(Modifier::BOLD)),
        ]))
        .block(Block::default().borders(Borders::ALL).title(format!(
            " Processes ({}) — RSS includes shared pages ",
            list.len()
        )))
        .row_highlight_style(
            Style::default()
                .bg(Color::Rgb(0x24, 0x27, 0x30))
                .add_modifier(Modifier::BOLD),
        )
        .highlight_symbol("› ");
        if self.table.selected().is_none() && !list.is_empty() {
            self.table.select(Some(0));
        }
        f.render_stateful_widget(table, area, &mut self.table);
    }

    fn draw_detail(&self, f: &mut Frame<'_>, area: Rect) {
        let list = self.sorted();
        let text = match self.table.selected().and_then(|i| list.get(i)) {
            Some(p) => format!(
                " PID {} · started {} · access {:?} · swap {} · virtual {} · status {}",
                p.pid(),
                p.identity
                    .start_time_ms
                    .map_or("unknown".into(), |t| anyram_core::time::UtcTime(t)
                        .to_rfc3339()),
                p.access,
                format_opt_bytes(p.swap_bytes),
                format_opt_bytes(p.virtual_bytes),
                p.status.as_deref().unwrap_or("n/a")
            ),
            None => String::new(),
        };
        let pressure = self
            .analyzer
            .pressure()
            .map_or(String::new(), |p| format!(" {}", p.explanation));
        f.render_widget(
            Paragraph::new(vec![Line::from(text), Line::from(pressure)]),
            area,
        );
    }

    fn select(&mut self, delta: i64) {
        let n = self.analyzer.latest_processes().map_or(0, <[_]>::len);
        if n == 0 {
            return;
        }
        let cur = self.table.selected().unwrap_or(0) as i64;
        let next = (cur + delta).clamp(0, n as i64 - 1);
        self.table.select(Some(usize::try_from(next).unwrap_or(0)));
    }
}

pub fn run(ctx: &Ctx, interval: Option<Duration>) -> CliResult {
    if !std::io::stdout().is_terminal() {
        return Err(CliError::Runtime(
            "`anyram tui` needs an interactive terminal".into(),
        ));
    }
    let interval = interval.unwrap_or(Duration::from_secs(u64::from(
        ctx.config.sampling.interval_secs,
    )));
    let source = anyram_platform::default_source();
    let platform = source.platform();
    let sampler = Sampler::spawn(
        source,
        SamplerConfig {
            interval,
            ..SamplerConfig::default()
        },
    )?;
    let mut app = App {
        analyzer: Analyzer::new(&ctx.config, &platform),
        sort: Sort::Memory,
        table: TableState::default(),
        paused: false,
        interval,
    };
    let mut terminal = ratatui::try_init()?;
    let result = event_loop(&mut terminal, &mut app, &sampler);
    ratatui::restore();
    sampler.stop();
    result
}

fn event_loop(terminal: &mut DefaultTerminal, app: &mut App, sampler: &Sampler) -> CliResult {
    let control = sampler.control();
    loop {
        for s in sampler.try_drain() {
            app.analyzer.ingest(s);
        }
        terminal.draw(|f| app.draw(f))?;
        if interrupted() {
            return Ok(());
        }
        if event::poll(Duration::from_millis(250))?
            && let Event::Key(k) = event::read()?
            && k.kind == KeyEventKind::Press
        {
            match k.code {
                KeyCode::Char('q') | KeyCode::Esc => return Ok(()),
                KeyCode::Char('c') if k.modifiers.contains(KeyModifiers::CONTROL) => return Ok(()),
                KeyCode::Char('m') => app.sort = Sort::Memory,
                KeyCode::Char('c') => app.sort = Sort::Cpu,
                KeyCode::Char('p') => app.sort = Sort::Pid,
                KeyCode::Char('n') => app.sort = Sort::Name,
                KeyCode::Char(' ') => {
                    app.paused = !app.paused;
                    control.set_paused(app.paused);
                }
                KeyCode::Down | KeyCode::Char('j') => app.select(1),
                KeyCode::Up | KeyCode::Char('k') => app.select(-1),
                KeyCode::PageDown => app.select(10),
                KeyCode::PageUp => app.select(-10),
                _ => {}
            }
        }
    }
}
