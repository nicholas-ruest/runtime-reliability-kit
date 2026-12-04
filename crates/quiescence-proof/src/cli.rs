use crate::{Policy, Verdict, audit, parse_jsonl};
use anyhow::{Context, Result};
use clap::{Parser, ValueEnum};
use std::fs;
use std::io::{self, Read};
use std::path::PathBuf;
use std::process::ExitCode;

#[derive(Debug, Parser)]
#[command(
    version,
    about = "Audit async stream traces for cleanup-complete terminal receipts"
)]
struct Cli {
    /// JSONL trace path, or - for standard input.
    #[arg(long, short = 't')]
    trace: String,

    /// Strict TOML policy. Defaults to the built-in fail-closed policy.
    #[arg(long, short = 'p')]
    policy: Option<PathBuf>,

    /// Output format.
    #[arg(long, short = 'f', value_enum, default_value_t = OutputFormat::Text)]
    format: OutputFormat,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum OutputFormat {
    Text,
    Json,
}

fn run_cli(cli: Cli) -> ExitCode {
    match run(cli) {
        Ok(verdict) => match verdict {
            Verdict::Pass => ExitCode::SUCCESS,
            Verdict::Fail => ExitCode::from(2),
        },
        Err(error) => {
            eprintln!("error: {error:#}");
            ExitCode::from(1)
        }
    }
}

fn run(cli: Cli) -> Result<Verdict> {
    let trace = read_trace(&cli.trace)?;
    let events = parse_jsonl(&trace)?;
    let policy = match cli.policy {
        Some(path) => {
            let input = fs::read_to_string(&path)
                .with_context(|| format!("failed to read policy {}", path.display()))?;
            Policy::from_toml(&input)?
        }
        None => Policy::default(),
    };
    let report = audit(&events, trace.as_bytes(), &policy);
    match cli.format {
        OutputFormat::Json => println!("{}", serde_json::to_string_pretty(&report)?),
        OutputFormat::Text => print_text(&report),
    }
    Ok(report.verdict)
}

fn read_trace(path: &str) -> Result<String> {
    if path == "-" {
        let mut input = String::new();
        io::stdin()
            .read_to_string(&mut input)
            .context("failed to read trace from standard input")?;
        Ok(input)
    } else {
        fs::read_to_string(path).with_context(|| format!("failed to read trace {path}"))
    }
}

fn print_text(report: &crate::Report) {
    println!(
        "{} events={} streams={} findings={} sha256={}",
        match report.verdict {
            Verdict::Pass => "PASS",
            Verdict::Fail => "FAIL",
        },
        report.events,
        report.streams,
        report.findings.len(),
        report.trace_sha256
    );
    for finding in &report.findings {
        let sequence = finding
            .seq
            .map_or_else(|| "end".to_owned(), |seq| seq.to_string());
        println!(
            "{} stream={} seq={}: {}",
            finding.code, finding.stream, sequence, finding.message
        );
    }
}

/// Argument schema used by the kit and standalone binary.
#[must_use]
pub fn command() -> clap::Command {
    <Cli as clap::CommandFactory>::command()
}

/// Execute arguments validated against this tool's schema.
pub fn run_matches(matches: &clap::ArgMatches) -> std::process::ExitCode {
    match <Cli as clap::FromArgMatches>::from_arg_matches(matches) {
        Ok(cli) => std::process::Termination::report(run_cli(cli)),
        Err(error) => {
            let _ = error.print();
            std::process::ExitCode::from(2)
        }
    }
}

/// Run the original standalone command.
pub fn entry() -> std::process::ExitCode {
    run_matches(&command().get_matches())
}
