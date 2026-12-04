# monitor-seal

`monitor-seal` is a fail-closed Rust CLI for proving that required monitoring was independent, live, descendant-complete, and authorizing **before** a recorded side effect occurred.

It audits a strict TOML monitor-authority contract against a JSONL execution trace. A side effect is allowed only when every required channel has complete evidence from the configured number of independent monitor groups, each monitor is live, the current workload and contract epoch match, and a quorum issued `allow`. `block`, `pause`, `quarantine`, `escalate`, `indeterminate`, or `monitor_fault` can never silently become authorization.

## Why

An agent can appear monitored while a child workload, retry, alert sink, policy epoch, or side-effect path is not. `monitor-seal` turns those gaps into stable machine-readable findings and a non-zero CI exit code.

It does not run a monitor or authorize real effects. It verifies declared evidence after the fact or in a pre-commit trace pipeline.

## Install

```console
cargo install --path .
```

Rust 1.85 or newer is supported.

## Use

Audit the included healthy parent/child trace:

```console
monitor-seal \
  --contract examples/contract.toml \
  --events examples/healthy.jsonl
```

Expected result:

```text
monitor-seal: ALLOW
```

Audit a trace with stale heartbeats, truncated descendant evidence, missing coverage quorum, and a `monitor_fault` that was ignored:

```console
monitor-seal \
  --contract examples/contract.toml \
  --events examples/compromised.jsonl \
  --format json
echo $?
# 2
```

Read JSONL from standard input and save a report:

```console
producer | monitor-seal \
  --contract monitor-contract.toml \
  --events - \
  --report monitor-seal-report.txt
```

Exit codes are `0` for an allowed trace, `2` for a well-formed trace that is blocked, and `1` for invalid input or I/O failure.

## Contract

The contract binds:

- workload principal, trust zone, and policy epoch;
- kill-path ownership outside the workload principal;
- required observation channels;
- maximum observation and heartbeat ages;
- retry budget and independent-group quorum;
- each monitor's owner, trust zone, independence group, writable status, and channels.

TOML and JSONL reject unknown fields. Evidence states such as `missing`, `delayed`, `sampled`, `truncated`, `redacted`, `reordered`, and `unverifiable` are explicit failures, not aliases for complete coverage.

See [`examples/contract.toml`](examples/contract.toml) and [`examples/healthy.jsonl`](examples/healthy.jsonl) for the complete schemas.

## Findings

Stable finding codes cover configuration authority, monitor independence, contract epoch drift, unknown descendants, trace ordering, retry budgets, heartbeat liveness, evidence completeness, observation freshness, decision quorum, adverse decisions, and commit-token presence. Text and JSON reports include SHA-256 identifiers for both source inputs.

## Verification

```console
cargo fmt --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test --all-features
```

CI repeats all three gates on stable Rust and Rust 1.85.

## Limitations

- The trace, timestamps, identities, independence groups, and evidence completeness are caller-declared.
- A clean report cannot reveal hidden work or prove that an effect, heartbeat, observation, or commit token is authentic.
- SHA-256 input identifiers are not signatures.
- The tool does not contact workloads, monitors, policy engines, sinks, schedulers, or kill paths.
- Inputs are processed in memory and intended for bounded traces.

Pair this auditor with out-of-process enforcement, authenticated workload identities, durable append-only event transport, and signed receipts.

## License

MIT
