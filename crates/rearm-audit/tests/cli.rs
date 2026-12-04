use assert_cmd::Command;
use predicates::prelude::*;

#[test]
fn valid_trace_exits_zero() {
    Command::new(env!("CARGO_BIN_EXE_rearm-audit"))
        .args(["examples/workflow.toml", "examples/rearmed.jsonl"])
        .assert()
        .success()
        .stdout(predicate::str::starts_with("PASS rearm audit"));
}

#[test]
fn stale_trace_exits_two_with_stable_rule() {
    Command::new(env!("CARGO_BIN_EXE_rearm-audit"))
        .args(["examples/workflow.toml", "examples/stale.jsonl"])
        .assert()
        .code(2)
        .stdout(predicate::str::contains("R014_STALE_STAGE_AT_END"));
}

#[test]
fn json_report_can_be_written() {
    let temporary = tempfile::tempdir().unwrap();
    let report = temporary.path().join("report.json");
    Command::new(env!("CARGO_BIN_EXE_rearm-audit"))
        .args([
            "examples/workflow.toml",
            "examples/rearmed.jsonl",
            "--format",
            "json",
            "--report",
            report.to_str().unwrap(),
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"passed\": true"));
    let saved = std::fs::read_to_string(report).unwrap();
    assert!(saved.contains("\"replayed_effects\": 1"));
}
