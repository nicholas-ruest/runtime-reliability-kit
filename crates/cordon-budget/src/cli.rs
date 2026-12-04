use std::fs::File;
use std::io::{self, BufReader};
use std::process::ExitCode;

use crate::{AuditConfig, Severity, Verdict, audit, parse_jsonl};
use clap::{Parser, ValueEnum};

#[derive(Debug, Parser)]
#[command(version, about)]
struct Cli {
    /// JSONL event file, or - for standard input.
    #[arg(default_value = "-")]
    input: String,

    /// Owner whose simultaneous cordons are bounded.
    #[arg(long, default_value = "sentinel")]
    controller: String,

    /// Maximum simultaneous cordons owned by the controller.
    #[arg(long, default_value_t = 1)]
    max_standing: usize,

    /// Report encoding.
    #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
    format: OutputFormat,

    /// Return exit code 2 when warnings occur, even without violations.
    #[arg(long)]
    deny_warnings: bool,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum OutputFormat {
    Text,
    Json,
}

fn run_cli(cli: Cli) -> ExitCode {
    match run(cli) {
        Ok(code) => code,
        Err(error) => {
            eprintln!("cordon-budget: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run(cli: Cli) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let events = if cli.input == "-" {
        parse_jsonl(io::stdin().lock())?
    } else {
        parse_jsonl(BufReader::new(File::open(&cli.input)?))?
    };

    let report = audit(
        AuditConfig {
            controller: cli.controller,
            max_standing: cli.max_standing,
        },
        &events,
    )?;

    match cli.format {
        OutputFormat::Text => print!("{}", report.to_text()),
        OutputFormat::Json => println!("{}", serde_json::to_string_pretty(&report)?),
    }

    let has_warnings = report
        .findings
        .iter()
        .any(|finding| finding.severity == Severity::Warning);
    if report.verdict == Verdict::Fail || (cli.deny_warnings && has_warnings) {
        Ok(ExitCode::from(2))
    } else {
        Ok(ExitCode::SUCCESS)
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
