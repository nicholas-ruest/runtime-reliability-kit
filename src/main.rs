use std::process::ExitCode;

fn main() -> ExitCode {
    let command = clap::Command::new("runtime-reliability-kit")
        .version(env!("CARGO_PKG_VERSION"))
        .about("Runtime Reliability Kit: 9 tools, one Rust executable")
        .subcommand_required(true)
        .arg_required_else_help(true);
    let command = command.subcommand(cordon_budget::cli::command().name("cordon-budget"));
    let command = command.subcommand(fallback_lint::cli::command().name("fallback-lint"));
    let command = command.subcommand(epoch_envelope::cli::command().name("epoch-envelope"));
    let command = command.subcommand(lease_lint::cli::command().name("lease-lint"));
    let command = command.subcommand(lease_sentry::cli::command().name("lease-sentry"));
    let command = command.subcommand(quiescence_proof::cli::command().name("quiescence-proof"));
    let command = command.subcommand(rearm_audit::cli::command().name("rearm-audit"));
    let command = command.subcommand(effect_pair::cli::command().name("effect-pair"));
    let command = command.subcommand(monitor_seal::cli::command().name("monitor-seal"));
    let matches = command.get_matches();
    match matches.subcommand() {
        Some(("cordon-budget", args)) => cordon_budget::cli::run_matches(args),
        Some(("fallback-lint", args)) => fallback_lint::cli::run_matches(args),
        Some(("epoch-envelope", args)) => epoch_envelope::cli::run_matches(args),
        Some(("lease-lint", args)) => lease_lint::cli::run_matches(args),
        Some(("lease-sentry", args)) => lease_sentry::cli::run_matches(args),
        Some(("quiescence-proof", args)) => quiescence_proof::cli::run_matches(args),
        Some(("rearm-audit", args)) => rearm_audit::cli::run_matches(args),
        Some(("effect-pair", args)) => effect_pair::cli::run_matches(args),
        Some(("monitor-seal", args)) => monitor_seal::cli::run_matches(args),
        _ => ExitCode::from(2),
    }
}
