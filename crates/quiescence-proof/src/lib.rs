//! Lifecycle-trace auditing for cleanup-complete async streams.

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

/// Policy knobs for lifecycle auditing.
#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
#[allow(clippy::struct_excessive_bools)] // Independent fail-closed policy switches are intentional.
pub struct Policy {
    pub require_cleanup_ack: bool,
    pub require_terminal_receipt: bool,
    pub require_error_diagnostic: bool,
    pub forbid_detached_work: bool,
    pub max_cleanup_ms: Option<u64>,
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            require_cleanup_ack: true,
            require_terminal_receipt: true,
            require_error_diagnostic: true,
            forbid_detached_work: true,
            max_cleanup_ms: Some(1_000),
        }
    }
}

impl Policy {
    /// Parse a strict TOML policy.
    ///
    /// # Errors
    ///
    /// Returns an error when TOML is invalid, contains an unknown field, or sets
    /// `max_cleanup_ms` to zero.
    pub fn from_toml(input: &str) -> Result<Self> {
        let policy: Self = toml::from_str(input).context("invalid policy TOML")?;
        if policy.max_cleanup_ms == Some(0) {
            bail!("max_cleanup_ms must be greater than zero when set");
        }
        Ok(policy)
    }
}

/// Success or failure observed at a lifecycle boundary.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Ok,
    Error,
}

/// Diagnostic severity retained in a trace.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Info,
    Error,
}

/// One event kind in a stream lifecycle.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum EventKind {
    Opened { worker: String },
    Item,
    ProducerFinished { outcome: Outcome },
    CleanupAck { outcome: Outcome },
    Diagnostic { severity: Severity, code: String },
    TerminalReceipt { outcome: Outcome },
    DetachedSpawn,
}

/// One JSONL trace event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TraceEvent {
    pub stream: String,
    pub seq: u64,
    pub at_ms: u64,
    #[serde(flatten)]
    pub event: EventKind,
}

/// A stable machine-readable lifecycle violation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Finding {
    pub code: &'static str,
    pub stream: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seq: Option<u64>,
    pub message: String,
}

/// Deterministic audit result.
#[derive(Debug, Clone, Serialize)]
pub struct Report {
    pub verdict: Verdict,
    pub events: usize,
    pub streams: usize,
    pub trace_sha256: String,
    pub findings: Vec<Finding>,
}

/// Overall report verdict.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Pass,
    Fail,
}

#[derive(Debug, Default)]
struct StreamState {
    opened: Option<(u64, u64, String)>,
    producer_finished: Option<(u64, u64, Outcome)>,
    cleanup_ack: Option<(u64, u64, Outcome)>,
    terminal: Option<(u64, u64, Outcome)>,
    error_diagnostic: bool,
}

impl StreamState {
    fn has_observed_error(&self) -> bool {
        self.producer_finished
            .is_some_and(|(_, _, outcome)| outcome == Outcome::Error)
            || self
                .cleanup_ack
                .is_some_and(|(_, _, outcome)| outcome == Outcome::Error)
    }
}

/// Parse newline-delimited JSON events. Blank lines are ignored.
///
/// # Errors
///
/// Returns an error identifying the first non-empty line that is not a valid,
/// strictly shaped [`TraceEvent`].
pub fn parse_jsonl(input: &str) -> Result<Vec<TraceEvent>> {
    let mut events = Vec::new();
    for (index, line) in input.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let value: serde_json::Value = serde_json::from_str(line)
            .with_context(|| format!("invalid JSON event on line {}", index + 1))?;
        validate_event_shape(&value)
            .with_context(|| format!("invalid JSON event on line {}", index + 1))?;
        let event = serde_json::from_value(value)
            .with_context(|| format!("invalid JSON event on line {}", index + 1))?;
        events.push(event);
    }
    Ok(events)
}

fn validate_event_shape(value: &serde_json::Value) -> Result<()> {
    let object = value.as_object().context("event must be a JSON object")?;
    let kind = object
        .get("kind")
        .and_then(serde_json::Value::as_str)
        .context("event kind must be a string")?;
    let variant_fields: &[&str] = match kind {
        "opened" => &["worker"],
        "item" | "detached_spawn" => &[],
        "producer_finished" | "cleanup_ack" | "terminal_receipt" => &["outcome"],
        "diagnostic" => &["severity", "code"],
        _ => bail!("unknown event kind {kind:?}"),
    };
    for key in object.keys() {
        if !matches!(key.as_str(), "stream" | "seq" | "at_ms" | "kind")
            && !variant_fields.contains(&key.as_str())
        {
            bail!("unknown field {key:?} for event kind {kind:?}");
        }
    }
    Ok(())
}

