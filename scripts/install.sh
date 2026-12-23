#!/bin/sh
# One-line installer for Extended R (xr) — MIT, 0% libR
# Usage: curl -fsSL https://alrobles.github.io/xr/install.sh | sh
set -eu

XR_REPO="${XR_REPO:-alrobles/xr}"
XR_VERSION="${XR_VERSION:-latest}"
XR_INSTALL_DIR="${XR_INSTALL_DIR:-${HOME}/.local/bin}"
XR_DATA_DIR="${XR_DATA_DIR:-${XDG_DATA_HOME:-${HOME}/.local/share}/xr}"
XR_ARCHIVE_DIR="${XR_ARCHIVE_DIR:-}"

say() {
  printf '%s\n' "$*"
}

err() {
  printf 'xr-install error: %s\n' "$*" >&2
  exit 1
}

detect_target() {
  os="$(uname -s)"
  arch="$(uname -m)"
  case "${os}:${arch}" in
    Linux:x86_64|Linux:amd64)
      printf 'x86_64-unknown-linux-gnu'
      ;;
    Darwin:arm64|Darwin:aarch64)
      printf 'aarch64-apple-darwin'
      ;;
    *)
      err "No prebuilt archive for ${os}/${arch}. Install from source with: cargo install --git https://github.com/${XR_REPO} xr-cli xr-worker"
      ;;
  esac
}

sha256_file() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | awk '{print $1}'
  elif command -v shasum >/dev/null 2>&1; then
    shasum -a 256 "$1" | awk '{print $1}'
  else
    err "Neither sha256sum nor shasum is installed; cannot verify archive checksum."
  fi
}

resolve_version() {
  if [ "$XR_VERSION" != "latest" ]; then
    printf '%s' "${XR_VERSION#v}"
    return 0
  fi
  if [ -n "$XR_ARCHIVE_DIR" ]; then
    found="$(ls "$XR_ARCHIVE_DIR"/xr-v*-"${TARGET}".tar.gz 2>/dev/null | head -n 1 || true)"
    [ -n "$found" ] || err "No xr-v*-${TARGET}.tar.gz found in XR_ARCHIVE_DIR=$XR_ARCHIVE_DIR"
    basename "$found" | sed -E "s/^xr-v(.*)-${TARGET}\.tar\.gz$/\1/"
    return 0
  fi
  command -v curl >/dev/null 2>&1 || err "curl is required to download xr"
  api_url="https://api.github.com/repos/${XR_REPO}/releases/latest"
  tag="$(curl -fsSL "$api_url" | sed -nE 's/.*"tag_name"[[:space:]]*:[[:space:]]*"([^"]+)".*/\1/p' | head -n 1)"
  [ -n "$tag" ] || err "Failed to resolve latest release tag from ${api_url}"
  printf '%s' "${tag#v}"
}

TARGET="$(detect_target)"
VER="$(resolve_version)"
ARCHIVE_NAME="xr-v${VER}-${TARGET}.tar.gz"
PKG_DIR_NAME="xr-v${VER}-${TARGET}"
SUMS_TARGET="SHA256SUMS-${TARGET}.txt"

TMPDIR="$(mktemp -d)"
trap 'rm -rf "$TMPDIR"' EXIT

if [ -n "$XR_ARCHIVE_DIR" ]; then
  [ -f "${XR_ARCHIVE_DIR}/${ARCHIVE_NAME}" ] || err "Missing ${XR_ARCHIVE_DIR}/${ARCHIVE_NAME}"
  cp "${XR_ARCHIVE_DIR}/${ARCHIVE_NAME}" "${TMPDIR}/${ARCHIVE_NAME}"
  if [ -f "${XR_ARCHIVE_DIR}/${SUMS_TARGET}" ]; then
    cp "${XR_ARCHIVE_DIR}/${SUMS_TARGET}" "${TMPDIR}/SHA256SUMS.txt"
  elif [ -f "${XR_ARCHIVE_DIR}/SHA256SUMS.txt" ]; then
    cp "${XR_ARCHIVE_DIR}/SHA256SUMS.txt" "${TMPDIR}/SHA256SUMS.txt"
  else
    err "Missing SHA256SUMS file in XR_ARCHIVE_DIR=$XR_ARCHIVE_DIR"
  fi
else
  BASE_URL="https://github.com/${XR_REPO}/releases/download/v${VER}"
  say "Downloading ${ARCHIVE_NAME} from ${BASE_URL}..."
  curl -fsSL "${BASE_URL}/${ARCHIVE_NAME}" -o "${TMPDIR}/${ARCHIVE_NAME}"
  if ! curl -fsSL "${BASE_URL}/${SUMS_TARGET}" -o "${TMPDIR}/SHA256SUMS.txt" 2>/dev/null; then
    curl -fsSL "${BASE_URL}/SHA256SUMS.txt" -o "${TMPDIR}/SHA256SUMS.txt" \
      || err "Failed to download SHA-256 checksums for v${VER}"
  fi
fi

EXPECTED_SHA="$(awk -v f="${ARCHIVE_NAME}" '$2 == f || $2 == ("*" f) { print $1; exit }' "${TMPDIR}/SHA256SUMS.txt")"
[ -n "$EXPECTED_SHA" ] || err "Checksum entry for ${ARCHIVE_NAME} not found in SHA256SUMS"
ACTUAL_SHA="$(sha256_file "${TMPDIR}/${ARCHIVE_NAME}")"
[ "$EXPECTED_SHA" = "$ACTUAL_SHA" ] || err "SHA-256 mismatch for ${ARCHIVE_NAME}: expected ${EXPECTED_SHA}, got ${ACTUAL_SHA}"
say "Verified SHA-256 (${ACTUAL_SHA})"

tar -xzf "${TMPDIR}/${ARCHIVE_NAME}" -C "${TMPDIR}"
EXTRACT_ROOT="${TMPDIR}/${PKG_DIR_NAME}"
[ -x "${EXTRACT_ROOT}/bin/xr" ] || err "Archive missing bin/xr"

mkdir -p "${XR_INSTALL_DIR}" "${XR_DATA_DIR}/stubs"
install -m 0755 "${EXTRACT_ROOT}/bin/xr" "${XR_INSTALL_DIR}/xr"
install -m 0755 "${EXTRACT_ROOT}/bin/xr-worker" "${XR_INSTALL_DIR}/xr-worker"

if [ -d "${EXTRACT_ROOT}/stubs" ]; then
  cp -R "${EXTRACT_ROOT}/stubs/"* "${XR_DATA_DIR}/stubs/"
fi

say "Installed xr and xr-worker to ${XR_INSTALL_DIR}"
"${XR_INSTALL_DIR}/xr" --version

case ":${PATH}:" in
  *":${XR_INSTALL_DIR}:"*) ;;
  *)
    say ""
    say "Add ${XR_INSTALL_DIR} to your PATH:"
    say "  export PATH=\"${XR_INSTALL_DIR}:\$PATH\""
    ;;
esac
