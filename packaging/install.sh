#!/bin/sh
# BEG-160 — Universal POSIX user-space installer for Begira (Linux).
#
# Installs the `begira` binary to ${BEGIRA_INSTALL_DIR:-$HOME/.local/bin}
# and the companion browser extension ZIP (when present in the archive) to
# ${XDG_DATA_HOME:-$HOME/.local/share}/begira/extensions/.
# Zero sudo by default. Verifies SHA-256 against SHA256SUMS before extracting.
#
# Usage:
#   install.sh [options]
#
# Options:
#   --version VER       Release version to install (default: 0.1.0, or inferred
#                       from --from-bundle SHA256SUMS when omitted)
#   --arch ARCH         Override architecture: x86_64|amd64|aarch64|arm64
#   --from-bundle DIR   Install offline from a local directory containing the
#                       archive and SHA256SUMS (implies --offline)
#   --offline           Disallow network access (requires --from-bundle)
#   --install-dir DIR   Target directory for `begira` binary
#                       (default: ${BEGIRA_INSTALL_DIR:-$HOME/.local/bin})
#   --ext-dir DIR       Target directory for browser extension ZIP
#                       (default: ${XDG_DATA_HOME:-$HOME/.local/share}/begira/extensions)
#   --run-setup         Run `begira setup` after installation
#   --no-setup          Do not run `begira setup` (default; prints suggestion)
#   --dry-run           Verify bundle/checksums and print planned actions only
#   -h, --help          Show this help text
set -eu

REPO_SLUG="Rubentxu/begira"
DEFAULT_VERSION="0.1.0"
VERSION=""
VERSION_SET=0
ARCH_OVERRIDE=""
BUNDLE_DIR="${BEGIRA_BUNDLE_DIR:-}"
OFFLINE=0
INSTALL_DIR="${BEGIRA_INSTALL_DIR:-${HOME:-}/.local/bin}"
EXT_DIR="${XDG_DATA_HOME:-${HOME:-}/.local/share}/begira/extensions"
RUN_SETUP=0
DRY_RUN=0
TMP_DIR=""
BIN_TMP=""
EXT_TMP=""

cleanup() {
  if [ -n "$BIN_TMP" ] && [ -e "$BIN_TMP" ]; then
    rm -f "$BIN_TMP"
  fi
  if [ -n "$EXT_TMP" ] && [ -e "$EXT_TMP" ]; then
    rm -f "$EXT_TMP"
  fi
  if [ -n "$TMP_DIR" ] && [ -d "$TMP_DIR" ]; then
    rm -rf "$TMP_DIR"
  fi
}
trap 'exit 130' INT
trap 'exit 143' TERM
trap cleanup EXIT

usage() {
  sed -n '2,26p' "$0" | sed 's/^# \{0,1\}//'
}

die() {
  printf 'begira-install: error: %s\n' "$*" >&2
  exit 1
}

info() {
  printf 'begira-install: %s\n' "$*"
}

while [ $# -gt 0 ]; do
  case "$1" in
    --version)
      [ $# -ge 2 ] || die "--version requires a value"
      VERSION="$2"
      VERSION_SET=1
      shift 2
      ;;
    --arch)
      [ $# -ge 2 ] || die "--arch requires a value"
      ARCH_OVERRIDE="$2"
      shift 2
      ;;
    --from-bundle)
      [ $# -ge 2 ] || die "--from-bundle requires a directory path"
      BUNDLE_DIR="$2"
      OFFLINE=1
      shift 2
      ;;
    --offline)
      OFFLINE=1
      shift
      ;;
    --install-dir)
      [ $# -ge 2 ] || die "--install-dir requires a directory path"
      INSTALL_DIR="$2"
      shift 2
      ;;
    --ext-dir)
      [ $# -ge 2 ] || die "--ext-dir requires a directory path"
      EXT_DIR="$2"
      shift 2
      ;;
    --run-setup)
      RUN_SETUP=1
      shift
      ;;
    --no-setup)
      RUN_SETUP=0
      shift
      ;;
    --dry-run)
      DRY_RUN=1
      shift
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      die "unknown option: $1 (use --help)"
      ;;
  esac
