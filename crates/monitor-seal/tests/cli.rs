use std::path::PathBuf;
use std::process::Command;

fn project_file(path: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(path)
}

fn command() -> Command {
    Command::new(env!("CARGO_BIN_EXE_monitor-seal"))
}

#[test]
fn healthy_trace_exits_zero() {
    let output = command()
        .args([
            "--contract",
            project_file("examples/contract.toml")
                .to_str()
                .expect("UTF-8 path"),
            "--events",
            project_file("examples/healthy.jsonl")
                .to_str()
                .expect("UTF-8 path"),
        ])
        .output()
        .expect("run monitor-seal");
    assert!(output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).contains("monitor-seal: ALLOW"));
}

#[test]
fn compromised_trace_exits_two() {
    let output = command()
        .args([
            "--contract",
            project_file("examples/contract.toml")
                .to_str()
                .expect("UTF-8 path"),
            "--events",
            project_file("examples/compromised.jsonl")
                .to_str()
                .expect("UTF-8 path"),
            "--format",
            "json",
        ])
        .output()
        .expect("run monitor-seal");
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stdout).contains("\"verdict\": \"block\""));
}

#[test]
fn malformed_input_exits_one() {
    let output = command()
        .args([
            "--contract",
            project_file("examples/contract.toml")
                .to_str()
                .expect("UTF-8 path"),
            "--events",
            project_file("examples/contract.toml")
                .to_str()
                .expect("UTF-8 path"),
        ])
        .output()
        .expect("run monitor-seal");
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("invalid JSON event on line 1"));
}
