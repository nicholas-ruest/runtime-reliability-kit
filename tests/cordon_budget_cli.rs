use std::path::Path;
use std::process::Command;

fn fixture(name: &str) -> String {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/crates/cordon-budget"))
        .join("tests/fixtures")
        .join(name)
        .display()
        .to_string()
}

#[test]
fn clean_file_returns_successful_text_report() {
    let output = kit_command()
        .args([
            fixture("clean.jsonl"),
            "--max-standing".to_owned(),
            "1".to_owned(),
        ])
        .output()
        .unwrap();

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("verdict: Pass"));
    assert!(stdout.contains("final state: 1 controlled, 1 foreign"));
}

#[test]
fn violating_file_returns_two_and_json_report() {
    let output = kit_command()
        .args([
            fixture("violations.jsonl"),
            "--max-standing".to_owned(),
            "1".to_owned(),
            "--format".to_owned(),
            "json".to_owned(),
        ])
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(2));
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("\"verdict\": \"fail\""));
    assert!(stdout.contains("\"rule_id\": \"CB006\""));
    assert!(stdout.contains("\"rule_id\": \"CB008\""));
}

fn kit_command() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_runtime-reliability-kit"));
    command
        .arg("cordon-budget")
        .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/crates/cordon-budget"));
    command
}