/// Audit a parsed lifecycle trace against a policy.
#[must_use]
#[allow(clippy::too_many_lines)] // One ordered pass keeps transition checks and evidence local.
pub fn audit(events: &[TraceEvent], raw_trace: &[u8], policy: &Policy) -> Report {
    let mut findings = Vec::new();
    let mut states: BTreeMap<String, StreamState> = BTreeMap::new();
    let mut workers: BTreeMap<String, String> = BTreeMap::new();
    let mut last_seq = None;
    let mut last_at_ms = None;

    if events.is_empty() {
        findings.push(finding(
            "QSP012",
            "-",
            None,
            "trace contains no lifecycle events",
        ));
    }

    for event in events {
        if last_seq.is_some_and(|previous| event.seq <= previous) {
            findings.push(finding(
                "QSP001",
                &event.stream,
                Some(event.seq),
                "sequence numbers must increase strictly in input order",
            ));
        }
        if last_at_ms.is_some_and(|previous| event.at_ms < previous) {
            findings.push(finding(
                "QSP013",
                &event.stream,
                Some(event.seq),
                "timestamps must not move backwards in input order",
            ));
        }
        last_seq = Some(event.seq);
        last_at_ms = Some(event.at_ms);

        if let EventKind::Opened { worker } = &event.event {
            if let Some(previous_stream) = workers.get(worker)
                && previous_stream != &event.stream
                && states
                    .get(previous_stream)
                    .is_some_and(|state| state.cleanup_ack.is_none())
            {
                findings.push(finding(
                    "QSP008",
                    &event.stream,
                    Some(event.seq),
                    format!(
                        "worker {worker:?} was reused before stream {previous_stream:?} acknowledged cleanup"
                    ),
                ));
            }
            workers.insert(worker.clone(), event.stream.clone());
        }

        let state = states.entry(event.stream.clone()).or_default();
        let already_terminal = state.terminal.is_some();
        match &event.event {
            EventKind::Opened { worker } => {
                if state.opened.is_some() {
                    findings.push(finding(
                        "QSP003",
                        &event.stream,
                        Some(event.seq),
                        "stream was opened more than once",
                    ));
                } else {
                    state.opened = Some((event.seq, event.at_ms, worker.clone()));
                }
            }
            EventKind::Item => require_open(state, event, already_terminal, &mut findings),
            EventKind::ProducerFinished { outcome } => {
                require_open(state, event, already_terminal, &mut findings);
                if state.producer_finished.is_some() || state.cleanup_ack.is_some() {
                    findings.push(finding(
                        "QSP003",
                        &event.stream,
                        Some(event.seq),
                        "producer completion is duplicated or follows cleanup acknowledgement",
                    ));
                } else {
                    state.producer_finished = Some((event.seq, event.at_ms, *outcome));
                }
            }
            EventKind::CleanupAck { outcome } => {
                require_open(state, event, already_terminal, &mut findings);
                if state.producer_finished.is_none() {
                    findings.push(finding(
                        "QSP003",
                        &event.stream,
                        Some(event.seq),
                        "cleanup acknowledgement precedes producer completion",
                    ));
                }
                if state.cleanup_ack.is_some() {
                    findings.push(finding(
                        "QSP003",
                        &event.stream,
                        Some(event.seq),
                        "cleanup was acknowledged more than once",
                    ));
                } else {
                    state.cleanup_ack = Some((event.seq, event.at_ms, *outcome));
                }
            }
            EventKind::Diagnostic { severity, code } => {
                require_open(state, event, already_terminal, &mut findings);
                if code.trim().is_empty() {
                    findings.push(finding(
                        "QSP014",
                        &event.stream,
                        Some(event.seq),
                        "diagnostic code must not be empty",
                    ));
                }
                if *severity == Severity::Error {
                    state.error_diagnostic = true;
                }
            }
            EventKind::TerminalReceipt { outcome } => {
                require_open(state, event, already_terminal, &mut findings);
                if state.cleanup_ack.is_none() {
                    findings.push(finding(
                        "QSP004",
                        &event.stream,
                        Some(event.seq),
                        "terminal receipt was emitted before cleanup acknowledgement",
                    ));
                }
                if state.terminal.is_some() {
                    findings.push(finding(
                        "QSP003",
                        &event.stream,
                        Some(event.seq),
                        "terminal receipt was emitted more than once",
                    ));
                } else {
                    state.terminal = Some((event.seq, event.at_ms, *outcome));
                    if state.has_observed_error() && *outcome != Outcome::Error {
                        findings.push(finding(
                            "QSP007",
                            &event.stream,
                            Some(event.seq),
                            "terminal receipt lost an observed producer or cleanup error",
                        ));
                    }
                    if policy.require_error_diagnostic
                        && state.has_observed_error()
                        && !state.error_diagnostic
                    {
                        findings.push(finding(
                            "QSP010",
                            &event.stream,
                            Some(event.seq),
                            "error outcome has no retained error diagnostic",
                        ));
                    }
                }
            }
            EventKind::DetachedSpawn => {
                require_open(state, event, already_terminal, &mut findings);
                if policy.forbid_detached_work {
                    findings.push(finding(
                        "QSP011",
                        &event.stream,
                        Some(event.seq),
                        "detached work makes cleanup completeness unverifiable",
                    ));
                }
            }
        }
    }

    for (stream, state) in &states {
        if state.opened.is_none() {
            continue;
        }
        if policy.require_cleanup_ack && state.cleanup_ack.is_none() {
            findings.push(finding(
                "QSP005",
                stream,
                None,
                "opened stream has no cleanup acknowledgement",
            ));
        }
        if policy.require_terminal_receipt && state.terminal.is_none() {
            findings.push(finding(
                "QSP006",
                stream,
                None,
                "opened stream has no terminal receipt",
            ));
        }
        if let (Some(limit), Some((_, finished_at, _)), Some((seq, ack_at, _))) = (
            policy.max_cleanup_ms,
            state.producer_finished,
            state.cleanup_ack,
        ) && ack_at.saturating_sub(finished_at) > limit
        {
            findings.push(finding(
                "QSP009",
                stream,
                Some(seq),
                format!(
                    "cleanup acknowledgement took {} ms, exceeding the {limit} ms limit",
                    ack_at.saturating_sub(finished_at)
                ),
            ));
        }
    }

    findings.sort_by(|left, right| {
        left.seq
            .unwrap_or(u64::MAX)
            .cmp(&right.seq.unwrap_or(u64::MAX))
            .then_with(|| left.stream.cmp(&right.stream))
            .then_with(|| left.code.cmp(right.code))
    });

    let trace_sha256 = format!("{:x}", Sha256::digest(raw_trace));
    let verdict = if findings.is_empty() {
        Verdict::Pass
    } else {
        Verdict::Fail
    };
    Report {
        verdict,
        events: events.len(),
        streams: states.len(),
        trace_sha256,
        findings,
    }
}