done

[ -n "${HOME:-}" ] || die "HOME must be set"
[ -n "$INSTALL_DIR" ] || die "install directory cannot be empty"
[ -n "$EXT_DIR" ] || die "extension directory cannot be empty"

OS_NAME="$(uname -s)"
case "$OS_NAME" in
  Linux) ;;
  *) die "unsupported operating system: $OS_NAME (only Linux release artifacts are published)" ;;
esac

RAW_ARCH="${ARCH_OVERRIDE:-$(uname -m)}"
case "$RAW_ARCH" in
  x86_64|amd64)
    TARGET="x86_64-unknown-linux-gnu"
    ;;
  aarch64|arm64)
    TARGET="aarch64-unknown-linux-gnu"
    ;;
  *)
    die "unsupported architecture: $RAW_ARCH (supported: x86_64, aarch64)"
    ;;
esac

if [ "$OFFLINE" -eq 1 ] && [ -z "$BUNDLE_DIR" ]; then
  die "--offline requires --from-bundle DIR (or BEGIRA_BUNDLE_DIR)"
fi

if [ -n "$BUNDLE_DIR" ]; then
  [ -d "$BUNDLE_DIR" ] || die "bundle directory does not exist: $BUNDLE_DIR"
fi

compute_sha256() {
  _file="$1"
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$_file" | awk '{print $1}'
  elif command -v shasum >/dev/null 2>&1; then
    shasum -a 256 "$_file" | awk '{print $1}'
  else
    die "neither sha256sum nor shasum is available to verify artifact integrity"
  fi
}

lookup_expected_sha256() {
  _sums_file="$1"
  _target_name="$2"
  _matches=0
  _found=""
  while IFS= read -r _line || [ -n "$_line" ]; do
    case "$_line" in
      *"  $_target_name")
        _digest="${_line%%  *}"
        _name_part="${_line#*  }"
        if [ "$_name_part" = "$_target_name" ]; then
          _matches=$((_matches + 1))
          _found="$_digest"
        fi
        ;;
    esac
  done < "$_sums_file"

  if [ "$_matches" -eq 0 ]; then
    die "checksum entry for '$_target_name' not found in SHA256SUMS"
  fi
  if [ "$_matches" -gt 1 ]; then
    die "duplicate checksum entries for '$_target_name' in SHA256SUMS"
  fi
  case "$_found" in
    *[!0-9a-f]*|"")
      die "invalid sha256 digest format for '$_target_name'"
      ;;
  esac
  if [ "${#_found}" -ne 64 ]; then
    die "invalid sha256 digest length for '$_target_name'"
  fi
  printf '%s\n' "$_found"
}

infer_bundle_version() {
  _sums_file="$1"
  _target="$2"
  _inferred=""
  while IFS= read -r _line || [ -n "$_line" ]; do
    _name_part="${_line#*  }"
    case "$_name_part" in
      "begira-"*"-${_target}.tar.gz")
        _mid="${_name_part#begira-}"
        _ver="${_mid%-"${_target}".tar.gz}"
        if [ -n "$_ver" ]; then
          _inferred="$_ver"
          break
        fi
        ;;
      "begira-"*"-${_target}.tar.zst")
        _mid="${_name_part#begira-}"
        _ver="${_mid%-"${_target}".tar.zst}"
        if [ -n "$_ver" ]; then
          _inferred="$_ver"
          break
        fi
        ;;
    esac
  done < "$_sums_file"
  printf '%s\n' "$_inferred"
}

