use std::{fs, path::PathBuf, process::ExitCode};

use crate::{AuditError, audit};
use clap::{Parser, ValueEnum};

#[derive(Debug, Parser)]
#[command(author, version, about)]
struct Cli {
    /// TOML workflow definition.
    workflow: PathBuf,
    /// JSONL execution trace.
    trace: PathBuf,
    /// Report format.
    #[arg(long, value_enum, default_value_t = Format::Text)]
    format: Format,
    /// Also write the report to this path.
    #[arg(long)]
    report: Option<PathBuf>,
}

#[derive(Clone, Copy, Debug, ValueEnum)]
enum Format {
    Text,
    Json,
}

fn run(cli: Cli) -> Result<ExitCode, AuditError> {
    let workflow = fs::read(&cli.workflow)?;
    let trace = fs::read(&cli.trace)?;
    let report = audit(&workflow, &trace)?;
    let rendered = match cli.format {
        Format::Text => report.to_text(),
        Format::Json => serde_json::to_string_pretty(&report)?,
    };
    println!("{rendered}");
    if let Some(path) = cli.report {
        fs::write(path, format!("{rendered}\n"))?;
    }
    Ok(if report.passed {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(2)
    })
}

fn run_cli(cli: Cli) -> ExitCode {
    match run(cli) {
        Ok(code) => code,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::from(1)
        }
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
