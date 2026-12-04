# Validation

Validated on Linux with Rust 1.100.1 on December 4, 2026.

- Formatting: passed (`cargo fmt --all --check`).
- Strict Clippy: passed (`cargo clippy --workspace --all-targets --locked -- -D warnings`).
- Workspace tests: **137 passed, 0 failed** (`cargo test --workspace --locked`).
- All 9 domain library files match their pinned source revisions except for the public CLI module export.
- Tests retain upstream assertions, exercise equivalent cases through the root binary, and check each nested help route and unknown-command rejection. Root test fixture paths are adjusted for the new workspace layout.
- Release build and `cargo install --path . --locked`: passed. Every subcommand help route also passed using the installed executable.
- Original standalone executables remain available and are covered by their original suites.

GitHub Actions runs the same checks against published commits. Passing tests validate the integration against existing behavior; they are not independent certification of the source algorithms or security guarantees.
