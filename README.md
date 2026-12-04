# Runtime Reliability Kit

**9 tools. One install. One Rust executable.**

Audit runtime plans, fallback routes, leases, retries, monitoring and side-effect traces.

Every subcommand calls its Rust library in-process. No child tool binaries or shell dispatch are required. The original standalone binaries, examples, tests and license notices remain available under `crates/`.

## Install the review branch

Until the initial implementation PR is merged:

```bash
cargo install --git https://github.com/nicholas-ruest/runtime-reliability-kit \
  --branch feat/combined-cli --locked runtime-reliability-kit
runtime-reliability-kit --help
```

From a checkout:

```bash
cargo install --path . --locked
runtime-reliability-kit cordon-budget --help
```

After merge, the Git install command can omit `--branch feat/combined-cli`. The pinned and tested toolchain is Rust 1.100.1. Existing component MSRV declarations are retained, but this integration does not independently certify every older toolchain.

## Commands

| Command | Responsibility and original usage |
|---|---|
| `runtime-reliability-kit cordon-budget` | [Replay fleet cordon events against ownership, idempotency, and standing-budget invariants](crates/cordon-budget/README.md) |
| `runtime-reliability-kit fallback-lint` | [Audit ordered backend fallback ladders for policy drift and outage dead ends](crates/fallback-lint/README.md) |
| `runtime-reliability-kit epoch-envelope` | [Fail-closed audits for epoch-bound reliability and resource envelopes](crates/epoch-envelope/README.md) |
| `runtime-reliability-kit lease-lint` | [Audit lease and fencing-token event streams for stale-owner actions](crates/lease-lint/README.md) |
| `runtime-reliability-kit lease-sentry` | [Deterministic audit of distributed lease and fencing-token traces](crates/lease-sentry/README.md) |
| `runtime-reliability-kit quiescence-proof` | [Audit async stream traces for cleanup-complete terminal receipts](crates/quiescence-proof/README.md) |
| `runtime-reliability-kit rearm-audit` | [Audit workflow traces for stale ALL_DONE barriers and duplicate effects](crates/rearm-audit/README.md) |
| `runtime-reliability-kit effect-pair` | [Fail-closed comparison of baseline and candidate sandbox side-effect traces](crates/effect-pair/README.md) |
| `runtime-reliability-kit monitor-seal` | [Fail-closed auditing of monitor-authority coverage before side effects](crates/monitor-seal/README.md) |

Append `--help` to any subcommand. All original flags, defaults, input formats, output formats and verdict exit codes are retained. Root `--version` reports the kit version; a tool's `--version` reports its component version. Files are resolved relative to the caller's working directory.

Original documentation shows standalone invocations. Replace the leading tool name with `runtime-reliability-kit <tool-name>` and run examples from that tool's directory, or adjust example paths to `crates/<tool-name>/examples/`. Standalone development remains possible using `cargo run -p <tool-name> -- <arguments>`.

## Scope

These commands are offline auditors. They do not acquire real leases, control a cluster, enforce monitoring, or repair a running system. `lease-lint` and `lease-sentry` remain separate because their input contracts and validation behavior differ.

There is no universal pipeline or shared result schema in this release. Review each command's schema before joining inputs and outputs. New cross-tool workflows can be added without changing the standalone domain algorithms.

## Architecture

Each component exports `cli::command()` and `cli::run_matches()`. The root executable combines the Clap schemas and dispatches parsed arguments directly to the matching adapter. The standalone executable calls that same adapter. Existing process exit behavior is returned as Rust exit codes, preserving command results without terminating a library caller.

The domain libraries are copied from the immutable revisions in [docs/sources.json](docs/sources.json), with only the CLI module export added. Release optimization settings are centralized at the workspace root. Deprecated binary lookup helpers in upstream CLI tests are modernized without weakening their assertions.

## Verify

```bash
bash scripts/check.sh
cargo build --release --locked -p runtime-reliability-kit
```

The suite includes original unit and standalone CLI tests, equivalent scenarios through the combined executable, help for every subcommand and unknown-command rejection. Tests exercise actual outputs and failure paths, not just argument parsing. The GitHub Actions workflow runs the same checks and builds a Linux executable artifact. See [validation](docs/validation.md) for local results.

## Provenance and rollback

Original repositories remain unchanged. Adoption can be reversed by reinstalling the original standalone tools; no service, database or data migration is introduced. This manually requested consolidation creates no schedules, agents or deployments.

MIT licensed integration; original MIT and dual MIT/Apache-2.0 notices are preserved per component. See [source revisions](docs/sources.json) and each crate's license files.
