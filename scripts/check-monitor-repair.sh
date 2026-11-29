#!/usr/bin/env bash
# Existing monitor repair gate: pinned SDK policy + native producer tests.
set -euo pipefail
control_root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
source_repo=$(jq -er .mathesis_repository "$control_root/publisher.json")
source_pin=$(jq -er .mathesis_commit "$control_root/publisher.json")
[[ "$source_repo" == the-omega-institute/mathesis && "$source_pin" =~ ^[a-f0-9]{40}$ ]]
monitor_temp=$(mktemp -d "${TMPDIR:-/tmp}/catalog-monitor-policy.XXXXXX")
trap 'rm -rf -- "$monitor_temp"' EXIT
git init -q "$monitor_temp/mathesis"
git -C "$monitor_temp/mathesis" remote add origin "https://github.com/$source_repo.git"
git -C "$monitor_temp/mathesis" sparse-checkout set sdk/catalog sdk/proof-harness infra/verifier
git -C "$monitor_temp/mathesis" fetch -q --depth=1 --filter=blob:none origin "$source_pin"
git -C "$monitor_temp/mathesis" checkout -q --detach FETCH_HEAD
export CARGO_TARGET_DIR="$monitor_temp/target"
bash "$control_root/scripts/build-catalog.sh" "$monitor_temp/mathesis/sdk/catalog"
export MATHESIS_CATALOG_BINARY="$CARGO_TARGET_DIR/release/mathesis-catalog"
export MATHESIS_PROOF_HARNESS_BINARY="$CARGO_TARGET_DIR/release/mathesis-proof-harness"
cargo test --locked --manifest-path "$control_root/Cargo.toml"
