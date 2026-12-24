#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

CARGO_PROFILE_RELEASE_STRIP=symbols \
CARGO_PROFILE_RELEASE_LTO=thin \
  cargo build --release --locked --target wasm32-unknown-unknown -p xr-wasm

WASM_OUT="$ROOT/target/wasm32-unknown-unknown/release/xr_wasm.wasm"
ls -lh "$WASM_OUT"
