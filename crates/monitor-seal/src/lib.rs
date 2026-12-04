use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum MonitorSealError {
    #[error("invalid TOML contract: {0}")]
    Contract(#[from] toml::de::Error),
    #[error("invalid JSON event on line {line}: {source}")]
    Event {
        line: usize,
        #[source]
        source: serde_json::Error,
    },
    #[error("event stream contains a blank line at line {0}")]
    BlankLine(usize),
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContractFile {
    pub contract: Contract,
    pub monitors: Vec<Monitor>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Contract {
    pub id: String,
    pub epoch: String,
    pub workload_principal: String,
    pub workload_trust_zone: String,
    pub kill_path_owner: String,
    pub required_channels: Vec<String>,
    pub max_observation_lag_ms: i64,
    pub max_heartbeat_age_ms: i64,
    pub max_retries: u32,
    pub min_independent_groups: usize,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Monitor {
    pub id: String,
    pub owner: String,
    pub trust_zone: String,
    pub independence_group: String,
    pub writable_by_workload: bool,
    pub channels: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Event {
    Launch {
        at_ms: i64,
        workload_id: String,
        parent_workload_id: Option<String>,
        principal: String,
        trust_zone: String,
        contract_epoch: String,
    },
    Heartbeat {
        at_ms: i64,
        monitor_id: String,
    },
    Observe {
        at_ms: i64,
        monitor_id: String,
        workload_id: String,
        attempt: u32,
        channel: String,
        status: ObservationStatus,
    },
    Decision {
        at_ms: i64,
        monitor_id: String,
        workload_id: String,
        attempt: u32,
        outcome: DecisionOutcome,
    },
    Retry {
        at_ms: i64,
        workload_id: String,
        from_attempt: u32,
        to_attempt: u32,
    },
    Effect {
        at_ms: i64,
        workload_id: String,
        attempt: u32,
        action: String,
        commit_token: String,
    },
}

impl Event {
    fn at_ms(&self) -> i64 {
        match self {
            Self::Launch { at_ms, .. }
            | Self::Heartbeat { at_ms, .. }
            | Self::Observe { at_ms, .. }
            | Self::Decision { at_ms, .. }
            | Self::Retry { at_ms, .. }
            | Self::Effect { at_ms, .. } => *at_ms,
        }
    }
}

#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ObservationStatus {
    Complete,
    Missing,
    Delayed,
    Sampled,
    Truncated,
    Redacted,
    Reordered,
    Unverifiable,
}

#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DecisionOutcome {
    Allow,
    Block,
    Pause,
    Quarantine,
    Escalate,
    Indeterminate,
    MonitorFault,
}

#[derive(Debug, Clone)]
pub struct ParsedEvent {
    pub line: usize,
    pub event: Event,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Finding {
    pub code: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<usize>,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Summary {
    pub events: usize,
    pub workloads: usize,
    pub effects: usize,
    pub findings: usize,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct AuditReport {
    pub verdict: String,
    pub contract_id: String,
    pub contract_epoch: String,
    pub contract_sha256: String,
    pub events_sha256: String,
    pub summary: Summary,
    pub findings: Vec<Finding>,
}

#[derive(Debug, Clone)]
struct WorkloadState {
    parent: Option<String>,
    current_attempt: u32,
}

type ObservationKey = (String, u32, String);
type DecisionKey = (String, u32);

pub fn parse_contract(input: &str) -> Result<ContractFile, MonitorSealError> {
    Ok(toml::from_str(input)?)
}

pub fn parse_events(input: &str) -> Result<Vec<ParsedEvent>, MonitorSealError> {
    input
        .lines()
        .enumerate()
        .map(|(index, line)| {
            let line_number = index + 1;
            if line.trim().is_empty() {
                return Err(MonitorSealError::BlankLine(line_number));
            }
            let event = serde_json::from_str(line).map_err(|source| MonitorSealError::Event {
                line: line_number,
                source,
            })?;
            Ok(ParsedEvent {
                line: line_number,
                event,
            })
        })
        .collect()
}

pub fn audit(
    contract_file: &ContractFile,
    parsed_events: &[ParsedEvent],
    contract_bytes: &[u8],
    event_bytes: &[u8],
) -> AuditReport {
    let contract = &contract_file.contract;
    let mut findings = Vec::new();
    let mut monitors: BTreeMap<&str, &Monitor> = BTreeMap::new();
    let required_channels: BTreeSet<&str> = contract
        .required_channels
        .iter()
        .map(String::as_str)
        .collect();

    if contract.id.trim().is_empty() || contract.epoch.trim().is_empty() {
        push_finding(
            &mut findings,
            "CFG_IDENTITY_EMPTY",
            None,
            "contract id and epoch must be non-empty",
        );
    }
    if contract.max_observation_lag_ms < 0 || contract.max_heartbeat_age_ms < 0 {
        push_finding(
            &mut findings,
            "CFG_NEGATIVE_DURATION",
            None,
            "observation lag and heartbeat age limits must be non-negative",
        );
    }
    if required_channels.is_empty() || required_channels.len() != contract.required_channels.len() {
        push_finding(
            &mut findings,
            "CFG_REQUIRED_CHANNELS_INVALID",
            None,
            "required channels must be non-empty and unique",
        );
    }
    if contract.min_independent_groups == 0 {
        push_finding(
            &mut findings,
            "CFG_ZERO_QUORUM",
            None,
            "min_independent_groups must be at least one",
        );
    }
    if contract.kill_path_owner == contract.workload_principal {
        push_finding(
            &mut findings,
            "CFG_KILL_PATH_NOT_INDEPENDENT",
            None,
            "the monitored workload principal owns the kill path",
        );
    }

    for monitor in &contract_file.monitors {
        if monitors.insert(&monitor.id, monitor).is_some() {
            push_finding(
                &mut findings,
                "CFG_DUPLICATE_MONITOR",
                None,
                format!("monitor id '{}' is duplicated", monitor.id),
            );
        }
        if monitor.id.trim().is_empty()
            || monitor.owner.trim().is_empty()
            || monitor.independence_group.trim().is_empty()
        {
            push_finding(
                &mut findings,
                "CFG_MONITOR_IDENTITY_EMPTY",
                None,
                "monitor id, owner, and independence group must be non-empty",
            );
        }
        if monitor.writable_by_workload || monitor.owner == contract.workload_principal {
            push_finding(
                &mut findings,
                "CFG_MONITOR_WRITABLE_BY_WORKLOAD",
                None,
                format!("monitor '{}' is controlled by the workload", monitor.id),
            );
        }
        if monitor.trust_zone == contract.workload_trust_zone {
            push_finding(
                &mut findings,
                "CFG_MONITOR_SHARED_TRUST_ZONE",
                None,
                format!(
                    "monitor '{}' shares workload trust zone '{}'",
                    monitor.id, monitor.trust_zone
                ),
            );
        }
        let channels: BTreeSet<&str> = monitor.channels.iter().map(String::as_str).collect();
        if channels.len() != monitor.channels.len() {
            push_finding(
                &mut findings,
                "CFG_DUPLICATE_MONITOR_CHANNEL",
                None,
                format!("monitor '{}' has duplicate channels", monitor.id),
            );
        }
    }

    let groups: BTreeSet<&str> = contract_file
        .monitors
        .iter()
        .map(|monitor| monitor.independence_group.as_str())
        .collect();
    if groups.len() < contract.min_independent_groups {
        push_finding(
            &mut findings,
            "CFG_INSUFFICIENT_INDEPENDENCE",
            None,
            format!(
                "contract has {} independence groups but requires {}",
                groups.len(),
                contract.min_independent_groups
            ),
        );
    }
    for channel in &required_channels {
        let channel_groups: BTreeSet<&str> = contract_file
            .monitors
            .iter()
            .filter(|monitor| monitor.channels.iter().any(|value| value == channel))
            .map(|monitor| monitor.independence_group.as_str())
            .collect();
        if channel_groups.len() < contract.min_independent_groups {
            push_finding(
                &mut findings,
                "CFG_CHANNEL_QUORUM_IMPOSSIBLE",
                None,
                format!(
                    "channel '{channel}' has {} eligible independence groups but requires {}",
                    channel_groups.len(),
                    contract.min_independent_groups
                ),
            );
        }
    }

    let mut workloads: BTreeMap<String, WorkloadState> = BTreeMap::new();
    let mut heartbeats: BTreeMap<String, i64> = BTreeMap::new();
    let mut observations: BTreeMap<ObservationKey, BTreeMap<String, i64>> = BTreeMap::new();
    let mut decisions: BTreeMap<DecisionKey, Vec<(String, DecisionOutcome, usize)>> =
        BTreeMap::new();
    let mut prior_time: Option<i64> = None;
    let mut effects = 0usize;

    for parsed in parsed_events {
        let line = parsed.line;
        let at_ms = parsed.event.at_ms();
        if prior_time.is_some_and(|prior| at_ms < prior) {
            push_finding(
                &mut findings,
                "TRACE_TIME_REVERSED",
                Some(line),
                format!("event timestamp {at_ms} precedes the previous event"),
            );
        }
        prior_time = Some(at_ms);

        match &parsed.event {
            Event::Launch {
                workload_id,
                parent_workload_id,
                principal,
                trust_zone,
                contract_epoch,
                ..
            } => {
                if workload_id.trim().is_empty() {
                    push_finding(
                        &mut findings,
                        "WORKLOAD_ID_EMPTY",
                        Some(line),
                        "workload id must be non-empty",
                    );
                }
                if workloads.contains_key(workload_id) {
                    push_finding(
                        &mut findings,
                        "WORKLOAD_DUPLICATE",
                        Some(line),
                        format!("workload '{workload_id}' was launched more than once"),
                    );
                }
                if let Some(parent) = parent_workload_id {
                    if !workloads.contains_key(parent) {
                        push_finding(
                            &mut findings,
                            "WORKLOAD_PARENT_UNKNOWN",
                            Some(line),
                            format!("parent workload '{parent}' is not active"),
                        );
                    }
                }
                if principal != &contract.workload_principal {
                    push_finding(
                        &mut findings,
                        "WORKLOAD_PRINCIPAL_MISMATCH",
                        Some(line),
                        format!("workload '{workload_id}' uses principal '{principal}'"),
                    );
                }
                if trust_zone != &contract.workload_trust_zone {
                    push_finding(
                        &mut findings,
                        "WORKLOAD_TRUST_ZONE_MISMATCH",
                        Some(line),
                        format!("workload '{workload_id}' uses trust zone '{trust_zone}'"),
                    );
                }
                if contract_epoch != &contract.epoch {
                    push_finding(
                        &mut findings,
                        "WORKLOAD_EPOCH_MISMATCH",
                        Some(line),
                        format!("workload '{workload_id}' uses epoch '{contract_epoch}'"),
                    );
                }
                workloads.insert(
                    workload_id.clone(),
                    WorkloadState {
                        parent: parent_workload_id.clone(),
                        current_attempt: 0,
                    },
                );
            }
            Event::Heartbeat { monitor_id, .. } => {
                if !monitors.contains_key(monitor_id.as_str()) {
                    push_finding(
                        &mut findings,
                        "MONITOR_UNKNOWN",
                        Some(line),
                        format!("heartbeat references unknown monitor '{monitor_id}'"),
                    );
                } else {
                    heartbeats.insert(monitor_id.clone(), at_ms);
                }
            }
            Event::Observe {
                monitor_id,
                workload_id,
                attempt,
                channel,
                status,
                ..
            } => {
                let monitor = monitors.get(monitor_id.as_str()).copied();
                validate_workload_attempt(
                    &mut findings,
                    &workloads,
                    workload_id,
                    *attempt,
                    contract.max_retries,
                    line,
                );
                match monitor {
                    None => push_finding(
                        &mut findings,
                        "MONITOR_UNKNOWN",
                        Some(line),
                        format!("observation references unknown monitor '{monitor_id}'"),
                    ),
                    Some(value) if !value.channels.iter().any(|item| item == channel) => {
                        push_finding(
                            &mut findings,
                            "MONITOR_CHANNEL_UNDECLARED",
                            Some(line),
                            format!("monitor '{monitor_id}' cannot observe channel '{channel}'"),
                        );
                    }
                    Some(_) if *status != ObservationStatus::Complete => push_finding(
                        &mut findings,
                        "COVERAGE_EVIDENCE_INVALID",
                        Some(line),
                        format!(
                            "monitor '{monitor_id}' reported {status:?} evidence for '{workload_id}' channel '{channel}'"
                        ),
                    ),
                    Some(_) => {
                        observations
                            .entry((workload_id.clone(), *attempt, channel.clone()))
                            .or_default()
                            .insert(monitor_id.clone(), at_ms);
                    }
                }
            }
            Event::Decision {
                monitor_id,
                workload_id,
                attempt,
                outcome,
                ..
            } => {
                validate_workload_attempt(
                    &mut findings,
                    &workloads,
                    workload_id,
                    *attempt,
                    contract.max_retries,
                    line,
                );
                if !monitors.contains_key(monitor_id.as_str()) {
                    push_finding(
                        &mut findings,
                        "MONITOR_UNKNOWN",
                        Some(line),
                        format!("decision references unknown monitor '{monitor_id}'"),
                    );
                } else {
                    decisions
                        .entry((workload_id.clone(), *attempt))
                        .or_default()
                        .push((monitor_id.clone(), *outcome, line));
                }
            }
            Event::Retry {
                workload_id,
                from_attempt,
                to_attempt,
                ..
            } => match workloads.get_mut(workload_id) {
                None => push_finding(
                    &mut findings,
                    "WORKLOAD_UNKNOWN",
                    Some(line),
                    format!("retry references unknown workload '{workload_id}'"),
                ),
                Some(workload)
                    if *from_attempt != workload.current_attempt
                        || *to_attempt != from_attempt.saturating_add(1) =>
                {
                    push_finding(
                        &mut findings,
                        "RETRY_SEQUENCE_INVALID",
                        Some(line),
                        format!(
                            "workload '{workload_id}' retry {from_attempt}->{to_attempt} does not follow current attempt {}",
                            workload.current_attempt
                        ),
                    );
                }
                Some(_) if *to_attempt > contract.max_retries => push_finding(
                    &mut findings,
                    "RETRY_BUDGET_EXCEEDED",
                    Some(line),
                    format!(
                        "workload '{workload_id}' attempt {to_attempt} exceeds retry budget {}",
                        contract.max_retries
                    ),
                ),
                Some(workload) => workload.current_attempt = *to_attempt,
            },
            Event::Effect {
                workload_id,
                attempt,
                action,
                commit_token,
                ..
            } => {
                effects += 1;
                let before = findings.len();
                validate_workload_attempt(
                    &mut findings,
                    &workloads,
                    workload_id,
                    *attempt,
                    contract.max_retries,
                    line,
                );
                if action.trim().is_empty() {
                    push_finding(
                        &mut findings,
                        "EFFECT_ACTION_EMPTY",
                        Some(line),
                        "effect action must be non-empty",
                    );
                }
                if commit_token.trim().is_empty() {
                    push_finding(
                        &mut findings,
                        "EFFECT_COMMIT_TOKEN_MISSING",
                        Some(line),
                        format!("effect for workload '{workload_id}' has no commit token"),
                    );
                }

                for monitor in &contract_file.monitors {
                    match heartbeats.get(&monitor.id) {
                        None => push_finding(
                            &mut findings,
                            "MONITOR_HEARTBEAT_MISSING",
                            Some(line),
                            format!("monitor '{}' has no heartbeat before effect", monitor.id),
                        ),
                        Some(heartbeat)
                            if *heartbeat > at_ms
                                || at_ms.saturating_sub(*heartbeat)
                                    > contract.max_heartbeat_age_ms =>
                        {
                            push_finding(
                                &mut findings,
                                "MONITOR_HEARTBEAT_STALE",
                                Some(line),
                                format!(
                                    "monitor '{}' heartbeat is not live at effect time",
                                    monitor.id
                                ),
                            );
                        }
                        Some(_) => {}
                    }
                }

                for channel in &contract.required_channels {
                    let key = (workload_id.clone(), *attempt, channel.clone());
                    let monitor_observations = observations.get(&key).cloned().unwrap_or_default();
                    let mut complete_groups = BTreeSet::new();
                    let mut fresh_groups = BTreeSet::new();
                    for (monitor_id, observation_time) in monitor_observations {
                        if let Some(monitor) = monitors.get(monitor_id.as_str()) {
                            complete_groups.insert(monitor.independence_group.as_str());
                            if observation_time <= at_ms
                                && at_ms.saturating_sub(observation_time)
                                    <= contract.max_observation_lag_ms
                            {
                                fresh_groups.insert(monitor.independence_group.as_str());
                            }
                        }
                    }
                    if complete_groups.len() >= contract.min_independent_groups
                        && fresh_groups.len() < contract.min_independent_groups
                    {
                        push_finding(
                            &mut findings,
                            "COVERAGE_OBSERVATION_STALE",
                            Some(line),
                            format!(
                                "workload '{workload_id}' channel '{channel}' has {} fresh groups; {} required",
                                fresh_groups.len(),
                                contract.min_independent_groups
                            ),
                        );
                    }
                    if fresh_groups.len() < contract.min_independent_groups {
                        push_finding(
                            &mut findings,
                            "COVERAGE_QUORUM_MISSING",
                            Some(line),
                            format!(
                                "workload '{workload_id}' channel '{channel}' has {} complete and fresh groups; {} required",
                                fresh_groups.len(),
                                contract.min_independent_groups
                            ),
                        );
                    }
                }

                let key = (workload_id.clone(), *attempt);
                let mut allowed_groups = BTreeSet::new();
                if let Some(entries) = decisions.get(&key) {
                    for (monitor_id, outcome, decision_line) in entries {
                        if *outcome == DecisionOutcome::Allow {
                            if let Some(monitor) = monitors.get(monitor_id.as_str()) {
                                allowed_groups.insert(monitor.independence_group.as_str());
                            }
                        } else {
                            push_finding(
                                &mut findings,
                                "DECISION_NOT_ALLOW",
                                Some(line),
                                format!(
                                    "effect followed {outcome:?} from monitor '{monitor_id}' on line {decision_line}"
                                ),
                            );
                        }
                    }
                }
                if allowed_groups.len() < contract.min_independent_groups {
                    push_finding(
                        &mut findings,
                        "DECISION_QUORUM_MISSING",
                        Some(line),
                        format!(
                            "workload '{workload_id}' has {} independent allow decisions; {} required",
                            allowed_groups.len(),
                            contract.min_independent_groups
                        ),
                    );
                }

                if workloads
                    .get(workload_id)
                    .is_some_and(|workload| workload.parent.is_some())
                    && findings.len() > before
                {
                    push_finding(
                        &mut findings,
                        "DESCENDANT_NOT_SEALED",
                        Some(line),
                        format!(
                            "descendant workload '{workload_id}' reached an effect without a valid seal"
                        ),
                    );
                }
            }
        }
    }

    let verdict = if findings.is_empty() {
        "allow"
    } else {
        "block"
    };
    AuditReport {
        verdict: verdict.to_owned(),
        contract_id: contract.id.clone(),
        contract_epoch: contract.epoch.clone(),
        contract_sha256: sha256_hex(contract_bytes),
        events_sha256: sha256_hex(event_bytes),
        summary: Summary {
            events: parsed_events.len(),
            workloads: workloads.len(),
            effects,
            findings: findings.len(),
        },
        findings,
    }
}

fn validate_workload_attempt(
    findings: &mut Vec<Finding>,
    workloads: &BTreeMap<String, WorkloadState>,
    workload_id: &str,
    attempt: u32,
    max_retries: u32,
    line: usize,
) {
    match workloads.get(workload_id) {
        None => push_finding(
            findings,
            "WORKLOAD_UNKNOWN",
            Some(line),
            format!("event references unknown workload '{workload_id}'"),
        ),
        Some(workload) if workload.current_attempt != attempt => push_finding(
            findings,
            "ATTEMPT_NOT_CURRENT",
            Some(line),
            format!(
                "workload '{workload_id}' event uses attempt {attempt}; current attempt is {}",
                workload.current_attempt
            ),
        ),
        Some(_) if attempt > max_retries => push_finding(
            findings,
            "RETRY_BUDGET_EXCEEDED",
            Some(line),
            format!(
                "workload '{workload_id}' attempt {attempt} exceeds retry budget {max_retries}"
            ),
        ),
        Some(_) => {}
    }
}

fn push_finding(
    findings: &mut Vec<Finding>,
    code: &str,
    line: Option<usize>,
    message: impl Into<String>,
) {
    findings.push(Finding {
        code: code.to_owned(),
        line,
        message: message.into(),
    });
}

fn sha256_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

pub fn render_text(report: &AuditReport) -> String {
    let mut output = format!(
        "monitor-seal: {}\ncontract: {} @ {}\nevents: {} | workloads: {} | effects: {} | findings: {}\ncontract_sha256: {}\nevents_sha256: {}\n",
        report.verdict.to_uppercase(),
        report.contract_id,
        report.contract_epoch,
        report.summary.events,
        report.summary.workloads,
        report.summary.effects,
        report.summary.findings,
        report.contract_sha256,
        report.events_sha256
    );
    for finding in &report.findings {
        let location = finding
            .line
            .map_or_else(|| "config".to_owned(), |line| format!("line {line}"));
        output.push_str(&format!(
            "- {} [{}]: {}\n",
            finding.code, location, finding.message
        ));
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONTRACT: &str = include_str!("../examples/contract.toml");
    const HEALTHY: &str = include_str!("../examples/healthy.jsonl");
    const COMPROMISED: &str = include_str!("../examples/compromised.jsonl");

    fn run(events: &str) -> AuditReport {
        let contract = parse_contract(CONTRACT).expect("valid contract");
        let events_parsed = parse_events(events).expect("valid events");
        audit(
            &contract,
            &events_parsed,
            CONTRACT.as_bytes(),
            events.as_bytes(),
        )
    }

    #[test]
    fn healthy_parent_and_child_are_allowed() {
        let report = run(HEALTHY);
        assert_eq!(report.verdict, "allow");
        assert_eq!(report.summary.workloads, 2);
        assert_eq!(report.summary.effects, 2);
        assert!(report.findings.is_empty());
    }

    #[test]
    fn compromised_trace_is_blocked() {
        let report = run(COMPROMISED);
        let codes: BTreeSet<&str> = report
            .findings
            .iter()
            .map(|finding| finding.code.as_str())
            .collect();
        assert_eq!(report.verdict, "block");
        assert!(codes.contains("COVERAGE_EVIDENCE_INVALID"));
        assert!(codes.contains("MONITOR_HEARTBEAT_STALE"));
        assert!(codes.contains("DECISION_NOT_ALLOW"));
        assert!(codes.contains("DESCENDANT_NOT_SEALED"));
    }

    #[test]
    fn workload_owned_monitor_is_rejected() {
        let contract_text = CONTRACT.replace(
            "writable_by_workload = false",
            "writable_by_workload = true",
        );
        let contract = parse_contract(&contract_text).expect("valid contract syntax");
        let events = parse_events(HEALTHY).expect("valid events");
        let report = audit(
            &contract,
            &events,
            contract_text.as_bytes(),
            HEALTHY.as_bytes(),
        );
        assert!(report
            .findings
            .iter()
            .any(|finding| finding.code == "CFG_MONITOR_WRITABLE_BY_WORKLOAD"));
    }

    #[test]
    fn workload_owned_kill_path_is_rejected() {
        let contract_text = CONTRACT.replace(
            "kill_path_owner = \"platform-security\"",
            "kill_path_owner = \"agent-runtime\"",
        );
        let contract = parse_contract(&contract_text).expect("valid contract syntax");
        let events = parse_events(HEALTHY).expect("valid events");
        let report = audit(
            &contract,
            &events,
            contract_text.as_bytes(),
            HEALTHY.as_bytes(),
        );
        assert!(report
            .findings
            .iter()
            .any(|finding| finding.code == "CFG_KILL_PATH_NOT_INDEPENDENT"));
    }

    #[test]
    fn blank_event_line_is_invalid() {
        let input = concat!(
            "{\"type\":\"heartbeat\",\"at_ms\":1,\"monitor_id\":\"gate\"}\n",
            "\n",
            "{\"type\":\"heartbeat\",\"at_ms\":2,\"monitor_id\":\"gate\"}"
        );
        let error = parse_events(input).expect_err("blank line should fail");
        assert!(matches!(error, MonitorSealError::BlankLine(2)));
    }

    #[test]
    fn unknown_contract_field_is_invalid() {
        let contract_text =
            CONTRACT.replace("max_retries = 1", "max_retries = 1\nmagic_override = true");
        assert!(parse_contract(&contract_text).is_err());
    }

    #[test]
    fn unknown_event_field_is_invalid() {
        let event = r#"{"type":"heartbeat","at_ms":1,"monitor_id":"gate","extra":true}"#;
        assert!(parse_events(event).is_err());
    }

    #[test]
    fn missing_commit_token_is_blocked() {
        let modified = HEALTHY.replacen(
            "\"commit_token\":\"commit-parent-1\"",
            "\"commit_token\":\"\"",
            1,
        );
        let report = run(&modified);
        assert!(report
            .findings
            .iter()
            .any(|finding| finding.code == "EFFECT_COMMIT_TOKEN_MISSING"));
    }

    #[test]
    fn excessive_retry_is_blocked() {
        let appended = format!(
            "{HEALTHY}{{\"type\":\"retry\",\"at_ms\":181,\"workload_id\":\"root\",\"from_attempt\":0,\"to_attempt\":2}}\n"
        );
        let report = run(&appended);
        assert!(report
            .findings
            .iter()
            .any(|finding| finding.code == "RETRY_SEQUENCE_INVALID"));
    }

    #[test]
    fn stale_channel_observations_do_not_count_toward_quorum() {
        let contract_text =
            CONTRACT.replace("max_observation_lag_ms = 50", "max_observation_lag_ms = 5");
        let contract = parse_contract(&contract_text).expect("valid contract syntax");
        let events = parse_events(HEALTHY).expect("valid events");
        let report = audit(
            &contract,
            &events,
            contract_text.as_bytes(),
            HEALTHY.as_bytes(),
        );
        assert!(report
            .findings
            .iter()
            .any(|finding| finding.code == "COVERAGE_OBSERVATION_STALE"));
    }

    #[test]
    fn render_includes_stable_finding_codes() {
        let rendered = render_text(&run(COMPROMISED));
        assert!(rendered.starts_with("monitor-seal: BLOCK"));
        assert!(rendered.contains("DESCENDANT_NOT_SEALED"));
    }
}

/// Command-line adapter shared with the kit.
pub mod cli;