validate_tar_listing() {
  _archive="$1"
  _listing="$TMP_DIR/tar-listing.txt"
  LC_ALL=C tar -tvf "$_archive" > "$_listing" || die "failed to list archive: $_archive"
  _saw=0
  while IFS= read -r _line || [ -n "$_line" ]; do
    [ -n "$_line" ] || continue
    _saw=1
    case "$_line" in
      -*|d*) ;;
      *) die "archive contains disallowed entry type: $_line" ;;
    esac
    case "$_line" in
      *" -> "*) die "archive contains link entry: $_line" ;;
    esac
    _path="$(printf '%s\n' "$_line" | awk '{print $6}')"
    [ -n "$_path" ] || die "could not parse archive entry: $_line"
    case "$_path" in
      /*|..|../*|*/../*|*/..)
        die "archive contains unsafe path: $_path"
        ;;
    esac
  done < "$_listing"
  [ "$_saw" -eq 1 ] || die "archive is empty: $_archive"
}

download_file() {
  _url="$1"
  _dest="$2"
  if command -v curl >/dev/null 2>&1; then
    curl -fsSL "$_url" -o "$_dest" || die "failed to download $_url"
  elif command -v wget >/dev/null 2>&1; then
    wget -qO "$_dest" "$_url" || die "failed to download $_url"
  else
    die "curl or wget is required for online installation (or use --from-bundle DIR)"
  fi
}

validate_version() {
  _v="$1"
  case "$_v" in
    *[!A-Za-z0-9._+-]*|"")
      die "invalid version string: $_v"
      ;;
  esac
  case "$_v" in
    *..*|.*)
      die "invalid version string: $_v"
      ;;
  esac
}

if [ "$VERSION_SET" -eq 1 ]; then
  validate_version "$VERSION"
fi

TMP_DIR="$(mktemp -d)"

if [ -n "$BUNDLE_DIR" ]; then
  SUMS_PATH="$BUNDLE_DIR/SHA256SUMS"
  [ -f "$SUMS_PATH" ] || die "missing SHA256SUMS in bundle directory: $BUNDLE_DIR"
  if [ "$VERSION_SET" -eq 0 ]; then
    VERSION="$(infer_bundle_version "$SUMS_PATH" "$TARGET")"
    [ -n "$VERSION" ] || die "could not infer version for $TARGET from SHA256SUMS; pass --version VER"
    validate_version "$VERSION"
  fi
  ARCHIVE_TGZ="begira-${VERSION}-${TARGET}.tar.gz"
  ARCHIVE_ZST="begira-${VERSION}-${TARGET}.tar.zst"
  if [ -f "$BUNDLE_DIR/$ARCHIVE_TGZ" ]; then
    ARCHIVE_NAME="$ARCHIVE_TGZ"
    ARCHIVE_PATH="$BUNDLE_DIR/$ARCHIVE_TGZ"
  elif [ -f "$BUNDLE_DIR/$ARCHIVE_ZST" ]; then
    command -v zstd >/dev/null 2>&1 || die "zstd is required to extract $ARCHIVE_ZST"
    ARCHIVE_NAME="$ARCHIVE_ZST"
    ARCHIVE_PATH="$BUNDLE_DIR/$ARCHIVE_ZST"
  else
    die "bundle missing archive for $TARGET v${VERSION} (expected $ARCHIVE_TGZ or $ARCHIVE_ZST)"
  fi
else
  if [ "$VERSION_SET" -eq 0 ]; then
    VERSION="$DEFAULT_VERSION"
    validate_version "$VERSION"
  fi
  BASE_URL="https://github.com/${REPO_SLUG}/releases/download/v${VERSION}"
  ARCHIVE_NAME="begira-${VERSION}-${TARGET}.tar.gz"
  SUMS_PATH="$TMP_DIR/SHA256SUMS"
  ARCHIVE_PATH="$TMP_DIR/$ARCHIVE_NAME"
  info "downloading SHA256SUMS from $BASE_URL/SHA256SUMS"
  download_file "$BASE_URL/SHA256SUMS" "$SUMS_PATH"
  info "downloading $ARCHIVE_NAME from $BASE_URL/$ARCHIVE_NAME"
  download_file "$BASE_URL/$ARCHIVE_NAME" "$ARCHIVE_PATH"
fi

