#!/bin/sh
set -eu

REPO_URL="https://github.com/labcoder/capy-ai"
API_URL="https://api.github.com/repos/labcoder/capy-ai"

TMP_DIR=""
TMP_BIN=""

cleanup() {
  [ -n "${TMP_BIN:-}" ] && rm -f "$TMP_BIN" || true
  [ -n "${TMP_DIR:-}" ] && rm -rf "$TMP_DIR" || true
}
trap cleanup EXIT INT TERM

say() {
  printf '%s\n' "$*"
}

die() {
  printf 'error: %s\n' "$*" >&2
  exit 1
}

for cmd in curl tar mktemp; do
  command -v "$cmd" >/dev/null 2>&1 || die "Required tool '$cmd' was not found in PATH."
done

os="$(uname -s)"
case "$os" in
  Darwin) os_target="apple-darwin" ;;
  Linux) os_target="unknown-linux-gnu" ;;
  *) die "Unsupported OS '$os' (supported: macOS, Linux/WSL). Install via Cargo: cargo install capy-ai" ;;
esac

arch="$(uname -m)"
case "$arch" in
  arm64|aarch64) arch_target="aarch64" ;;
  x86_64|amd64) arch_target="x86_64" ;;
  *) die "Unsupported architecture '$arch' (supported: x86_64, aarch64). Install via Cargo: cargo install capy-ai" ;;
esac

target="${arch_target}-${os_target}"

resolve_latest_version() {
  effective_url=""
  if effective_url="$(curl -fsSLI -o /dev/null -w '%{url_effective}' "$REPO_URL/releases/latest" 2>/dev/null)"; then
    case "$effective_url" in
      */releases/tag/*)
        tag="${effective_url##*/}"
        if [ -n "$tag" ] && [ "$tag" != "latest" ]; then
          printf '%s\n' "$tag"
          return 0
        fi
        ;;
    esac
  fi

  api_json="$(curl -fsSL -H 'Accept: application/vnd.github+json' "$API_URL/releases/latest" 2>/dev/null || true)"
  tag="$(printf '%s' "$api_json" | sed -n 's/.*"tag_name"[ 	]*:[ 	]*"\([^"]*\)".*/\1/p' | head -n 1)"
  [ -n "$tag" ] || return 1
  printf '%s\n' "$tag"
}

if [ -n "${CAPY_VERSION:-}" ]; then
  raw_version="$CAPY_VERSION"
else
  raw_version="$(resolve_latest_version)" || die "Could not determine latest release for labcoder/capy-ai. Set CAPY_VERSION=X.Y.Z or check $REPO_URL/releases."
fi

version="${raw_version#v}"
printf '%s' "$version" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+(-[A-Za-z0-9.-]+)?$' || die "Invalid version '$raw_version' (expected X.Y.Z or vX.Y.Z)."

base_url="${CAPY_RELEASE_BASE_URL:-$REPO_URL/releases/download/v$version}"
base_url="${base_url%/}"
archive="capy-v${version}-${target}.tar.gz"

TMP_DIR="$(mktemp -d)"

say "Downloading $archive..."
curl -fsSL -o "$TMP_DIR/$archive" "$base_url/$archive" || die "Failed to download $base_url/$archive"
curl -fsSL -o "$TMP_DIR/SHA256SUMS.txt" "$base_url/SHA256SUMS.txt" || die "Failed to download $base_url/SHA256SUMS.txt"

expected_sha=""
cr="$(printf '\r')"
while IFS= read -r line || [ -n "$line" ]; do
  line="${line%$cr}"
  case "$line" in
    ""|\#*) continue ;;
  esac
  sum="${line%%[ 	]*}"
  rest="${line#"$sum"}"
  while :; do
    case "$rest" in
      " "*|"	"*) rest="${rest#?}" ;;
      *) break ;;
    esac
  done
  rest="${rest#\*}"
  if [ "$rest" = "$archive" ]; then
    expected_sha="$sum"
    break
  fi
done < "$TMP_DIR/SHA256SUMS.txt"

expected_sha="$(printf '%s' "$expected_sha" | tr '[:upper:]' '[:lower:]')"
printf '%s' "$expected_sha" | grep -Eq '^[0-9a-f]{64}$' || die "SHA256SUMS.txt does not contain a valid SHA-256 entry for $archive."

if command -v sha256sum >/dev/null 2>&1; then
  actual_line="$(sha256sum "$TMP_DIR/$archive")"
elif command -v shasum >/dev/null 2>&1; then
  actual_line="$(shasum -a 256 "$TMP_DIR/$archive")"
else
  die "Neither sha256sum nor shasum found; cannot verify download checksum."
fi
actual_sha="$(printf '%s' "${actual_line%% *}" | tr '[:upper:]' '[:lower:]')"

if [ "$actual_sha" != "$expected_sha" ]; then
  die "SHA-256 checksum mismatch for $archive (expected $expected_sha, got $actual_sha). Aborting install."
fi

mkdir -p "$TMP_DIR/extract"
tar -xzf "$TMP_DIR/$archive" -C "$TMP_DIR/extract"
src_bin="$TMP_DIR/extract/capy-${target}/capy"
[ -f "$src_bin" ] || die "Archive $archive did not contain expected binary capy-${target}/capy."

install_dir="${CAPY_INSTALL_DIR:-$HOME/.local/bin}"
install_dir="${install_dir%/}"
[ -n "$install_dir" ] || install_dir="/"

mkdir -p "$install_dir"
TMP_BIN="$(mktemp "$install_dir/.capy.XXXXXX")"
cp "$src_bin" "$TMP_BIN"
chmod 0755 "$TMP_BIN"
mv -f "$TMP_BIN" "$install_dir/capy"
TMP_BIN=""

installed_version="$("$install_dir/capy" --version 2>/dev/null || printf 'capy %s' "$version")"
say "Installed $installed_version to $install_dir/capy"

case ":${PATH:-}:" in
  *":$install_dir:"*|*":$install_dir/:"*) ;;
  *)
    say ""
    say "$install_dir is not in your PATH. Add it to your shell profile:"
    say "  export PATH=\"$install_dir:\$PATH\""
    ;;
esac
