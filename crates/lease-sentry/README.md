# lease-sentry

`lease-sentry` is a deterministic, offline auditor for distributed lease traces. It catches split-brain grants, stale fencing-token use, invalid renewals, use after expiry, holder mismatches, token reuse, timestamp regressions, and policy-breaking lease durations before a trace is accepted as evidence.

It does not acquire leases or contact a coordinator. It verifies a declared JSONL trace using explicit half-open lease semantics: a lease is usable at `at <= t < lease_until`, so use at the expiry instant is rejected.

## Install

```console
cargo install --path .
```

Stable Rust is supported; the minimum supported Rust version is 1.85.

## Use

```console
cargo run --release -- \
  --policy examples/policy.toml \
  --events examples/healthy.jsonl
```

Expected output begins with:

```text
lease-sentry: PASS
events: 5
resources: 1
```

Audit a failing split-brain trace and request machine-readable output:

```console
cargo run --release -- \
  --policy examples/policy.toml \
  --events examples/split-brain.jsonl \
  --format json
```

The command exits `0` for a clean trace, `2` for audit findings, and `1` for invalid input or an operational error. Pass `--events -` to read JSONL from stdin and `--output report.json` to save the report.

## Input model

The strict JSONL schema accepts four event kinds:

- `grant`: `at`, `resource`, `holder`, `token`, and `lease_until`
- `renew`: the same fields; the holder and token must match the unexpired active lease
- `use`: `at`, `resource`, `holder`, and `token`
- `release`: `at`, `resource`, `holder`, and `token`

Timestamps are RFC 3339. Fencing tokens are unsigned integers and every new grant for a resource must exceed all previously observed tokens for that resource. The policy is strict TOML:

```toml
max_lease_ms = 10000
```

The JSON report includes stable finding codes, source line numbers, resource identifiers, and a SHA-256 identifier for the exact event input.

## Verification

```console
cargo fmt --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test --all-features
```

CI runs all three gates on stable Rust and Rust 1.85.

## Boundaries

`lease-sentry` trusts the trace producer for completeness and timestamp accuracy. It cannot observe hidden resource use, prove clock synchronization, validate coordinator consensus, authenticate holders, or enforce fencing at the resource. It holds the bounded input in memory, and its SHA-256 input identifier is not a signature.

## License

MIT