fn require_open(
    state: &StreamState,
    event: &TraceEvent,
    already_terminal: bool,
    findings: &mut Vec<Finding>,
) {
    if state.opened.is_none() {
        findings.push(finding(
            "QSP002",
            &event.stream,
            Some(event.seq),
            "event occurred before the stream was opened",
        ));
    }
    if already_terminal {
        findings.push(finding(
            "QSP003",
            &event.stream,
            Some(event.seq),
            "event occurred after the terminal receipt",
        ));
    }
}

fn finding(
    code: &'static str,
    stream: &str,
    seq: Option<u64>,
    message: impl Into<String>,
) -> Finding {
    Finding {
        code,
        stream: stream.to_owned(),
        seq,
        message: message.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(stream: &str, seq: u64, at_ms: u64, event: EventKind) -> TraceEvent {
        TraceEvent {
            stream: stream.to_owned(),
            seq,
            at_ms,
            event,
        }
    }

    fn valid_trace() -> Vec<TraceEvent> {
        vec![
            event(
                "s1",
                1,
                0,
                EventKind::Opened {
                    worker: "w1".to_owned(),
                },
            ),
            event(
                "s1",
                2,
                5,
                EventKind::ProducerFinished {
                    outcome: Outcome::Ok,
                },
            ),
            event(
                "s1",
                3,
                7,
                EventKind::CleanupAck {
                    outcome: Outcome::Ok,
                },
            ),
            event(
                "s1",
                4,
                8,
                EventKind::TerminalReceipt {
                    outcome: Outcome::Ok,
                },
            ),
        ]
    }

    fn codes(report: &Report) -> Vec<&str> {
        report.findings.iter().map(|item| item.code).collect()
    }

    #[test]
    fn accepts_cleanup_complete_trace() {
        let report = audit(&valid_trace(), b"valid", &Policy::default());
        assert_eq!(report.verdict, Verdict::Pass);
        assert_eq!(report.findings, Vec::<Finding>::new());
    }

    #[test]
    fn rejects_terminal_before_cleanup() {
        let mut trace = valid_trace();
        trace.swap(2, 3);
        trace[2].seq = 3;
        trace[3].seq = 4;
        let report = audit(&trace, b"early", &Policy::default());
        assert!(codes(&report).contains(&"QSP004"));
    }

    #[test]
    fn rejects_worker_reuse_before_cleanup() {
        let trace = vec![
            event(
                "s1",
                1,
                0,
                EventKind::Opened {
                    worker: "w1".to_owned(),
                },
            ),
            event(
                "s2",
                2,
                1,
                EventKind::Opened {
                    worker: "w1".to_owned(),
                },
            ),
        ];
        let report = audit(&trace, b"reuse", &Policy::default());
        assert!(codes(&report).contains(&"QSP008"));
    }

    #[test]
    fn rejects_lost_error_and_missing_diagnostic() {
        let mut trace = valid_trace();
        trace[1].event = EventKind::ProducerFinished {
            outcome: Outcome::Error,
        };
        let report = audit(&trace, b"lost", &Policy::default());
        assert!(codes(&report).contains(&"QSP007"));
        assert!(codes(&report).contains(&"QSP010"));
    }

    #[test]
    fn accepts_retained_error() {
        let trace = vec![
            event(
                "s1",
                1,
                0,
                EventKind::Opened {
                    worker: "w1".to_owned(),
                },
            ),
            event(
                "s1",
                2,
                2,
                EventKind::ProducerFinished {
                    outcome: Outcome::Error,
                },
            ),
            event(
                "s1",
                3,
                3,
                EventKind::Diagnostic {
                    severity: Severity::Error,
                    code: "producer_failed".to_owned(),
                },
            ),
            event(
                "s1",
                4,
                4,
                EventKind::CleanupAck {
                    outcome: Outcome::Ok,
                },
            ),
            event(
                "s1",
                5,
                5,
                EventKind::TerminalReceipt {
                    outcome: Outcome::Error,
                },
            ),
        ];
        assert_eq!(
            audit(&trace, b"retained", &Policy::default()).verdict,
            Verdict::Pass
        );
    }

    #[test]
    fn enforces_cleanup_latency() {
        let mut trace = valid_trace();
        trace[2].at_ms = 2_000;
        trace[3].at_ms = 2_001;
        let report = audit(&trace, b"slow", &Policy::default());
        assert!(codes(&report).contains(&"QSP009"));
    }

    #[test]
    fn rejects_detached_work_by_default() {
        let mut trace = valid_trace();
        trace.insert(1, event("s1", 2, 1, EventKind::DetachedSpawn));
        for (index, item) in trace.iter_mut().enumerate() {
            item.seq = u64::try_from(index + 1).expect("small fixture");
        }
        let report = audit(&trace, b"detached", &Policy::default());
        assert!(codes(&report).contains(&"QSP011"));
    }

    #[test]
    fn reports_missing_final_boundaries() {
        let trace = vec![event(
            "s1",
            1,
            0,
            EventKind::Opened {
                worker: "w1".to_owned(),
            },
        )];
        let report = audit(&trace, b"open", &Policy::default());
        assert!(codes(&report).contains(&"QSP005"));
        assert!(codes(&report).contains(&"QSP006"));
    }

    #[test]
    fn parses_strict_jsonl() {
        let input = r#"{"stream":"s1","seq":1,"at_ms":0,"kind":"opened","worker":"w1"}"#;
        let events = parse_jsonl(input).expect("valid JSONL");
        assert_eq!(events.len(), 1);
    }

    #[test]
    fn rejects_unknown_policy_fields() {
        let error = Policy::from_toml("mystery = true").expect_err("unknown field");
        assert!(error.to_string().contains("invalid policy TOML"));
    }
}

/// Command-line adapter shared with the kit.
pub mod cli;