EXPECTED_SHA="$(lookup_expected_sha256 "$SUMS_PATH" "$ARCHIVE_NAME")"
ACTUAL_SHA="$(compute_sha256 "$ARCHIVE_PATH")"
if [ "$ACTUAL_SHA" != "$EXPECTED_SHA" ]; then
  die "SHA-256 mismatch for $ARCHIVE_NAME: expected $EXPECTED_SHA, got $ACTUAL_SHA"
fi
info "verified SHA-256 for $ARCHIVE_NAME ($ACTUAL_SHA)"

validate_tar_listing "$ARCHIVE_PATH"

if [ "$DRY_RUN" -eq 1 ]; then
  info "dry-run: would install begira v${VERSION} (${TARGET}) into $INSTALL_DIR/begira"
  info "dry-run: would install extension zip (if present in archive) into $EXT_DIR"
  if [ "$RUN_SETUP" -eq 1 ]; then
    info "dry-run: would run $INSTALL_DIR/begira setup"
  else
    info "dry-run: setup skipped (default --no-setup)"
  fi
  exit 0
fi

EXTRACT_DIR="$TMP_DIR/extract"
mkdir -p "$EXTRACT_DIR"
case "$ARCHIVE_NAME" in
  *.tar.gz)
    tar --no-same-owner --no-same-permissions -xzf "$ARCHIVE_PATH" -C "$EXTRACT_DIR"
    ;;
  *.tar.zst)
    zstd -d -c "$ARCHIVE_PATH" | tar --no-same-owner --no-same-permissions -xf - -C "$EXTRACT_DIR"
    ;;
  *)
    die "unsupported archive format: $ARCHIVE_NAME"
    ;;
esac

[ -f "$EXTRACT_DIR/begira" ] || die "archive did not contain root 'begira' binary"

mkdir -p "$INSTALL_DIR"
if [ -L "$INSTALL_DIR/begira" ]; then
  die "refusing to overwrite symlinked target binary: $INSTALL_DIR/begira"
fi
BIN_TMP="$(mktemp "$INSTALL_DIR/.begira.tmp.XXXXXX")"
cp "$EXTRACT_DIR/begira" "$BIN_TMP"
chmod 0755 "$BIN_TMP"
mv -f "$BIN_TMP" "$INSTALL_DIR/begira"
BIN_TMP=""
info "installed binary: $INSTALL_DIR/begira"

# Install optional companion browser extension ZIP if present.
EXT_ZIP_FOUND=""
for _cand in "$EXTRACT_DIR"/begira-extension-*.zip; do
  if [ -f "$_cand" ]; then
    EXT_ZIP_FOUND="$_cand"
    break
  fi
done

if [ -n "$EXT_ZIP_FOUND" ]; then
  mkdir -p "$EXT_DIR"
  _ext_base="$(basename "$EXT_ZIP_FOUND")"
  if [ -L "$EXT_DIR/$_ext_base" ]; then
    die "refusing to overwrite symlinked extension archive: $EXT_DIR/$_ext_base"
  fi
  EXT_TMP="$(mktemp "$EXT_DIR/.begira-ext.tmp.XXXXXX")"
  cp "$EXT_ZIP_FOUND" "$EXT_TMP"
  chmod 0644 "$EXT_TMP"
  mv -f "$EXT_TMP" "$EXT_DIR/$_ext_base"
  EXT_TMP=""
  info "installed browser extension archive: $EXT_DIR/$_ext_base"
fi

case ":${PATH:-}:" in
  *":${INSTALL_DIR}:"*) ;;
  *)
    info "note: '$INSTALL_DIR' is not on your PATH; add: export PATH=\"$INSTALL_DIR:\$PATH\""
    ;;
esac

if [ "$RUN_SETUP" -eq 1 ]; then
  info "running $INSTALL_DIR/begira setup..."
  "$INSTALL_DIR/begira" setup
else
  info "next step: run '$INSTALL_DIR/begira setup' (or '$INSTALL_DIR/begira doctor') to configure integrations."
fi
