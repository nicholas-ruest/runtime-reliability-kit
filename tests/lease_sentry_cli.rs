use predicates::prelude::*;
use std::fs;
use tempfile::TempDir;

fn fixture(events: &str) -> (TempDir, std::path::PathBuf, std::path::PathBuf) {
    let temp = TempDir::new().expect("temp dir");
    let policy = temp.path().join("policy.toml");
    let trace = temp.path().join("events.jsonl");
    fs::write(&policy, "max_lease_ms = 10000\n").expect("write policy");
    fs::write(&trace, events).expect("write trace");
    (temp, policy, trace)
}

#[test]
fn valid_trace_exits_zero() {
    let (_temp, policy, trace) = fixture(concat!(
        r#"{"kind":"grant","at":"2026-01-01T00:00:00Z","resource":"queue","holder":"worker-a","token":1,"lease_until":"2026-01-01T00:00:05Z"}"#,
        "\n",
        r#"{"kind":"use","at":"2026-01-01T00:00:01Z","resource":"queue","holder":"worker-a","token":1}"#,
        "\n"
    ));
    kit_command()
        .args([
            "--policy",
            policy.to_str().unwrap(),
            "--events",
            trace.to_str().unwrap(),
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("lease-sentry: PASS"));
}

#[test]
fn invalid_trace_exits_two_with_json() {
    let (_temp, policy, trace) = fixture(concat!(
        r#"{"kind":"grant","at":"2026-01-01T00:00:00Z","resource":"queue","holder":"worker-a","token":1,"lease_until":"2026-01-01T00:00:01Z"}"#,
        "\n",
        r#"{"kind":"use","at":"2026-01-01T00:00:02Z","resource":"queue","holder":"worker-a","token":1}"#,
        "\n"
    ));
    kit_command()
        .args([
            "--policy",
            policy.to_str().unwrap(),
            "--events",
            trace.to_str().unwrap(),
            "--format",
            "json",
        ])
        .assert()
        .code(2)
        .stdout(predicate::str::contains(r#""code": "use_after_expiry""#));
}

#[test]
fn malformed_input_exits_one() {
    let (_temp, policy, trace) = fixture("not json\n");
    kit_command()
        .args([
            "--policy",
            policy.to_str().unwrap(),
            "--events",
            trace.to_str().unwrap(),
        ])
        .assert()
        .code(1)
        .stderr(predicate::str::contains("invalid event at line 1"));
}

fn kit_command() -> assert_cmd::Command {
    let mut command = assert_cmd::Command::new(env!("CARGO_BIN_EXE_runtime-reliability-kit"));
    command
        .arg("lease-sentry")
        .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/crates/lease-sentry"));
    command
}
