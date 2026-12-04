use std::fs;

use predicates::prelude::*;
use tempfile::tempdir;

#[test]
fn compatible_trace_exits_zero() {
    kit_command()
        .args([
            "--baseline",
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/crates/effect-pair/examples/baseline.jsonl"
            ),
            "--candidate",
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/crates/effect-pair/examples/candidate-ok.jsonl"
            ),
            "--policy",
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/crates/effect-pair/examples/policy.toml"
            ),
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("verdict: compatible"));
}

#[test]
fn drift_exits_two_and_emits_json_findings() {
    kit_command()
        .args([
            "--baseline",
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/crates/effect-pair/examples/baseline.jsonl"
            ),
            "--candidate",
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/crates/effect-pair/examples/candidate-drift.jsonl"
            ),
            "--policy",
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/crates/effect-pair/examples/policy.toml"
            ),
            "--format",
            "json",
        ])
        .assert()
        .code(2)
        .stdout(predicate::str::contains("EP003_ALLOWED_INCREASE"))
        .stdout(predicate::str::contains("process_start"));
}

#[test]
fn malformed_trace_is_an_operational_error() {
    let directory = tempdir().unwrap();
    let trace = directory.path().join("broken.jsonl");
    fs::write(&trace, "{}\n").unwrap();
    kit_command()
        .args([
            "--baseline",
            trace.to_str().unwrap(),
            "--candidate",
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/crates/effect-pair/examples/candidate-ok.jsonl"
            ),
            "--policy",
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/crates/effect-pair/examples/policy.toml"
            ),
        ])
        .assert()
        .code(1)
        .stderr(predicate::str::contains("invalid baseline trace"));
}

#[test]
fn report_can_be_written_to_a_file() {
    let directory = tempdir().unwrap();
    let output = directory.path().join("report.json");
    kit_command()
        .args([
            "--baseline",
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/crates/effect-pair/examples/baseline.jsonl"
            ),
            "--candidate",
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/crates/effect-pair/examples/candidate-ok.jsonl"
            ),
            "--policy",
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/crates/effect-pair/examples/policy.toml"
            ),
            "--format",
            "json",
            "--output",
            output.to_str().unwrap(),
        ])
        .assert()
        .success()
        .stdout(predicate::str::is_empty());
    let report: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(output).unwrap()).unwrap();
    assert_eq!(report["verdict"], "compatible");
}

fn kit_command() -> assert_cmd::Command {
    let mut command = assert_cmd::Command::new(env!("CARGO_BIN_EXE_runtime-reliability-kit"));
    command
        .arg("effect-pair")
        .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/crates/effect-pair"));
    command
}
