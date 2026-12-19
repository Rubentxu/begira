#!/usr/bin/env bash
# BEG-007 / BEG-158 — Register or remove the Begira Native Messaging host
# manifest at user level (no sudo) on Linux:
#   chrome:   ~/.config/google-chrome/NativeMessagingHosts/com.begira.tab.json
#   chromium: ~/.config/chromium/NativeMessagingHosts/com.begira.tab.json
#   brave:    ~/.config/BraveSoftware/Brave-Browser/NativeMessagingHosts/com.begira.tab.json
#   edge:     ~/.config/microsoft-edge/NativeMessagingHosts/com.begira.tab.json
#
# Usage:
#   cargo build --release
#   extension/install-host.sh [--bin PATH] [--extension-id ID]
#                             [--browser chrome|chromium|brave|edge|all]
#                             [--dry-run] [--uninstall]
#
# By default (no --browser), install writes to Chrome and any other
# supported browser whose config directory already exists.
# Without --extension-id, a visible placeholder is written that Chromium
# rejects until replaced with the real extension ID.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
HOST_MANIFEST_NAME="com.begira.tab.json"
BIN=""
BIN_EXPLICIT=0
EXT_ID="${BEGIRA_EXTENSION_ID:-}"
BROWSER=""
DRY_RUN=0
UNINSTALL=0

while [[ $# -gt 0 ]]; do
  case "$1" in
    --bin)
      [[ $# -ge 2 ]] || { echo "install-host: --bin requires a path" >&2; exit 2; }
      BIN="$2"
      BIN_EXPLICIT=1
      shift 2
      ;;
    --extension-id)
      [[ $# -ge 2 ]] || { echo "install-host: --extension-id requires an ID" >&2; exit 2; }
      EXT_ID="$2"
      shift 2
      ;;
    --browser)
      [[ $# -ge 2 ]] || { echo "install-host: --browser requires chrome|chromium|brave|edge|all" >&2; exit 2; }
      BROWSER="$2"
      shift 2
      ;;
    --dry-run)
      DRY_RUN=1
      shift
      ;;
    --uninstall)
      UNINSTALL=1
      shift
      ;;
    -h|--help)
      sed -n '2,18p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//'
      exit 0
      ;;
    *)
      echo "install-host: unknown argument: $1 (use --help)" >&2
      exit 2
      ;;
  esac
done

browser_config_dir() {
  case "$1" in
    chrome)   printf '%s\n' "$HOME/.config/google-chrome" ;;
    chromium) printf '%s\n' "$HOME/.config/chromium" ;;
    brave)    printf '%s\n' "$HOME/.config/BraveSoftware/Brave-Browser" ;;
    edge)     printf '%s\n' "$HOME/.config/microsoft-edge" ;;
    *)        return 1 ;;
  esac
}

TARGET_BROWSERS=()
if [[ -n "$BROWSER" ]]; then
  case "$BROWSER" in
    chrome|chromium|brave|edge)
      TARGET_BROWSERS=("$BROWSER")
      ;;
    all)
      TARGET_BROWSERS=(chrome chromium brave edge)
      ;;
    *)
      echo "install-host: unknown browser: $BROWSER (expected chrome|chromium|brave|edge|all)" >&2
      exit 2
      ;;
  esac
else
  TARGET_BROWSERS=(chrome)
  for b in chromium brave edge; do
    cfg="$(browser_config_dir "$b")"
    if [[ -d "$cfg" ]]; then
      TARGET_BROWSERS+=("$b")
    fi
  done
fi

if (( UNINSTALL == 1 )); then
  for b in "${TARGET_BROWSERS[@]}"; do
    cfg="$(browser_config_dir "$b")"
    out="$cfg/NativeMessagingHosts/$HOST_MANIFEST_NAME"
    if (( DRY_RUN == 1 )); then
      if [[ -e "$out" || -L "$out" ]]; then
        echo "dry-run uninstall ($b): would remove $out"
      else
        echo "dry-run uninstall ($b): not installed ($out)"
      fi
    elif [[ -e "$out" || -L "$out" ]]; then
      rm -f "$out"
      echo "removed ($b): $out"
    else
      echo "not installed ($b): $out"
    fi
  done
  exit 0
