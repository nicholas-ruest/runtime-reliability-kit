//! Core replay engine for `cordon-budget`.

use std::collections::{BTreeMap, HashMap};
use std::io::BufRead;

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Policy applied while replaying a cordon event stream.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditConfig {
    /// Owner whose standing cordons are bounded.
    pub controller: String,
    /// Maximum number of simultaneously cordoned nodes owned by `controller`.
    pub max_standing: usize,
}

/// A single observed or proposed fleet action.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Event {
    /// Strictly increasing ordering key for the stream.
    pub sequence: u64,
    /// Globally unique idempotency key.
    pub event_id: String,
    #[serde(flatten)]
    pub action: Action,
}

/// Supported cordon state transitions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Action {
    Cordon {
        node: String,
        owner: String,
        operation_id: String,
    },
    Uncordon {
        node: String,
        owner: String,
        operation_id: String,
    },
}

impl Action {
    fn node(&self) -> &str {
        match self {
            Self::Cordon { node, .. } | Self::Uncordon { node, .. } => node,
        }
    }
}

/// Effective cordon ownership after replay.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NodeCordon {
    pub node: String,
    pub owner: String,
    pub operation_id: String,
    pub since_sequence: u64,
    pub event_id: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Warning,
    Violation,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Finding {
    pub rule_id: String,
    pub severity: Severity,
    pub sequence: u64,
    pub event_id: String,
    pub node: String,
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DecisionStatus {
    Applied,
    Ignored,
    Rejected,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Decision {
    pub sequence: u64,
    pub event_id: String,
    pub node: String,
    pub status: DecisionStatus,
    pub reason: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Pass,
    Fail,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Summary {
    pub processed_events: usize,
    pub applied_events: usize,
    pub ignored_events: usize,
    pub rejected_events: usize,
    pub warnings: usize,
    pub violations: usize,
    pub max_observed_controlled: usize,
    pub final_controlled: usize,
    pub final_foreign: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditReport {
    pub verdict: Verdict,
    pub config: AuditConfig,
    pub summary: Summary,
    pub decisions: Vec<Decision>,
    pub findings: Vec<Finding>,
    pub final_state: Vec<NodeCordon>,
}

impl AuditReport {
    /// Render a concise, stable human-readable report.
    #[must_use]
    pub fn to_text(&self) -> String {
        let mut output = format!(
            "verdict: {:?}\ncontroller: {}\nstanding budget: {}\nprocessed: {} (applied {}, ignored {}, rejected {})\nfindings: {} warning(s), {} violation(s)\nmax controlled cordons: {}\nfinal state: {} controlled, {} foreign\n",
            self.verdict,
            self.config.controller,
            self.config.max_standing,
            self.summary.processed_events,
            self.summary.applied_events,
            self.summary.ignored_events,
            self.summary.rejected_events,
            self.summary.warnings,
            self.summary.violations,
            self.summary.max_observed_controlled,
            self.summary.final_controlled,
            self.summary.final_foreign,
        );

        if !self.findings.is_empty() {
            output.push_str("\nfindings:\n");
            for finding in &self.findings {
                output.push_str(&format!(
                    "- [{} {:?}] sequence={} event={} node={}: {}\n",
                    finding.rule_id,
                    finding.severity,
                    finding.sequence,
                    finding.event_id,
                    finding.node,
                    finding.message
                ));
            }
        }

        output
    }
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum AuditError {
    #[error("controller must not be empty")]
    EmptyController,
}

#[derive(Debug, Error)]
pub enum InputError {
    #[error("failed to read line {line}: {source}")]
    Read {
        line: usize,
        #[source]
        source: std::io::Error,
    },
    #[error("invalid JSON event on line {line}: {source}")]
    Json {
        line: usize,
        #[source]
        source: serde_json::Error,
    },
}

/// Parse newline-delimited JSON events. Blank lines are ignored.
pub fn parse_jsonl<R: BufRead>(reader: R) -> Result<Vec<Event>, InputError> {
    let mut events = Vec::new();
    for (index, line) in reader.lines().enumerate() {
        let line_number = index + 1;
        let line = line.map_err(|source| InputError::Read {
            line: line_number,
            source,
        })?;
        if line.trim().is_empty() {
            continue;
        }
        let event = serde_json::from_str(&line).map_err(|source| InputError::Json {
            line: line_number,
            source,
        })?;
        events.push(event);
    }
    Ok(events)
}

/// Replay events using fail-closed state transitions.
///
/// Violating actions are rejected and do not mutate the effective state. Exact
/// duplicate event ids and idempotent repeated cordons are ignored.
pub fn audit(config: AuditConfig, events: &[Event]) -> Result<AuditReport, AuditError> {
    if config.controller.trim().is_empty() {
        return Err(AuditError::EmptyController);
    }

    let mut seen: HashMap<&str, &Event> = HashMap::new();
    let mut state: BTreeMap<String, NodeCordon> = BTreeMap::new();
    let mut findings = Vec::new();
    let mut decisions = Vec::with_capacity(events.len());
    let mut last_sequence = None;
    let mut max_observed_controlled = 0;

    for event in events {
        let node = event.action.node().to_owned();

        if let Some(first) = seen.get(event.event_id.as_str()) {
            if *first == event {
                finding(
                    &mut findings,
                    event,
                    "CB001",
                    Severity::Warning,
                    "exact duplicate event id; action ignored",
                );
                decision(
                    &mut decisions,
                    event,
                    DecisionStatus::Ignored,
                    "duplicate_event",
                );
            } else {
                finding(
                    &mut findings,
                    event,
                    "CB002",
                    Severity::Violation,
                    "event id was reused with different content",
                );
                decision(
                    &mut decisions,
                    event,
                    DecisionStatus::Rejected,
                    "conflicting_event_id",
                );
            }
            continue;
        }
        seen.insert(&event.event_id, event);

        if last_sequence.is_some_and(|previous| event.sequence <= previous) {
            finding(
                &mut findings,
                event,
                "CB003",
                Severity::Violation,
                "sequence is not strictly increasing",
            );
            decision(
                &mut decisions,
                event,
                DecisionStatus::Rejected,
                "non_monotonic_sequence",
            );
            continue;
        }
        last_sequence = Some(event.sequence);

        match &event.action {
            Action::Cordon {
                node,
                owner,
                operation_id,
            } => {
                if let Some(existing) = state.get(node) {
                    if existing.owner == *owner && existing.operation_id == *operation_id {
                        finding(
                            &mut findings,
                            event,
                            "CB004",
                            Severity::Warning,
                            "node is already cordoned by the same operation",
                        );
                        decision(
                            &mut decisions,
                            event,
                            DecisionStatus::Ignored,
                            "idempotent_cordon",
                        );
                    } else {
                        finding(
                            &mut findings,
                            event,
                            "CB005",
                            Severity::Violation,
                            &format!(
                                "node is already owned by operation {} from {}",
                                existing.operation_id, existing.owner
                            ),
                        );
                        decision(
                            &mut decisions,
                            event,
                            DecisionStatus::Rejected,
                            "ownership_conflict",
                        );
                    }
                    continue;
                }

                let controlled = state
                    .values()
                    .filter(|cordon| cordon.owner == config.controller)
                    .count();
                if owner == &config.controller && controlled >= config.max_standing {
                    finding(
                        &mut findings,
                        event,
                        "CB006",
                        Severity::Violation,
                        &format!(
                            "standing cordon budget {} would be exceeded",
                            config.max_standing
                        ),
                    );
                    decision(
                        &mut decisions,
                        event,
                        DecisionStatus::Rejected,
                        "budget_exceeded",
                    );
                    continue;
                }

                state.insert(
                    node.clone(),
                    NodeCordon {
                        node: node.clone(),
                        owner: owner.clone(),
                        operation_id: operation_id.clone(),
                        since_sequence: event.sequence,
                        event_id: event.event_id.clone(),
                    },
                );
                max_observed_controlled = max_observed_controlled.max(
                    state
                        .values()
                        .filter(|cordon| cordon.owner == config.controller)
                        .count(),
                );
                decision(&mut decisions, event, DecisionStatus::Applied, "cordoned");
            }
            Action::Uncordon {
                node,
                owner,
                operation_id,
            } => match state.get(node) {
                None => {
                    finding(
                        &mut findings,
                        event,
                        "CB007",
                        Severity::Warning,
                        "node is not currently cordoned",
                    );
                    decision(
                        &mut decisions,
                        event,
                        DecisionStatus::Ignored,
                        "stale_uncordon",
                    );
                }
                Some(existing)
                    if existing.owner != *owner || existing.operation_id != *operation_id =>
                {
                    finding(
                        &mut findings,
                        event,
                        "CB008",
                        Severity::Violation,
                        &format!(
                            "uncordon does not match owner {} and operation {}",
                            existing.owner, existing.operation_id
                        ),
                    );
                    decision(
                        &mut decisions,
                        event,
                        DecisionStatus::Rejected,
                        "unauthorized_uncordon",
                    );
                }
                Some(_) => {
                    state.remove(node);
                    decision(&mut decisions, event, DecisionStatus::Applied, "uncordoned");
                }
            },
        }

        debug_assert_eq!(node, event.action.node());
    }

    let violations = findings
        .iter()
        .filter(|finding| finding.severity == Severity::Violation)
        .count();
    let warnings = findings.len() - violations;
    let applied_events = decisions
        .iter()
        .filter(|decision| decision.status == DecisionStatus::Applied)
        .count();
    let ignored_events = decisions
        .iter()
        .filter(|decision| decision.status == DecisionStatus::Ignored)
        .count();
    let rejected_events = decisions.len() - applied_events - ignored_events;
    let final_controlled = state
        .values()
        .filter(|cordon| cordon.owner == config.controller)
        .count();
    let final_foreign = state.len() - final_controlled;

    Ok(AuditReport {
        verdict: if violations == 0 {
            Verdict::Pass
        } else {
            Verdict::Fail
        },
        config,
        summary: Summary {
            processed_events: events.len(),
            applied_events,
            ignored_events,
            rejected_events,
            warnings,
            violations,
            max_observed_controlled,
            final_controlled,
            final_foreign,
        },
        decisions,
        findings,
        final_state: state.into_values().collect(),
    })
}

fn finding(
    findings: &mut Vec<Finding>,
    event: &Event,
    rule_id: &'static str,
    severity: Severity,
    message: &str,
) {
    findings.push(Finding {
        rule_id: rule_id.to_owned(),
        severity,
        sequence: event.sequence,
        event_id: event.event_id.clone(),
        node: event.action.node().to_owned(),
        message: message.to_owned(),
    });
}

fn decision(
    decisions: &mut Vec<Decision>,
    event: &Event,
    status: DecisionStatus,
    reason: &'static str,
) {
    decisions.push(Decision {
        sequence: event.sequence,
        event_id: event.event_id.clone(),
        node: event.action.node().to_owned(),
        status,
        reason: reason.to_owned(),
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn config(max_standing: usize) -> AuditConfig {
        AuditConfig {
            controller: "sentinel".to_owned(),
            max_standing,
        }
    }

    fn cordon(sequence: u64, event_id: &str, node: &str, owner: &str, op: &str) -> Event {
        Event {
            sequence,
            event_id: event_id.to_owned(),
            action: Action::Cordon {
                node: node.to_owned(),
                owner: owner.to_owned(),
                operation_id: op.to_owned(),
            },
        }
    }

    fn uncordon(sequence: u64, event_id: &str, node: &str, owner: &str, op: &str) -> Event {
        Event {
            sequence,
            event_id: event_id.to_owned(),
            action: Action::Uncordon {
                node: node.to_owned(),
                owner: owner.to_owned(),
                operation_id: op.to_owned(),
            },
        }
    }

    #[test]
    fn clean_replay_passes() {
        let events = vec![
            cordon(1, "e1", "gpu-1", "sentinel", "repair-1"),
            cordon(2, "e2", "gpu-2", "sentinel", "repair-2"),
            uncordon(3, "e3", "gpu-1", "sentinel", "repair-1"),
        ];
        let report = audit(config(2), &events).unwrap();

        assert_eq!(report.verdict, Verdict::Pass);
        assert_eq!(report.summary.applied_events, 3);
        assert_eq!(report.summary.max_observed_controlled, 2);
        assert_eq!(report.summary.final_controlled, 1);
    }

    #[test]
    fn standing_budget_is_fail_closed() {
        let events = vec![
            cordon(1, "e1", "gpu-1", "sentinel", "repair-1"),
            cordon(2, "e2", "gpu-2", "sentinel", "repair-2"),
        ];
        let report = audit(config(1), &events).unwrap();

        assert_eq!(report.verdict, Verdict::Fail);
        assert_eq!(report.summary.rejected_events, 1);
        assert_eq!(report.summary.final_controlled, 1);
        assert_eq!(report.findings[0].rule_id, "CB006");
    }

    #[test]
    fn foreign_cordons_do_not_consume_controller_budget() {
        let events = vec![
            cordon(1, "e1", "gpu-1", "operator", "manual-1"),
            cordon(2, "e2", "gpu-2", "sentinel", "repair-2"),
        ];
        let report = audit(config(1), &events).unwrap();

        assert_eq!(report.verdict, Verdict::Pass);
        assert_eq!(report.summary.final_controlled, 1);
        assert_eq!(report.summary.final_foreign, 1);
    }

    #[test]
    fn exact_duplicate_event_is_ignored() {
        let event = cordon(1, "e1", "gpu-1", "sentinel", "repair-1");
        let report = audit(config(2), &[event.clone(), event]).unwrap();

        assert_eq!(report.verdict, Verdict::Pass);
        assert_eq!(report.summary.warnings, 1);
        assert_eq!(report.summary.ignored_events, 1);
        assert_eq!(report.findings[0].rule_id, "CB001");
    }

    #[test]
    fn conflicting_event_id_is_rejected() {
        let events = vec![
            cordon(1, "same", "gpu-1", "sentinel", "repair-1"),
            cordon(2, "same", "gpu-2", "sentinel", "repair-2"),
        ];
        let report = audit(config(2), &events).unwrap();

        assert_eq!(report.verdict, Verdict::Fail);
        assert_eq!(report.findings[0].rule_id, "CB002");
        assert_eq!(report.summary.final_controlled, 1);
    }

    #[test]
    fn non_monotonic_sequence_is_rejected() {
        let events = vec![
            cordon(2, "e1", "gpu-1", "sentinel", "repair-1"),
            cordon(1, "e2", "gpu-2", "sentinel", "repair-2"),
        ];
        let report = audit(config(2), &events).unwrap();

        assert_eq!(report.findings[0].rule_id, "CB003");
        assert_eq!(report.summary.final_controlled, 1);
    }

    #[test]
    fn repeated_cordon_by_same_operation_is_idempotent() {
        let events = vec![
            cordon(1, "e1", "gpu-1", "sentinel", "repair-1"),
            cordon(2, "e2", "gpu-1", "sentinel", "repair-1"),
        ];
        let report = audit(config(2), &events).unwrap();

        assert_eq!(report.verdict, Verdict::Pass);
        assert_eq!(report.findings[0].rule_id, "CB004");
        assert_eq!(report.summary.final_controlled, 1);
    }

    #[test]
    fn ownership_takeover_is_rejected() {
        let events = vec![
            cordon(1, "e1", "gpu-1", "operator", "manual-1"),
            cordon(2, "e2", "gpu-1", "sentinel", "repair-1"),
        ];
        let report = audit(config(2), &events).unwrap();

        assert_eq!(report.findings[0].rule_id, "CB005");
        assert_eq!(report.final_state[0].owner, "operator");
    }

    #[test]
    fn unauthorized_uncordon_is_rejected() {
        let events = vec![
            cordon(1, "e1", "gpu-1", "operator", "manual-1"),
            uncordon(2, "e2", "gpu-1", "sentinel", "repair-1"),
        ];
        let report = audit(config(2), &events).unwrap();

        assert_eq!(report.findings[0].rule_id, "CB008");
        assert_eq!(report.final_state.len(), 1);
    }

    #[test]
    fn stale_uncordon_is_a_warning() {
        let report = audit(
            config(2),
            &[uncordon(1, "e1", "gpu-1", "sentinel", "repair-1")],
        )
        .unwrap();

        assert_eq!(report.verdict, Verdict::Pass);
        assert_eq!(report.findings[0].rule_id, "CB007");
    }

    #[test]
    fn zero_budget_rejects_controller_but_not_foreign_cordons() {
        let events = vec![
            cordon(1, "e1", "gpu-1", "operator", "manual-1"),
            cordon(2, "e2", "gpu-2", "sentinel", "repair-1"),
        ];
        let report = audit(config(0), &events).unwrap();

        assert_eq!(report.summary.final_foreign, 1);
        assert_eq!(report.summary.final_controlled, 0);
        assert_eq!(report.findings[0].rule_id, "CB006");
    }

    #[test]
    fn jsonl_parser_skips_blanks_and_reports_line_number() {
        let input = b"\n{\"sequence\":1,\"event_id\":\"e1\",\"type\":\"cordon\",\"node\":\"gpu-1\",\"owner\":\"sentinel\",\"operation_id\":\"op-1\"}\nnot-json\n";
        let error = parse_jsonl(Cursor::new(input)).unwrap_err();

        assert!(error.to_string().contains("line 3"));
    }

    #[test]
    fn empty_controller_is_invalid() {
        let error = audit(
            AuditConfig {
                controller: "  ".to_owned(),
                max_standing: 1,
            },
            &[],
        )
        .unwrap_err();

        assert_eq!(error, AuditError::EmptyController);
    }
}

/// Command-line adapter shared with the kit.
pub mod cli;
