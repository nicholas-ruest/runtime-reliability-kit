use crate::{audit, Policy};
use anyhow::{bail, Context, Result};
use clap::{Parser, ValueEnum};
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

#[derive(Debug, Parser)]
#[command(version, about)]
struct Cli {
    /// Strict TOML policy file.
    #[arg(long)]
    policy: PathBuf,

    /// JSONL trace path, or - to read from stdin.
    #[arg(long)]
    events: PathBuf,

    /// Report encoding.
    #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
    format: OutputFormat,

    /// Write the report to a file instead of stdout.
    #[arg(long)]
    output: Option<PathBuf>,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum OutputFormat {
    Text,
    Json,
}

fn run_cli(cli: Cli) -> ExitCode {
    match run(cli) {
        Ok(valid) => {
            if valid {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(2)
            }
        }
        Err(error) => {
            eprintln!("lease-sentry: error: {error:#}");
            ExitCode::from(1)
        }
    }
}

fn run(cli: Cli) -> Result<bool> {
    let policy_text = fs::read_to_string(&cli.policy)
        .with_context(|| format!("failed to read policy {}", cli.policy.display()))?;
    let policy: Policy = toml::from_str(&policy_text)
        .with_context(|| format!("invalid policy {}", cli.policy.display()))?;
    let events_text = read_input(&cli.events)?;
    let report = audit(&policy, &events_text).map_err(anyhow::Error::msg)?;
    let rendered = match cli.format {
        OutputFormat::Text => report.to_text(),
        OutputFormat::Json => serde_json::to_string_pretty(&report)? + "\n",
    };
    if let Some(path) = cli.output {
        fs::write(&path, rendered)
            .with_context(|| format!("failed to write report {}", path.display()))?;
    } else {
        print!("{rendered}");
    }
    Ok(report.valid)
}

fn read_input(path: &Path) -> Result<String> {
    if path == Path::new("-") {
        let mut input = String::new();
        io::stdin()
            .read_to_string(&mut input)
            .context("failed to read events from stdin")?;
        if input.is_empty() {
            bail!("stdin contained no event data");
        }
        Ok(input)
    } else {
        fs::read_to_string(path)
            .with_context(|| format!("failed to read events {}", path.display()))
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
