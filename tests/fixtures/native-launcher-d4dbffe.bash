#!/usr/bin/env bash
# Mathesis-owned native bootstrap; no Python runtime fallback.
set -euo pipefail
export LC_ALL=C
layer_dir="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
repo_dir="$(cd -- "$layer_dir/../.." && pwd)"
export MATHESIS_LAYER_ASSETS="$layer_dir"
export MATHESIS_LAYER_DEFAULT_ROOT="$repo_dir"
native_dir="$layer_dir/native"
sha256() {
  if command -v sha256sum >/dev/null 2>&1; then sha256sum | cut -d ' ' -f 1
  else shasum -a 256 | cut -d ' ' -f 1; fi
}
source_id="$(cd "$native_dir"; { for source in Cargo.lock Cargo.toml build.rs legacy-site-hooks.json src/*.rs; do printf '%s\n' "$source"; cat "$source"; done; } | sha256)"
valid_binary() { [ -x "$1" ] && [ "$("$1" runtime-identity)" = "$source_id" ]; }
if [ -n "${MATHESIS_LAYER_BIN:-}" ]; then
  valid_binary "$MATHESIS_LAYER_BIN" || { echo 'Mathesis: supplied native binary does not match installed Rust sources' >&2; exit 1; }
  exec "$MATHESIS_LAYER_BIN" "$@"
fi
runtime_dir="$repo_dir/.cache/mathesis-layer/$source_id"
binary="$runtime_dir/target/release/mathesis-layer"
if valid_binary "$binary"; then exec "$binary" "$@"; fi
if [ "${MATHESIS_LAYER_NO_BUILD:-0}" = 1 ]; then
  echo 'Mathesis: native runtime is absent; build the locked layer crate or supply MATHESIS_LAYER_BIN with matching runtime-identity' >&2
  exit 1
fi
mkdir -p "$runtime_dir"
# mkdir is the portable lock primitive, including macOS/container installations.
lock_dir="$runtime_dir/build.lock"
if ! mkdir "$lock_dir" 2>/dev/null; then
  echo 'Mathesis: a native build lock exists; wait for that build, or verify its process has ended before removing the lock' >&2
  exit 1
fi
trap 'rmdir "$lock_dir"' EXIT
if ! command -v cargo >/dev/null 2>&1; then
  private_rust="$repo_dir/.cache/mathesis-rust"
  case "$(uname -s)/$(uname -m)" in
    Linux/x86_64) rust_host=x86_64-unknown-linux-gnu; rustup_sha=20a06e644b0d9bd2fbdbfd52d42540bdde820ea7df86e92e533c073da0cdd43c ;;
    Linux/aarch64|Linux/arm64) rust_host=aarch64-unknown-linux-gnu; rustup_sha=e3853c5a252fca15252d07cb23a1bdd9377a8c6f3efa01531109281ae47f841c ;;
    Darwin/x86_64) rust_host=x86_64-apple-darwin; rustup_sha=9c331076f62b4d0edeae63d9d1c9442d5fe39b37b05025ec8d41c5ed35486496 ;;
    Darwin/arm64) rust_host=aarch64-apple-darwin; rustup_sha=20ef5516c31b1ac2290084199ba77dbbcaa1406c45c1d978ca68558ef5964ef5 ;;
    *) echo 'Mathesis: unsupported bootstrap host; supply a matching MATHESIS_LAYER_BIN or install Rust' >&2; exit 1 ;;
  esac
  export CARGO_HOME="$private_rust/cargo"
  export RUSTUP_HOME="$private_rust/rustup"
  export PATH="$CARGO_HOME/bin:$PATH"
  if [ ! -x "$CARGO_HOME/bin/cargo" ]; then
    command -v cc >/dev/null 2>&1 || { echo 'Mathesis: Rust bootstrap needs the system C linker; install build-essential or supply MATHESIS_LAYER_BIN' >&2; exit 1; }
    mkdir -p "$private_rust"
    installer="$private_rust/rustup-init"
    curl --proto '=https' --tlsv1.2 -fsSL --retry 3 "https://static.rust-lang.org/rustup/archive/1.28.2/$rust_host/rustup-init" -o "$installer.tmp"
    [ "$(sha256 < "$installer.tmp")" = "$rustup_sha" ] || { rm -f "$installer.tmp"; echo 'Mathesis: rustup bootstrap digest mismatch' >&2; exit 1; }
    mv "$installer.tmp" "$installer"
    chmod 700 "$installer"
    "$installer" -y --no-modify-path --profile minimal --default-toolchain 1.91.1 >&2
    rm -f "$installer"
  fi
fi
cargo build --manifest-path "$native_dir/Cargo.toml" --locked --release --jobs 1 --target-dir "$runtime_dir/target" >&2
valid_binary "$binary" || { echo 'Mathesis: built runtime identity differs from installed sources' >&2; exit 1; }
rmdir "$lock_dir"
trap - EXIT
exec "$binary" "$@"
