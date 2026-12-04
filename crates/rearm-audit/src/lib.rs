use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    fmt::Write,
};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum AuditError {
    #[error("could not read or write a file: {0}")]
    Io(#[from] std::io::Error),
    #[error("workflow TOML is invalid: {0}")]
    Toml(#[from] toml::de::Error),
    #[error("JSON is invalid: {0}")]
    Json(#[from] serde_json::Error),
    #[error("trace line {line} is invalid: {source}")]
    TraceLine {
        line: usize,
        source: serde_json::Error,
    },
    #[error("workflow definition is invalid: {0}")]
    Workflow(String),
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
enum StageKind {
    Task,
    AllDone,
}

const fn default_kind() -> StageKind {
    StageKind::Task
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Workflow {
    version: u32,
    stages: Vec<Stage>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Stage {
    id: String,
    #[serde(default)]
    needs: Vec<String>,
    #[serde(default = "default_kind")]
    kind: StageKind,
    #[serde(default)]
    effectful: bool,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
enum EventKind {
    Reset,
    Started,
    Succeeded,
    Failed,
    Cancelled,
    Effect,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Event {
    seq: u64,
    stage: String,
    #[serde(rename = "event")]
    kind: EventKind,
    #[serde(default)]
    attempt: Option<u32>,
    #[serde(default)]
    operation: Option<String>,
    #[serde(default)]
    idempotency_key: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum Status {
    #[default]
    Idle,
    Running,
    Succeeded,
    Failed,
    Cancelled,
}

impl Status {
    const fn terminal(self) -> bool {
        matches!(self, Self::Succeeded | Self::Failed | Self::Cancelled)
    }

    const fn label(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Running => "running",
            Self::Succeeded => "succeeded",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
        }
    }
}

#[derive(Debug, Default)]
struct Runtime {
    status: Status,
    attempt: u32,
    invalidated_at: Option<u64>,
}

#[derive(Debug, Serialize, Eq, PartialEq)]
pub struct Finding {
    pub rule: String,
    pub seq: Option<u64>,
    pub stage: Option<String>,
    pub message: String,
}

#[derive(Debug, Serialize)]
pub struct StageSummary {
    pub id: String,
    pub status: String,
    pub attempt: u32,
    pub invalidated_at: Option<u64>,
}

#[derive(Debug, Serialize)]
pub struct Report {
    pub passed: bool,
    pub workflow_sha256: String,
    pub trace_sha256: String,
    pub events: usize,
    pub unique_operations: usize,
    pub replayed_effects: usize,
    pub findings: Vec<Finding>,
    pub stages: Vec<StageSummary>,
}

impl Report {
    #[must_use]
    pub fn to_text(&self) -> String {
        let verdict = if self.passed { "PASS" } else { "BLOCK" };
        let mut output = format!(
            "{verdict} rearm audit\nevents: {}\noperations: {} unique, {} replayed\nworkflow sha256: {}\ntrace sha256: {}",
            self.events,
            self.unique_operations,
            self.replayed_effects,
            self.workflow_sha256,
            self.trace_sha256
        );
        for finding in &self.findings {
            let seq = finding
                .seq
                .map_or_else(|| "end".to_owned(), |value| value.to_string());
            let stage = finding.stage.as_deref().unwrap_or("-");
            write!(
                &mut output,
                "\n{} seq={} stage={}: {}",
                finding.rule, seq, stage, finding.message
            )
            .expect("writing to a String cannot fail");
        }
        output
    }
}

fn digest(input: &[u8]) -> String {
    format!("{:x}", Sha256::digest(input))
}

fn parse_events(trace: &[u8]) -> Result<Vec<Event>, AuditError> {
    let text = std::str::from_utf8(trace)
        .map_err(|error| AuditError::Workflow(format!("trace is not UTF-8: {error}")))?;
    text.lines()
        .enumerate()
        .filter(|(_, line)| !line.trim().is_empty())
        .map(|(index, line)| {
            serde_json::from_str(line).map_err(|source| AuditError::TraceLine {
                line: index + 1,
                source,
            })
        })
        .collect()
}

fn validate_workflow(workflow: &Workflow) -> Result<BTreeMap<String, usize>, AuditError> {
    if workflow.version != 1 {
        return Err(AuditError::Workflow(format!(
            "unsupported version {}; expected 1",
            workflow.version
        )));
    }
    if workflow.stages.is_empty() {
        return Err(AuditError::Workflow(
            "at least one stage is required".into(),
        ));
    }
    let mut indices = BTreeMap::new();
    for (index, stage) in workflow.stages.iter().enumerate() {
        if stage.id.is_empty()
            || !stage.id.chars().all(|character| {
                character.is_ascii_alphanumeric() || matches!(character, '_' | '-')
            })
        {
            return Err(AuditError::Workflow(format!(
                "stage id {:?} must contain only ASCII letters, digits, '_' or '-'",
                stage.id
            )));
        }
        if indices.insert(stage.id.clone(), index).is_some() {
            return Err(AuditError::Workflow(format!(
                "duplicate stage id {:?}",
                stage.id
            )));
        }
    }
    for stage in &workflow.stages {
        let mut seen = BTreeSet::new();
        for need in &stage.needs {
            if !indices.contains_key(need) {
                return Err(AuditError::Workflow(format!(
                    "stage {:?} needs unknown stage {need:?}",
                    stage.id
                )));
            }
            if need == &stage.id || !seen.insert(need) {
                return Err(AuditError::Workflow(format!(
                    "stage {:?} has an invalid or duplicate dependency {need:?}",
                    stage.id
                )));
            }
        }
    }

    let mut indegree = vec![0_usize; workflow.stages.len()];
    let mut children = vec![Vec::new(); workflow.stages.len()];
    for (index, stage) in workflow.stages.iter().enumerate() {
        indegree[index] = stage.needs.len();
        for need in &stage.needs {
            children[indices[need]].push(index);
        }
    }
    let mut queue: VecDeque<_> = indegree
        .iter()
        .enumerate()
        .filter_map(|(index, &degree)| (degree == 0).then_some(index))
        .collect();
    let mut visited = 0;
    while let Some(index) = queue.pop_front() {
        visited += 1;
        for &child in &children[index] {
            indegree[child] -= 1;
            if indegree[child] == 0 {
                queue.push_back(child);
            }
        }
    }
    if visited != workflow.stages.len() {
        return Err(AuditError::Workflow(
            "stage dependency graph contains a cycle".into(),
        ));
    }
    Ok(indices)
}

fn descendants(workflow: &Workflow, indices: &BTreeMap<String, usize>) -> Vec<Vec<usize>> {
    let mut children = vec![Vec::new(); workflow.stages.len()];
    for (child, stage) in workflow.stages.iter().enumerate() {
        for need in &stage.needs {
            children[indices[need]].push(child);
        }
    }
    (0..workflow.stages.len())
        .map(|root| {
            let mut result = Vec::new();
            let mut queue: VecDeque<_> = children[root].iter().copied().collect();
            let mut seen = BTreeSet::new();
            while let Some(index) = queue.pop_front() {
                if seen.insert(index) {
                    result.push(index);
                    queue.extend(children[index].iter().copied());
                }
            }
            result
        })
        .collect()
}

fn finding(rule: &str, event: Option<&Event>, message: impl Into<String>) -> Finding {
    Finding {
        rule: rule.into(),
        seq: event.map(|item| item.seq),
        stage: event.map(|item| item.stage.clone()),
        message: message.into(),
    }
}

fn invalidate_descendants(
    root: usize,
    seq: u64,
    graph: &[Vec<usize>],
    states: &mut [Runtime],
    workflow: &Workflow,
    event: &Event,
    findings: &mut Vec<Finding>,
) {
    for &index in &graph[root] {
        if states[index].status == Status::Running {
            findings.push(finding(
                "R007_DESCENDANT_RUNNING_DURING_RESET",
                Some(event),
                format!(
                    "reset of {:?} races with running descendant {:?}",
                    event.stage, workflow.stages[index].id
                ),
            ));
        }
        if states[index].status.terminal() {
            states[index].invalidated_at.get_or_insert(seq);
        }
    }
}

/// Audit a workflow definition and its JSONL execution trace.
///
/// # Errors
///
/// Returns an error when the TOML/JSONL inputs are malformed or the workflow DAG is invalid.
#[allow(clippy::too_many_lines)]
pub fn audit(workflow_bytes: &[u8], trace_bytes: &[u8]) -> Result<Report, AuditError> {
    let workflow: Workflow = toml::from_slice(workflow_bytes)?;
    let indices = validate_workflow(&workflow)?;
    let graph = descendants(&workflow, &indices);
    let events = parse_events(trace_bytes)?;
    let mut states: Vec<Runtime> = workflow.stages.iter().map(|_| Runtime::default()).collect();
    let mut findings = Vec::new();
    let mut last_seq = None;
    let mut operation_keys: BTreeMap<String, String> = BTreeMap::new();
    let mut key_operations: BTreeMap<String, String> = BTreeMap::new();
    let mut replayed_effects = 0;

    for event in &events {
        if last_seq.is_some_and(|previous| event.seq <= previous) {
            findings.push(finding(
                "R001_SEQUENCE_NOT_INCREASING",
                Some(event),
                "sequence numbers must be strictly increasing",
            ));
        }
        last_seq = Some(event.seq);
        let Some(&index) = indices.get(&event.stage) else {
            findings.push(finding(
                "R002_UNKNOWN_STAGE",
                Some(event),
                "event references a stage absent from the workflow",
            ));
            continue;
        };
        let stage = &workflow.stages[index];

        match event.kind {
            EventKind::Reset => {
                if event.attempt.is_some()
                    || event.operation.is_some()
                    || event.idempotency_key.is_some()
                {
                    findings.push(finding(
                        "R003_EVENT_FIELD_MISMATCH",
                        Some(event),
                        "reset events must not carry attempt or effect fields",
                    ));
                }
                if states[index].status == Status::Running {
                    findings.push(finding(
                        "R004_INVALID_TRANSITION",
                        Some(event),
                        "a running stage cannot be reset",
                    ));
                }
                states[index].status = Status::Idle;
                states[index].invalidated_at = None;
                invalidate_descendants(
                    index,
                    event.seq,
                    &graph,
                    &mut states,
                    &workflow,
                    event,
                    &mut findings,
                );
            }
            EventKind::Started => {
                let attempt = event.attempt.unwrap_or(0);
                if event.operation.is_some() || event.idempotency_key.is_some() {
                    findings.push(finding(
                        "R003_EVENT_FIELD_MISMATCH",
                        Some(event),
                        "started events may carry only an attempt",
                    ));
                }
                if let Some(invalidated_at) = states[index].invalidated_at {
                    findings.push(finding(
                        "R005_STALE_STAGE_NOT_RESET",
                        Some(event),
                        format!(
                            "stage was invalidated at seq {invalidated_at} and needs an explicit reset"
                        ),
                    ));
                }
                if states[index].status != Status::Idle {
                    findings.push(finding(
                        "R004_INVALID_TRANSITION",
                        Some(event),
                        format!("cannot start from {}", states[index].status.label()),
                    ));
                }
                if attempt == 0 || attempt != states[index].attempt + 1 {
                    findings.push(finding(
                        "R006_ATTEMPT_DISCONTINUITY",
                        Some(event),
                        format!(
                            "expected attempt {}, received {attempt}",
                            states[index].attempt + 1
                        ),
                    ));
                }
                for need in &stage.needs {
                    let dependency = &states[indices[need]];
                    let ready = dependency.invalidated_at.is_none()
                        && match stage.kind {
                            StageKind::Task => dependency.status == Status::Succeeded,
                            StageKind::AllDone => dependency.status.terminal(),
                        };
                    if !ready {
                        findings.push(finding(
                            "R008_DEPENDENCY_NOT_READY",
                            Some(event),
                            format!(
                                "dependency {need:?} is {}{}",
                                dependency.status.label(),
                                dependency.invalidated_at.map_or("", |_| " and invalidated")
                            ),
                        ));
                    }
                }
                states[index].status = Status::Running;
                if attempt > 0 {
                    states[index].attempt = attempt;
                }
            }
            EventKind::Succeeded | EventKind::Failed | EventKind::Cancelled => {
                if event.attempt.is_some()
                    || event.operation.is_some()
                    || event.idempotency_key.is_some()
                {
                    findings.push(finding(
                        "R003_EVENT_FIELD_MISMATCH",
                        Some(event),
                        "terminal events must not carry attempt or effect fields",
                    ));
                }
                if states[index].status != Status::Running {
                    findings.push(finding(
                        "R004_INVALID_TRANSITION",
                        Some(event),
                        format!("cannot finish from {}", states[index].status.label()),
                    ));
                }
                states[index].status = match event.kind {
                    EventKind::Succeeded => Status::Succeeded,
                    EventKind::Failed => Status::Failed,
                    EventKind::Cancelled => Status::Cancelled,
                    _ => unreachable!(),
                };
            }
            EventKind::Effect => {
                if event.attempt.is_some() {
                    findings.push(finding(
                        "R003_EVENT_FIELD_MISMATCH",
                        Some(event),
                        "effect events must not carry attempt",
                    ));
                }
                if states[index].status != Status::Running {
                    findings.push(finding(
                        "R009_EFFECT_OUTSIDE_RUN",
                        Some(event),
                        "effects are allowed only while the stage is running",
                    ));
                }
                if !stage.effectful {
                    findings.push(finding(
                        "R010_UNDECLARED_EFFECT",
                        Some(event),
                        "stage is not declared effectful",
                    ));
                }
                let (Some(operation), Some(key)) = (
                    event.operation.as_deref().filter(|value| !value.is_empty()),
                    event
                        .idempotency_key
                        .as_deref()
                        .filter(|value| !value.is_empty()),
                ) else {
                    findings.push(finding(
                        "R011_EFFECT_IDENTITY_MISSING",
                        Some(event),
                        "effect requires non-empty operation and idempotency_key",
                    ));
                    continue;
                };
                if let Some(previous) = operation_keys.get(operation) {
                    if previous == key {
                        replayed_effects += 1;
                    } else {
                        findings.push(finding(
                            "R012_EFFECT_KEY_DRIFT",
                            Some(event),
                            format!(
                                "operation {operation:?} previously used idempotency key {previous:?}"
                            ),
                        ));
                    }
                } else {
                    operation_keys.insert(operation.to_owned(), key.to_owned());
                }
                if let Some(previous) = key_operations.get(key) {
                    if previous != operation {
                        findings.push(finding(
                            "R013_EFFECT_KEY_ALIAS",
                            Some(event),
                            format!("key {key:?} already identifies operation {previous:?}"),
                        ));
                    }
                } else {
                    key_operations.insert(key.to_owned(), operation.to_owned());
                }
            }
        }
    }

    for (index, state) in states.iter().enumerate() {
        if let Some(invalidated_at) = state.invalidated_at {
            findings.push(Finding {
                rule: "R014_STALE_STAGE_AT_END".into(),
                seq: None,
                stage: Some(workflow.stages[index].id.clone()),
                message: format!("stage remains invalidated by seq {invalidated_at}"),
            });
        }
        if !state.status.terminal() {
            findings.push(Finding {
                rule: "R015_STAGE_NOT_TERMINAL".into(),
                seq: None,
                stage: Some(workflow.stages[index].id.clone()),
                message: format!("stage ended {}", state.status.label()),
            });
        }
    }
    findings.sort_by(|left, right| {
        left.seq
            .unwrap_or(u64::MAX)
            .cmp(&right.seq.unwrap_or(u64::MAX))
            .then_with(|| left.rule.cmp(&right.rule))
            .then_with(|| left.stage.cmp(&right.stage))
    });

    Ok(Report {
        passed: findings.is_empty(),
        workflow_sha256: digest(workflow_bytes),
        trace_sha256: digest(trace_bytes),
        events: events.len(),
        unique_operations: operation_keys.len(),
        replayed_effects,
        findings,
        stages: workflow
            .stages
            .iter()
            .zip(states)
            .map(|(stage, state)| StageSummary {
                id: stage.id.clone(),
                status: state.status.label().into(),
                attempt: state.attempt,
                invalidated_at: state.invalidated_at,
            })
            .collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORKFLOW: &[u8] = br#"
version = 1
[[stages]]
id = "build"
[[stages]]
id = "test"
needs = ["build"]
[[stages]]
id = "cleanup"
needs = ["build", "test"]
kind = "all_done"
[[stages]]
id = "notify"
needs = ["cleanup"]
effectful = true
"#;

    #[test]
    fn accepts_rearmed_barrier_with_stable_effect_key() {
        let report = audit(WORKFLOW, include_bytes!("../examples/rearmed.jsonl")).unwrap();
        assert!(report.passed, "{:?}", report.findings);
        assert_eq!(report.replayed_effects, 1);
    }

    #[test]
    fn blocks_stale_barrier_after_upstream_reset() {
        let report = audit(WORKFLOW, include_bytes!("../examples/stale.jsonl")).unwrap();
        assert!(!report.passed);
        assert!(
            report
                .findings
                .iter()
                .any(|item| item.rule == "R014_STALE_STAGE_AT_END")
        );
    }

    #[test]
    fn blocks_effect_key_drift() {
        let trace = String::from_utf8(include_bytes!("../examples/rearmed.jsonl").to_vec())
            .unwrap()
            .replace(
                "notify/run-42\"}\n{\"seq\":19",
                "notify/changed\"}\n{\"seq\":19",
            );
        let report = audit(WORKFLOW, trace.as_bytes()).unwrap();
        assert!(
            report
                .findings
                .iter()
                .any(|item| item.rule == "R012_EFFECT_KEY_DRIFT")
        );
    }

    #[test]
    fn rejects_cycles() {
        let workflow = br#"
version = 1
[[stages]]
id = "a"
needs = ["b"]
[[stages]]
id = "b"
needs = ["a"]
"#;
        assert!(matches!(audit(workflow, b""), Err(AuditError::Workflow(_))));
    }
}

/// Command-line adapter shared with the kit.
pub mod cli;
