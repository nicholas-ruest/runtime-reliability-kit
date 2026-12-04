use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    pub max_lease_ms: u64,
}

impl Policy {
    pub fn validate(&self) -> Result<(), String> {
        if self.max_lease_ms == 0 {
            return Err("max_lease_ms must be greater than zero".to_owned());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Event {
    Grant {
        at: DateTime<Utc>,
        resource: String,
        holder: String,
        token: u64,
        lease_until: DateTime<Utc>,
    },
    Renew {
        at: DateTime<Utc>,
        resource: String,
        holder: String,
        token: u64,
        lease_until: DateTime<Utc>,
    },
    Use {
        at: DateTime<Utc>,
        resource: String,
        holder: String,
        token: u64,
    },
    Release {
        at: DateTime<Utc>,
        resource: String,
        holder: String,
        token: u64,
    },
}

impl Event {
    fn at(&self) -> DateTime<Utc> {
        match self {
            Self::Grant { at, .. }
            | Self::Renew { at, .. }
            | Self::Use { at, .. }
            | Self::Release { at, .. } => *at,
        }
    }

    fn resource(&self) -> &str {
        match self {
            Self::Grant { resource, .. }
            | Self::Renew { resource, .. }
            | Self::Use { resource, .. }
            | Self::Release { resource, .. } => resource,
        }
    }
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Finding {
    pub line: usize,
    pub resource: String,
    pub code: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Report {
    pub valid: bool,
    pub input_sha256: String,
    pub events: usize,
    pub resources: usize,
    pub findings: Vec<Finding>,
}

impl Report {
    pub fn to_text(&self) -> String {
        let verdict = if self.valid { "PASS" } else { "FAIL" };
        let mut out = format!(
            "lease-sentry: {verdict}\nevents: {}\nresources: {}\ninput_sha256: {}\nfindings: {}\n",
            self.events,
            self.resources,
            self.input_sha256,
            self.findings.len()
        );
        for finding in &self.findings {
            let _ = writeln!(
                out,
                "- line {} [{}] {}: {}",
                finding.line, finding.resource, finding.code, finding.message
            );
        }
        out
    }
}

#[derive(Debug, Clone)]
struct Lease {
    holder: String,
    token: u64,
    until: DateTime<Utc>,
}

#[derive(Debug, Default)]
struct ResourceState {
    max_token: Option<u64>,
    active: Option<Lease>,
}

pub fn parse_events(input: &str) -> Result<Vec<(usize, Event)>, String> {
    let mut events = Vec::new();
    for (index, raw) in input.lines().enumerate() {
        let line = index + 1;
        if raw.trim().is_empty() {
            continue;
        }
        let event = serde_json::from_str(raw)
            .map_err(|error| format!("invalid event at line {line}: {error}"))?;
        events.push((line, event));
    }
    if events.is_empty() {
        return Err("event input contains no JSONL records".to_owned());
    }
    Ok(events)
}

pub fn audit(policy: &Policy, input: &str) -> Result<Report, String> {
    policy.validate()?;
    let events = parse_events(input)?;
    let mut states: BTreeMap<String, ResourceState> = BTreeMap::new();
    let mut resources = BTreeSet::new();
    let mut findings = Vec::new();
    let mut previous_at: Option<DateTime<Utc>> = None;

    for (line, event) in &events {
        let at = event.at();
        let resource = event.resource();
        resources.insert(resource.to_owned());
        if resource.trim().is_empty() {
            add_finding(
                &mut findings,
                *line,
                resource,
                "empty_resource",
                "resource must not be empty",
            );
        }
        if previous_at.is_some_and(|previous| at < previous) {
            add_finding(
                &mut findings,
                *line,
                resource,
                "timestamp_regression",
                "event time is earlier than the preceding JSONL record",
            );
        }
        previous_at = Some(at);

        let state = states.entry(resource.to_owned()).or_default();
        match event {
            Event::Grant {
                holder,
                token,
                lease_until,
                ..
            } => audit_grant(
                policy,
                state,
                &mut findings,
                *line,
                resource,
                at,
                holder,
                *token,
                *lease_until,
            ),
            Event::Renew {
                holder,
                token,
                lease_until,
                ..
            } => audit_renew(
                policy,
                state,
                &mut findings,
                *line,
                resource,
                at,
                holder,
                *token,
                *lease_until,
            ),
            Event::Use { holder, token, .. } => {
                audit_use(state, &mut findings, *line, resource, at, holder, *token)
            }
            Event::Release { holder, token, .. } => {
                audit_release(state, &mut findings, *line, resource, at, holder, *token)
            }
        }
    }

    Ok(Report {
        valid: findings.is_empty(),
        input_sha256: hex_sha256(input.as_bytes()),
        events: events.len(),
        resources: resources.len(),
        findings,
    })
}

#[allow(clippy::too_many_arguments)]
fn audit_grant(
    policy: &Policy,
    state: &mut ResourceState,
    findings: &mut Vec<Finding>,
    line: usize,
    resource: &str,
    at: DateTime<Utc>,
    holder: &str,
    token: u64,
    lease_until: DateTime<Utc>,
) {
    check_holder(findings, line, resource, holder);
    let interval_valid = check_interval(policy, findings, line, resource, at, lease_until, "grant");
    let token_valid = match state.max_token {
        Some(previous) if token <= previous => {
            add_finding(
                findings,
                line,
                resource,
                "non_monotonic_token",
                format!("grant token {token} must be greater than prior maximum {previous}"),
            );
            false
        }
        _ => true,
    };
    if let Some(active) = &state.active {
        if at < active.until {
            add_finding(
                findings,
                line,
                resource,
                "overlapping_grant",
                format!(
                    "new grant overlaps token {} held by {} until {}",
                    active.token,
                    active.holder,
                    active.until.to_rfc3339()
                ),
            );
        }
    }
    state.max_token = Some(state.max_token.map_or(token, |prior| prior.max(token)));
    if interval_valid && token_valid && !holder.trim().is_empty() {
        state.active = Some(Lease {
            holder: holder.to_owned(),
            token,
            until: lease_until,
        });
    }
}

#[allow(clippy::too_many_arguments)]
fn audit_renew(
    policy: &Policy,
    state: &mut ResourceState,
    findings: &mut Vec<Finding>,
    line: usize,
    resource: &str,
    at: DateTime<Utc>,
    holder: &str,
    token: u64,
    lease_until: DateTime<Utc>,
) {
    check_holder(findings, line, resource, holder);
    let interval_valid =
        check_interval(policy, findings, line, resource, at, lease_until, "renewal");
    let Some(active) = state.active.as_mut() else {
        add_finding(
            findings,
            line,
            resource,
            "renew_without_grant",
            "renewal has no active lease",
        );
        return;
    };
    if token != active.token || holder != active.holder {
        add_finding(
            findings,
            line,
            resource,
            "stale_renewal",
            format!(
                "renewal by {holder} with token {token} does not match active holder {} token {}",
                active.holder, active.token
            ),
        );
        return;
    }
    if at >= active.until {
        add_finding(
            findings,
            line,
            resource,
            "renew_after_expiry",
            format!("lease expired at {}", active.until.to_rfc3339()),
        );
        return;
    }
    if lease_until <= active.until {
        add_finding(
            findings,
            line,
            resource,
            "non_extending_renewal",
            format!("renewal must extend beyond {}", active.until.to_rfc3339()),
        );
        return;
    }
    if interval_valid {
        active.until = lease_until;
    }
}

#[allow(clippy::too_many_arguments)]
fn audit_use(
    state: &ResourceState,
    findings: &mut Vec<Finding>,
    line: usize,
    resource: &str,
    at: DateTime<Utc>,
    holder: &str,
    token: u64,
) {
    check_holder(findings, line, resource, holder);
    let Some(active) = &state.active else {
        add_finding(
            findings,
            line,
            resource,
            "use_without_lease",
            "resource use has no active lease",
        );
        return;
    };
    if token != active.token {
        add_finding(
            findings,
            line,
            resource,
            "stale_token",
            format!(
                "use token {token} does not match active fencing token {}",
                active.token
            ),
        );
    }
    if holder != active.holder {
        add_finding(
            findings,
            line,
            resource,
            "wrong_holder",
            format!(
                "use by {holder} does not match active holder {}",
                active.holder
            ),
        );
    }
    if at >= active.until {
        add_finding(
            findings,
            line,
            resource,
            "use_after_expiry",
            format!("lease expired at {}", active.until.to_rfc3339()),
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn audit_release(
    state: &mut ResourceState,
    findings: &mut Vec<Finding>,
    line: usize,
    resource: &str,
    at: DateTime<Utc>,
    holder: &str,
    token: u64,
) {
    check_holder(findings, line, resource, holder);
    let Some(active) = &state.active else {
        add_finding(
            findings,
            line,
            resource,
            "release_without_lease",
            "release has no active lease",
        );
        return;
    };
    if token != active.token || holder != active.holder {
        add_finding(
            findings,
            line,
            resource,
            "stale_release",
            format!(
                "release by {holder} with token {token} does not match active holder {} token {}",
                active.holder, active.token
            ),
        );
        return;
    }
    if at >= active.until {
        add_finding(
            findings,
            line,
            resource,
            "release_after_expiry",
            format!("lease expired at {}", active.until.to_rfc3339()),
        );
    }
    state.active = None;
}

fn check_holder(findings: &mut Vec<Finding>, line: usize, resource: &str, holder: &str) {
    if holder.trim().is_empty() {
        add_finding(
            findings,
            line,
            resource,
            "empty_holder",
            "holder must not be empty",
        );
    }
}

fn check_interval(
    policy: &Policy,
    findings: &mut Vec<Finding>,
    line: usize,
    resource: &str,
    at: DateTime<Utc>,
    lease_until: DateTime<Utc>,
    label: &str,
) -> bool {
    if lease_until <= at {
        add_finding(
            findings,
            line,
            resource,
            "invalid_lease_interval",
            format!("{label} expiry must be later than event time"),
        );
        return false;
    }
    let duration = lease_until.signed_duration_since(at);
    let Ok(duration_ms) = u64::try_from(duration.num_milliseconds()) else {
        add_finding(
            findings,
            line,
            resource,
            "invalid_lease_interval",
            format!("{label} duration cannot be represented in milliseconds"),
        );
        return false;
    };
    if duration_ms > policy.max_lease_ms {
        add_finding(
            findings,
            line,
            resource,
            "lease_too_long",
            format!(
                "{label} duration {duration_ms}ms exceeds policy maximum {}ms",
                policy.max_lease_ms
            ),
        );
        return false;
    }
    true
}

fn add_finding(
    findings: &mut Vec<Finding>,
    line: usize,
    resource: &str,
    code: &str,
    message: impl Into<String>,
) {
    findings.push(Finding {
        line,
        resource: resource.to_owned(),
        code: code.to_owned(),
        message: message.into(),
    });
}

fn hex_sha256(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(digest.len() * 2);
    for byte in digest {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const POLICY: Policy = Policy {
        max_lease_ms: 10_000,
    };

    fn run(lines: &[&str]) -> Report {
        audit(&POLICY, &lines.join("\n")).expect("audit should parse")
    }

    #[test]
    fn accepts_grant_use_renew_release() {
        let report = run(&[
            r#"{"kind":"grant","at":"2026-01-01T00:00:00Z","resource":"r","holder":"a","token":1,"lease_until":"2026-01-01T00:00:05Z"}"#,
            r#"{"kind":"use","at":"2026-01-01T00:00:01Z","resource":"r","holder":"a","token":1}"#,
            r#"{"kind":"renew","at":"2026-01-01T00:00:02Z","resource":"r","holder":"a","token":1,"lease_until":"2026-01-01T00:00:08Z"}"#,
            r#"{"kind":"release","at":"2026-01-01T00:00:07Z","resource":"r","holder":"a","token":1}"#,
        ]);
        assert!(report.valid, "{:?}", report.findings);
    }

    #[test]
    fn rejects_stale_use_after_takeover() {
        let report = run(&[
            r#"{"kind":"grant","at":"2026-01-01T00:00:00Z","resource":"r","holder":"a","token":1,"lease_until":"2026-01-01T00:00:01Z"}"#,
            r#"{"kind":"grant","at":"2026-01-01T00:00:02Z","resource":"r","holder":"b","token":2,"lease_until":"2026-01-01T00:00:04Z"}"#,
            r#"{"kind":"use","at":"2026-01-01T00:00:03Z","resource":"r","holder":"a","token":1}"#,
        ]);
        let codes: Vec<_> = report.findings.iter().map(|f| f.code.as_str()).collect();
        assert!(codes.contains(&"stale_token"));
        assert!(codes.contains(&"wrong_holder"));
    }

    #[test]
    fn rejects_overlapping_grants() {
        let report = run(&[
            r#"{"kind":"grant","at":"2026-01-01T00:00:00Z","resource":"r","holder":"a","token":4,"lease_until":"2026-01-01T00:00:05Z"}"#,
            r#"{"kind":"grant","at":"2026-01-01T00:00:02Z","resource":"r","holder":"b","token":5,"lease_until":"2026-01-01T00:00:06Z"}"#,
        ]);
        assert!(report
            .findings
            .iter()
            .any(|f| f.code == "overlapping_grant"));
    }

    #[test]
    fn rejects_reused_token() {
        let report = run(&[
            r#"{"kind":"grant","at":"2026-01-01T00:00:00Z","resource":"r","holder":"a","token":8,"lease_until":"2026-01-01T00:00:01Z"}"#,
            r#"{"kind":"grant","at":"2026-01-01T00:00:02Z","resource":"r","holder":"b","token":8,"lease_until":"2026-01-01T00:00:03Z"}"#,
        ]);
        assert!(report
            .findings
            .iter()
            .any(|f| f.code == "non_monotonic_token"));
    }

    #[test]
    fn rejects_late_renewal() {
        let report = run(&[
            r#"{"kind":"grant","at":"2026-01-01T00:00:00Z","resource":"r","holder":"a","token":1,"lease_until":"2026-01-01T00:00:02Z"}"#,
            r#"{"kind":"renew","at":"2026-01-01T00:00:02Z","resource":"r","holder":"a","token":1,"lease_until":"2026-01-01T00:00:04Z"}"#,
        ]);
        assert!(report
            .findings
            .iter()
            .any(|f| f.code == "renew_after_expiry"));
    }

    #[test]
    fn rejects_use_at_expiry_boundary() {
        let report = run(&[
            r#"{"kind":"grant","at":"2026-01-01T00:00:00Z","resource":"r","holder":"a","token":1,"lease_until":"2026-01-01T00:00:02Z"}"#,
            r#"{"kind":"use","at":"2026-01-01T00:00:02Z","resource":"r","holder":"a","token":1}"#,
        ]);
        assert!(report.findings.iter().any(|f| f.code == "use_after_expiry"));
    }

    #[test]
    fn rejects_timestamp_regression() {
        let report = run(&[
            r#"{"kind":"grant","at":"2026-01-01T00:00:02Z","resource":"r","holder":"a","token":1,"lease_until":"2026-01-01T00:00:03Z"}"#,
            r#"{"kind":"use","at":"2026-01-01T00:00:01Z","resource":"r","holder":"a","token":1}"#,
        ]);
        assert!(report
            .findings
            .iter()
            .any(|f| f.code == "timestamp_regression"));
    }

    #[test]
    fn rejects_unknown_event_fields() {
        let error = audit(
            &POLICY,
            r#"{"kind":"use","at":"2026-01-01T00:00:01Z","resource":"r","holder":"a","token":1,"surprise":true}"#,
        )
        .expect_err("unknown field must fail closed");
        assert!(error.contains("unknown field"));
    }
}

/// Command-line adapter shared with the kit.
pub mod cli;
