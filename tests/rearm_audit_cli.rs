use predicates::prelude::*;

#[test]
fn valid_trace_exits_zero() {
    kit_command()
        .args([
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/crates/rearm-audit/examples/workflow.toml"
            ),
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/crates/rearm-audit/examples/rearmed.jsonl"
            ),
        ])
        .assert()
        .success()
        .stdout(predicate::str::starts_with("PASS rearm audit"));
}

#[test]
fn stale_trace_exits_two_with_stable_rule() {
    kit_command()
        .args([
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/crates/rearm-audit/examples/workflow.toml"
            ),
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/crates/rearm-audit/examples/stale.jsonl"
            ),
        ])
        .assert()
        .code(2)
        .stdout(predicate::str::contains("R014_STALE_STAGE_AT_END"));
}

#[test]
fn json_report_can_be_written() {
    let temporary = tempfile::tempdir().unwrap();
    let report = temporary.path().join("report.json");
    kit_command()
        .args([
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/crates/rearm-audit/examples/workflow.toml"
            ),
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/crates/rearm-audit/examples/rearmed.jsonl"
            ),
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

fn kit_command() -> assert_cmd::Command {
    let mut command = assert_cmd::Command::new(env!("CARGO_BIN_EXE_runtime-reliability-kit"));
    command
        .arg("rearm-audit")
        .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/crates/rearm-audit"));
    command
}
