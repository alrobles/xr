#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
VERSION="$(grep -m1 '^version = ' "$ROOT/Cargo.toml" | sed -E 's/version = "(.*)"/\1/')"
TARGET="x86_64-unknown-linux-gnu"
PKG_NAME="xr-v${VERSION}-${TARGET}"
EPOCH="${SOURCE_DATE_EPOCH:-1735689600}"

cd "$ROOT"
cargo build --release --locked -p xr-cli -p xr-worker

for bin in target/release/xr target/release/xr-worker; do
  if nm -D "$bin" | grep -qE '\b(libR|R_NilValue|Rf_eval)\b'; then
    echo "ERROR: ADR-003 violation: libR symbol found in $bin" >&2
    exit 1
  fi
done

STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT
mkdir -p "$STAGE/$PKG_NAME/bin" "$STAGE/$PKG_NAME/stubs" "$ROOT/dist"

install -m 0755 target/release/xr "$STAGE/$PKG_NAME/bin/xr"
install -m 0755 target/release/xr-worker "$STAGE/$PKG_NAME/bin/xr-worker"
cp LICENSE NOTICE.md README.md "$STAGE/$PKG_NAME/"
cp -r stubs/tier0 "$STAGE/$PKG_NAME/stubs/tier0"
cp -r stubs/tier1 "$STAGE/$PKG_NAME/stubs/tier1"

TAR_OUT="$ROOT/dist/${PKG_NAME}.tar.gz"
tar --sort=name \
    --mtime="@${EPOCH}" \
    --owner=0 --group=0 --numeric-owner \
    -C "$STAGE" -cf - "$PKG_NAME" | gzip -n > "$TAR_OUT"

(
  cd "$ROOT/dist"
  sha256sum "${PKG_NAME}.tar.gz" > SHA256SUMS.txt
)
echo "Packaged: $TAR_OUT"
cat "$ROOT/dist/SHA256SUMS.txt"
