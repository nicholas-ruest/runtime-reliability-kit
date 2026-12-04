# rearm-audit

`rearm-audit` is a small Rust CLI for checking whether a retried DAG workflow
actually re-armed its `all_done` barriers and downstream stages. It also checks
that retried external effects keep the same idempotency key.

This catches a subtle recovery failure: cleanup and post-cleanup stages finish,
an upstream stage is retried, but the already-completed downstream stages are
treated as fresh. The trace may look terminal even though the final result did
not pass through the cleanup barrier for the new attempt.

## What it checks

- strict, acyclic TOML workflow definitions;
- monotonically increasing JSONL event sequences;
- legal reset/start/terminal state transitions and contiguous attempts;
- `task` dependencies that succeeded and `all_done` dependencies that ended;
- transitive invalidation after an upstream reset;
- explicit reset and rerun of invalidated barriers and descendants;
- effect events only from declared effectful stages;
- stable operation-to-idempotency-key mappings across retries; and
- terminal, non-stale state for every stage at the end of the trace.

Reports include stable rule IDs and SHA-256 digests of both inputs. Exit codes
are `0` for pass, `2` for audit findings, and `1` for malformed input or I/O
failure.

## Install

Requires stable Rust 1.85 or newer.

```sh
cargo install --git https://github.com/nicholas-ruest/rearm-audit
```

Or clone the repository and run it directly:

```sh
cargo run -- examples/workflow.toml examples/rearmed.jsonl
```

## Usage

```sh
rearm-audit <WORKFLOW.toml> <TRACE.jsonl>
rearm-audit <WORKFLOW.toml> <TRACE.jsonl> --format json --report report.json
```

The included healthy recovery passes and records one idempotent replay:

```console
$ cargo run --quiet -- examples/workflow.toml examples/rearmed.jsonl
PASS rearm audit
events: 19
operations: 1 unique, 1 replayed
...
```

The stale recovery is blocked because `cleanup` and `notify` were invalidated
when `test` reset but never re-armed:

```console
$ cargo run --quiet -- examples/workflow.toml examples/stale.jsonl
BLOCK rearm audit
...
R014_STALE_STAGE_AT_END seq=end stage=cleanup: stage remains invalidated by seq 10
R014_STALE_STAGE_AT_END seq=end stage=notify: stage remains invalidated by seq 10
```

## Input model

Workflow stages use `kind = "task"` by default. A task requires all direct
dependencies to have succeeded. `kind = "all_done"` requires them only to have
reached a terminal state, so it can model cleanup/finalization barriers.

Trace events are one JSON object per line. A retry is explicit:

1. `reset` the failed upstream stage;
2. reset every completed downstream stage invalidated by that reset;
3. `started` with the next contiguous attempt number; and
4. finish with `succeeded`, `failed`, or `cancelled`.

Effects need a logical `operation` and an `idempotency_key`. Replaying the same
operation with the same key is accepted and counted. Changing its key is a
finding because the retry can become a second external effect.

## Verification

```sh
cargo fmt --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test --all-features
```

## Limitations

`rearm-audit` is an offline verifier for declared traces. It does not run a
workflow, prove trace completeness, contact an external idempotency store, or
infer hidden side effects. Resets are explicit; scheduler-specific implicit
retry behavior must be normalized into this event model first. Inputs are held
in memory and SHA-256 digests are evidence identifiers, not signatures.

## License

MIT
