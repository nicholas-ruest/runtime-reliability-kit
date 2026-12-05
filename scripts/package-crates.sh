#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
# Cargo packages the workspace in dependency order using a temporary local registry.
# No upload occurs. --allow-dirty is an explicit opt-in for working-copy checks.
if [[ $# -gt 1 || ( $# -eq 1 && "$1" != "--allow-dirty" ) ]]; then
  echo 'Usage: bash scripts/package-crates.sh [--allow-dirty]' >&2
  exit 2
fi
cargo package --workspace --locked "$@"
python3 scripts/check-release.py