fi

if (( BIN_EXPLICIT == 1 )); then
  if [[ ! -x "$BIN" ]]; then
    echo "install-host: explicit --bin path is not executable: $BIN" >&2
    exit 1
  fi
else
  if [[ -z "$BIN" ]]; then
    BIN="$(command -v begira || true)"
  fi
  if [[ -z "$BIN" || ! -x "$BIN" ]]; then
    for candidate in "$SCRIPT_DIR/../target/release/begira" "$SCRIPT_DIR/../target/debug/begira"; do
      if [[ -x "$candidate" ]]; then
        BIN="$candidate"
        break
      fi
    done
  fi
  if [[ -z "$BIN" || ! -x "$BIN" ]]; then
    echo "install-host: could not find an executable begira binary." >&2
    echo "  Build one: cargo build --release   (or pass --bin PATH)" >&2
    exit 1
  fi
fi
# Chromium requires an absolute path in the native host manifest.
BIN="$(cd "$(dirname "$BIN")" && pwd)/$(basename "$BIN")"

if [[ -n "$EXT_ID" ]]; then
  ALLOWED_ORIGIN="chrome-extension://$EXT_ID/"
else
  ALLOWED_ORIGIN="chrome-extension://REPLACE-WITH-EXTENSION-ID/"
  echo "install-host: NO --extension-id provided; a placeholder will be written until replaced." >&2
fi

render_manifest() {
  if command -v python3 >/dev/null 2>&1; then
    BEGIRA_BIN="$BIN" ALLOWED_ORIGIN="$ALLOWED_ORIGIN" python3 - <<'PY'
import json, os
manifest = {
    "name": "com.begira.tab",
    "description": "Begira: read-only sharing for the chosen tab (Native Messaging).",
    "path": os.environ["BEGIRA_BIN"],
    "type": "stdio",
    "allowed_origins": [os.environ["ALLOWED_ORIGIN"]],
}
print(json.dumps(manifest, indent=2))
PY
  else
    # Fallback without python3: minimal escaping for quotes and backslashes.
    local esc_bin="${BIN//\\/\\\\}"; esc_bin="${esc_bin//\"/\\\"}"
    local esc_origin="${ALLOWED_ORIGIN//\\/\\\\}"; esc_origin="${esc_origin//\"/\\\"}"
    printf '{\n  "name": "com.begira.tab",\n  "description": "Begira: read-only sharing for the chosen tab (Native Messaging).",\n  "path": "%s",\n  "type": "stdio",\n  "allowed_origins": ["%s"]\n}\n' \
      "$esc_bin" "$esc_origin"
  fi
}

MANIFEST_JSON="$(render_manifest)"

for b in "${TARGET_BROWSERS[@]}"; do
  cfg="$(browser_config_dir "$b")"
  dir="$cfg/NativeMessagingHosts"
  out="$dir/$HOST_MANIFEST_NAME"
  if (( DRY_RUN == 1 )); then
    echo "dry-run install ($b): would write $out (path=$BIN)"
  else
    mkdir -p "$dir"
    printf '%s\n' "$MANIFEST_JSON" > "$out"
    chmod 0644 "$out"
    echo "installed ($b): $out (path=$BIN)"
  fi
done

if [[ -z "$EXT_ID" ]]; then
  cat >&2 <<'EOF'
install-host: next step (required for the browser to accept the native host):
  1. Open chrome://extensions and enable Developer mode.
  2. Click "Load unpacked" and choose the extension/ folder (or load the packaged extension).
  3. Copy the 32-character extension ID and re-run:
       extension/install-host.sh --extension-id <ID>
  4. Reload the extension if the browser already had it open.
EOF
fi
if (( DRY_RUN == 1 )); then
  echo "install-host: dry-run complete (no files modified)."
else
  echo "install-host: done. Open an http(s) tab, click the Begira icon, and share the tab."
fi
