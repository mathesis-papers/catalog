#!/usr/bin/env bash
set -euo pipefail
cd "$1"
# Reuse one task build cache for the two existing SDK binaries.
curation_build_dir="${CARGO_TARGET_DIR:-$PWD/target}"
export CARGO_TARGET_DIR="$curation_build_dir"
cargo test --locked
cargo build --release --locked
# The existing proof harness owns preparation evidence at BOTH producer
# preflight and protected target admission. Build the same pinned source.
cargo test --locked --manifest-path ../proof-harness/Cargo.toml
cargo build --release --locked --manifest-path ../proof-harness/Cargo.toml
if [ -n "${GITHUB_ENV:-}" ]; then
  printf 'MATHESIS_PROOF_HARNESS_BINARY=%s/release/mathesis-proof-harness\n' "$curation_build_dir" >> "$GITHUB_ENV"
  printf 'MATHESIS_CATALOG_BINARY=%s/release/mathesis-catalog\n' "$curation_build_dir" >> "$GITHUB_ENV"
fi
