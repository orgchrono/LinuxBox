#!/bin/sh
set -eu

REPO_URL="https://github.com/orgchrono/LinuxBox/releases"
VERSION="latest"
INSTALL_DIR="${HOME:-/tmp}/.local/bin"

while [ "$#" -gt 0 ]; do
    case "$1" in
        --version)
            VERSION="${2:-}"
            shift 2
            ;;
        --dir)
            INSTALL_DIR="${2:-}"
            shift 2
            ;;
        -h|--help)
            printf 'Usage: %s [--version <tag|latest>] [--dir <install-dir>]\n' "$0"
            exit 0
            ;;
        *)
            printf 'Unknown argument: %s\n' "$1" >&2
            exit 2
            ;;
    esac
done

OS_RAW="$(uname -s 2>/dev/null || printf unknown)"
ARCH_RAW="$(uname -m 2>/dev/null || printf unknown)"

case "${OS_RAW}:${ARCH_RAW}" in
    Linux:x86_64|Linux:amd64)
        ASSET="linuxbox-linux-x86_64"
        ;;
    Darwin:arm64|Darwin:aarch64)
        ASSET="linuxbox-macos-aarch64"
        ;;
    *)
        printf 'Unsupported host %s/%s for prebuilt binary. Build from source with cargo build --release -p linuxbox-cli\n' "$OS_RAW" "$ARCH_RAW" >&2
        exit 1
        ;;
esac

if [ "$VERSION" = "latest" ]; then
    BASE_URL="${REPO_URL}/latest/download"
else
    BASE_URL="${REPO_URL}/download/${VERSION}"
fi

TMP_DIR="$(mktemp -d)"
cleanup() { rm -rf "$TMP_DIR"; }
trap cleanup EXIT INT TERM

BIN_TMP="${TMP_DIR}/${ASSET}"
SHA_TMP="${TMP_DIR}/${ASSET}.sha256"

printf 'Downloading %s...\n' "${BASE_URL}/${ASSET}"
if command -v curl >/dev/null 2>&1; then
    curl -fsSL "${BASE_URL}/${ASSET}" -o "$BIN_TMP"
    curl -fsSL "${BASE_URL}/${ASSET}.sha256" -o "$SHA_TMP"
elif command -v wget >/dev/null 2>&1; then
    wget -qO "$BIN_TMP" "${BASE_URL}/${ASSET}"
    wget -qO "$SHA_TMP" "${BASE_URL}/${ASSET}.sha256"
else
    printf 'Missing curl or wget to download %s\n' "$ASSET" >&2
    exit 1
fi

EXPECTED_SHA="$(awk '{print $1; exit}' "$SHA_TMP")"
if command -v sha256sum >/dev/null 2>&1; then
    ACTUAL_SHA="$(sha256sum "$BIN_TMP" | awk '{print $1}')"
elif command -v shasum >/dev/null 2>&1; then
    ACTUAL_SHA="$(shasum -a 256 "$BIN_TMP" | awk '{print $1}')"
else
    printf 'Missing sha256sum or shasum to verify download integrity\n' >&2
    exit 1
fi

if [ -z "$EXPECTED_SHA" ] || [ "$EXPECTED_SHA" != "$ACTUAL_SHA" ]; then
    printf 'SHA-256 mismatch for %s (expected=%s actual=%s)\n' "$ASSET" "$EXPECTED_SHA" "$ACTUAL_SHA" >&2
    exit 1
fi

mkdir -p "$INSTALL_DIR"
chmod 755 "$BIN_TMP"
mv -f "$BIN_TMP" "${INSTALL_DIR}/linuxbox"
printf 'Installed %s -> %s/linuxbox\n' "$ASSET" "$INSTALL_DIR"
