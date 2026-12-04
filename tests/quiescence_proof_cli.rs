use predicates::prelude::*;
use std::fs;

#[test]
fn valid_example_passes() {
    let mut command = kit_command();
    command
        .args([
            "--trace",
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/crates/quiescence-proof/examples/valid.jsonl"
            ),
        ])
        .assert()
        .success()
        .stdout(predicate::str::starts_with("PASS events=5 streams=1"));
}

#[test]
fn invalid_example_exits_two_with_stable_findings() {
    let mut command = kit_command();
    command
        .args([
            "--trace",
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/crates/quiescence-proof/examples/invalid.jsonl"
            ),
        ])
        .assert()
        .code(2)
        .stdout(predicate::str::contains("QSP004"))
        .stdout(predicate::str::contains("QSP008"));
}

#[test]
fn json_output_is_machine_readable() {
    let mut command = kit_command();
    let output = command
        .args([
            "--trace",
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/crates/quiescence-proof/examples/valid.jsonl"
            ),
            "--format",
            "json",
        ])
        .output()
        .expect("run binary");
    assert!(output.status.success());
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).expect("JSON report");
    assert_eq!(report["verdict"], "pass");
    assert_eq!(report["findings"], serde_json::json!([]));
}

#[test]
fn custom_policy_can_allow_detached_work() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let trace_path = directory.path().join("trace.jsonl");
    let policy_path = directory.path().join("policy.toml");
    fs::write(
        &trace_path,
        concat!(
            "{\"stream\":\"s1\",\"seq\":1,\"at_ms\":0,\"kind\":\"opened\",\"worker\":\"w1\"}\n",
            "{\"stream\":\"s1\",\"seq\":2,\"at_ms\":1,\"kind\":\"detached_spawn\"}\n",
            "{\"stream\":\"s1\",\"seq\":3,\"at_ms\":2,\"kind\":\"producer_finished\",\"outcome\":\"ok\"}\n",
            "{\"stream\":\"s1\",\"seq\":4,\"at_ms\":3,\"kind\":\"cleanup_ack\",\"outcome\":\"ok\"}\n",
            "{\"stream\":\"s1\",\"seq\":5,\"at_ms\":4,\"kind\":\"terminal_receipt\",\"outcome\":\"ok\"}\n"
        ),
    )
    .expect("write trace");
    fs::write(&policy_path, "forbid_detached_work = false\n").expect("write policy");

    let mut command = kit_command();
    command
        .args([
            "--trace",
            trace_path.to_str().expect("UTF-8 path"),
            "--policy",
            policy_path.to_str().expect("UTF-8 path"),
        ])
        .assert()
        .success();
}

fn kit_command() -> assert_cmd::Command {
    let mut command = assert_cmd::Command::new(env!("CARGO_BIN_EXE_runtime-reliability-kit"));
    command.arg("quiescence-proof").current_dir(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/crates/quiescence-proof"
    ));
    command
}
