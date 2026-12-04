# cordon-budget

`cordon-budget` is a fail-closed Rust CLI for replaying shared fleet cordon
events before they reach a cluster controller. It catches duplicate or
conflicting idempotency keys, non-monotonic ordering, ownership takeovers,
unauthorized uncordons, and controller-specific standing-budget exhaustion.

Foreign cordons remain visible in the final state but do not consume the named
controller's budget. Violating actions are rejected without mutating the
effective replay state, which makes the report useful as a CI gate or an
offline remediation-plan check.

## Install

Stable Rust 1.85 or newer is required.

```console
cargo install --git https://github.com/nicholas-ruest/cordon-budget
```

Or clone the repository and run it directly:

```console
cargo run --release -- tests/fixtures/clean.jsonl --max-standing 1
```

## Event format

Input is newline-delimited JSON. Each event has a strictly increasing
`sequence`, a globally unique `event_id`, and a tagged `cordon` or `uncordon`
action:

```json
{"sequence":1,"event_id":"evt-001","type":"cordon","node":"gpu-01","owner":"sentinel","operation_id":"repair-42"}
{"sequence":2,"event_id":"evt-002","type":"uncordon","node":"gpu-01","owner":"sentinel","operation_id":"repair-42"}
```

Run the gate against a file:

```console
cordon-budget events.jsonl --controller sentinel --max-standing 2
```

Or stream events over standard input and emit a machine-readable report:

```console
cat events.jsonl | cordon-budget --format json --max-standing 2
```

Exit codes are `0` for a passing report, `2` for policy violations (or warnings
with `--deny-warnings`), and `1` for invalid input or runtime errors.

## Rules

| Rule | Severity | Meaning |
| --- | --- | --- |
| `CB001` | warning | Exact duplicate event id; action ignored |
| `CB002` | violation | Event id reused with different content |
| `CB003` | violation | Sequence is not strictly increasing |
| `CB004` | warning | Same operation cordoned the node again |
| `CB005` | violation | Cordon conflicts with existing ownership |
| `CB006` | violation | Controller standing budget would be exceeded |
| `CB007` | warning | Uncordon targets a node that is not cordoned |
| `CB008` | violation | Uncordon owner or operation does not match |

## Verify

```console
cargo fmt --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test --all-features
```

## Scope and limitations

This tool models a totally ordered offline event stream. It does not connect to
Kubernetes, infer actual node state, resolve concurrent replicas, or authorize
cluster changes. Feed it events from a single ordering authority and reconcile
its final state with your control plane before acting.

## License

MIT
