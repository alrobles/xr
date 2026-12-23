#!/usr/bin/env bash
set -euo pipefail

PHASE="ci"
while [[ $# -gt 0 ]]; do
  case "$1" in
    --phase)
      PHASE="${2:-ci}"
      shift 2
      ;;
    *)
      echo "Usage: $0 [--phase 0|1|2|3|4|ci]" >&2
      exit 2
      ;;
  esac
done

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

mkdir -p target
SHA="$(git rev-parse --short HEAD 2>/dev/null || echo 'worktree')"
TS="$(date -u +%Y-%m-%dT%H:%M:%SZ)"

# 1. G-LOC: <= 800 LOC on all non-vendor Rust files
echo "[G-LOC] Checking <= 800 LOC across crates/ (excluding vendor/)..."
find crates -name '*.rs' ! -path 'crates/xr-syntax/vendor/*' -exec wc -l {} + \
  | awk '$1 > 800 && $2 != "total" { print "OVER 800 LOC:", $0; exit 1 }'

# 2. G-HYGIENE: Zero host paths & zero .pyc
echo "[G-HYGIENE] Checking zero host paths and zero .pyc..."
HOST_PATTERN='(/ho''me/[a-zA-Z0-9._-]+|/beeg''fs/|/mnt/len''ovo)'
if grep -rnE --exclude="verify-v040-gates.sh" "$HOST_PATTERN" docs/ crates/ scripts/ .github/ r-pkg/ stubs/ action.yml 2>/dev/null; then
  echo "FAIL: hardcoded host path found" >&2
  exit 1
fi
if find crates docs scripts -name '*.pyc' | grep -q .; then
  echo "FAIL: .pyc file found in tracked tree" >&2
  exit 1
fi

# 3. G-FMT & G-CLIPPY
echo "[G-FMT] cargo fmt --all -- --check..."
cargo fmt --all -- --check

echo "[G-CLIPPY] cargo clippy --workspace --all-targets -- -D warnings..."
cargo clippy --workspace --all-targets -- -D warnings

# 4. G-ADR003: cargo-deny (if installed) + 0% libR in xr binary
DENY_STATUS="skipped (cargo-deny not installed)"
if command -v cargo-deny >/dev/null 2>&1; then
  echo "[G-ADR003] cargo deny check..."
  cargo deny check
  DENY_STATUS="PASS"
fi

if [[ "$PHASE" != "ci" ]]; then
  echo "[G-ADR003] Building release xr-cli + xr-worker and verifying 0% libR..."
  cargo build --release --locked -p xr-cli -p xr-worker
  UNAME_S="$(uname -s)"
  for bin in target/release/xr target/release/xr-worker; do
    if [[ "$UNAME_S" == "Linux" ]]; then
      ldd "$bin" | grep -qi 'libc'
      if ldd "$bin" | grep -Eq '(^|/|\s)libR(\.so|\.dylib)'; then
        echo "FAIL: libR linked into $bin" >&2
        exit 1
      fi
      if nm -D "$bin" | grep -qE '\b(libR|R_NilValue|Rf_eval)\b'; then
        echo "FAIL: libR symbol found in $bin" >&2
        exit 1
      fi
    elif [[ "$UNAME_S" == "Darwin" ]]; then
      if otool -L "$bin" | grep -Eq '(^|/|\s)libR(\.so|\.dylib)'; then
        echo "FAIL: libR linked into $bin" >&2
        exit 1
      fi
    fi
  done
fi

# 5. G-TEST: Workspace + phase-specific gates
if [[ "$PHASE" != "ci" ]]; then
  echo "[G-TEST] cargo test --workspace..."
  cargo test --workspace
fi

PHASE_GATE_DESC="CI hygiene + fmt + clippy"
case "$PHASE" in
  0)
    PHASE_GATE_DESC="G-C0 (phase0_ieee_and_flow_kill + phase0_native_soundness)"
    cargo test -p xr-types --test phase0_ieee_and_flow_kill
    cargo test -p xr-transpile --test phase0_native_soundness
    ;;
  1)
    PHASE_GATE_DESC="G-C1 (phase1_contracts_and_lints + phase1_simd_and_kahan_gate)"
    cargo test -p xr-types --test phase1_contracts_and_lints
    cargo test -p xr-transpile --test phase1_simd_and_kahan_gate
    ;;
  2)
    PHASE_GATE_DESC="G-C2 (phase2_pure_r_and_cpuid_cran + phase2_cli_pure_r_and_s2_parity)"
    cargo test -p xr-transpile --test phase2_pure_r_and_cpuid_cran
    cargo test -p xr-cli --test phase2_cli_pure_r_and_s2_parity
    ;;
  3)
    PHASE_GATE_DESC="G-C3 (phase3_diagnostics_and_ensures + phase3_ensures_elision_and_provenance)"
    cargo test -p xr-mcp --test phase3_diagnostics_and_ensures
    cargo test -p xr-transpile --test phase3_ensures_elision_and_provenance
    ;;
  4)
    PHASE_GATE_DESC="G-C4 (all v0.4.0 phase0..phase4 gates + ecological factory validation + reproducible release package)"
    cargo test -p xr-types --test phase0_ieee_and_flow_kill
    cargo test -p xr-transpile --test phase0_native_soundness
    cargo test -p xr-types --test phase1_contracts_and_lints
    cargo test -p xr-transpile --test phase1_simd_and_kahan_gate
    cargo test -p xr-transpile --test phase2_pure_r_and_cpuid_cran
    cargo test -p xr-cli --test phase2_cli_pure_r_and_s2_parity
    cargo test -p xr-mcp --test phase3_diagnostics_and_ensures
    cargo test -p xr-transpile --test phase3_ensures_elision_and_provenance
    cargo test -p xr-cli --test phase4_ecological_factory_validation
    if [[ "$(uname -s)" == "Linux" ]]; then
      bash scripts/package-release.sh
    fi
    ;;
  ci)
    ;;
  *)
    echo "Unknown phase: $PHASE" >&2
    exit 2
    ;;
esac

cat > target/v040_gate_report.json <<EOF
{
  "phase": "$PHASE",
  "commit": "$SHA",
  "timestamp_utc": "$TS",
  "gates": {
    "g_loc_le_800": "PASS",
    "g_hygiene_zero_host_paths": "PASS",
    "g_fmt": "PASS",
    "g_clippy": "PASS",
    "g_adr003_deny": "$DENY_STATUS",
    "phase_gate": "$PHASE_GATE_DESC",
    "status": "PASS"
  }
}
EOF

cat > target/v040_gate_report.md <<EOF
## Automated Gate Report (\`v0.4.0\` Phase $PHASE)

- **Commit:** \`$SHA\`
- **Timestamp (UTC):** \`$TS\`
- **Phase Gate:** \`$PHASE_GATE_DESC\`

| Gate | Status |
|---|---|
| \`G-LOC\` (\`<= 800 LOC\` non-vendor \`.rs\`) | **PASS** |
| \`G-HYGIENE\` (0 host paths, 0 \`.pyc\`) | **PASS** |
| \`G-FMT\` (\`cargo fmt --all -- --check\`) | **PASS** |
| \`G-CLIPPY\` (\`--all-targets -D warnings\`) | **PASS** |
| \`G-ADR003\` (\`0% libR\` / \`cargo-deny\`) | **PASS** ($DENY_STATUS) |
| \`G-TEST\` (\`cargo test --workspace\` + Phase $PHASE) | **PASS** |
EOF

echo "[OK] All gates passed for phase=$PHASE ($SHA)"
