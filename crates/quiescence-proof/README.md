# quiescence-proof

`quiescence-proof` is a small Rust CLI and library for auditing asynchronous
stream lifecycle traces. It catches the dangerous gap between "the last item was
delivered" and "the producer and its resources are actually cleaned up."

Use it in CI or incident replay to require that:

- a producer finishes before cleanup is acknowledged;
- terminal receipts appear only after cleanup acknowledgement;
- workers are not reused while a previous stream is still cleaning up;
- producer and cleanup errors survive into the terminal result and diagnostics;
- cleanup stays within a declared latency budget; and
- detached work is rejected when completeness cannot be proven.

The tool is offline and deterministic. It does not execute workloads or trust a
runtime's claims beyond the supplied trace.

## Install

```console
cargo install --git https://github.com/nicholas-ruest/quiescence-proof
```

Or build a checkout with stable Rust:

```console
cargo build --release
```

## Trace format

Input is newline-delimited JSON. Sequence numbers must increase strictly and
timestamps must not move backwards.

```json
{"stream":"request-42","seq":1,"at_ms":0,"kind":"opened","worker":"worker-a"}
{"stream":"request-42","seq":2,"at_ms":8,"kind":"producer_finished","outcome":"ok"}
{"stream":"request-42","seq":3,"at_ms":11,"kind":"cleanup_ack","outcome":"ok"}
{"stream":"request-42","seq":4,"at_ms":12,"kind":"terminal_receipt","outcome":"ok"}
```

Supported `kind` values are `opened`, `item`, `producer_finished`,
`cleanup_ack`, `diagnostic`, `terminal_receipt`, and `detached_spawn`.

## Usage

```console
$ quiescence-proof --trace examples/valid.jsonl --policy examples/policy.toml
PASS events=5 streams=1 findings=0 sha256=...
```

Read standard input and emit JSON:

```console
cat trace.jsonl | quiescence-proof --trace - --format json
```

Exit codes are `0` for a passing trace, `2` for policy findings, and `1` for
invalid input or an execution error. Finding codes are stable so CI can route
specific failures without parsing prose.

The built-in policy is fail closed. A strict TOML policy can override its
settings:

```toml
require_cleanup_ack = true
require_terminal_receipt = true
require_error_diagnostic = true
forbid_detached_work = true
max_cleanup_ms = 250
```

## Library

The crate exposes `parse_jsonl`, `Policy`, and `audit` for embedding the same
checks in collectors, replay tools, or test harnesses.

## Limits

- Trace completeness and timestamp accuracy are caller responsibilities.
- The tool proves ordering inside the submitted trace, not that a process has no
  hidden background work.
- Worker identity is an exact string; aliases are not resolved.
- Events are held in memory and intended for bounded CI and incident traces.
- Receipts are hashed for identification but are not signed.

## Development

```console
cargo fmt --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test --all-features
```

## License

MIT
