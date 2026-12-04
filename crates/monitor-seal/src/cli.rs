use crate::{audit, parse_contract, parse_events, render_text};
use clap::{Parser, ValueEnum};
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

#[derive(Debug, Parser)]
#[command(
    name = "monitor-seal",
    version,
    about = "Audit monitor-authority coverage before side effects"
)]
struct Cli {
    /// Strict TOML monitor-authority contract.
    #[arg(long)]
    contract: PathBuf,

    /// JSONL event trace, or - for standard input.
    #[arg(long)]
    events: String,

    /// Output format.
    #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
    format: OutputFormat,

    /// Also write the rendered report to this path.
    #[arg(long)]
    report: Option<PathBuf>,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum OutputFormat {
    Text,
    Json,
}

fn run_cli(cli: Cli) -> ExitCode {
    match run(cli) {
        Ok(blocked) => {
            if blocked {
                ExitCode::from(2)
            } else {
                ExitCode::SUCCESS
            }
        }
        Err(error) => {
            eprintln!("monitor-seal: error: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run(cli: Cli) -> Result<bool, Box<dyn std::error::Error>> {
    let contract_text = fs::read_to_string(&cli.contract)?;
    let events_text = read_events(&cli.events)?;
    let contract = parse_contract(&contract_text)?;
    let events = parse_events(&events_text)?;
    let report = audit(
        &contract,
        &events,
        contract_text.as_bytes(),
        events_text.as_bytes(),
    );
    let rendered = match cli.format {
        OutputFormat::Text => render_text(&report),
        OutputFormat::Json => format!("{}\n", serde_json::to_string_pretty(&report)?),
    };
    print!("{rendered}");
    if let Some(path) = cli.report {
        fs::write(path, rendered)?;
    }
    Ok(report.verdict == "block")
}

fn read_events(path: &str) -> io::Result<String> {
    if path == "-" {
        let mut input = String::new();
        io::stdin().read_to_string(&mut input)?;
        Ok(input)
    } else {
        fs::read_to_string(Path::new(path))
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
