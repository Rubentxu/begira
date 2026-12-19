#!/usr/bin/env bash
# BEG-158 — Build a reproducible ZIP bundle of the Begira browser extension.
#
# Usage:
#   extension/package-extension.sh [--out PATH]
#
# Environment:
#   SOURCE_DATE_EPOCH  Fixed UNIX timestamp (>= 315532800, default: 1704067200).
#
# Included runtime files (sorted):
#   background.js, content.js, manifest.json, popup.html, popup.js
#
# Excluded:
#   tests/, README.md, install-host.sh, package-extension.sh,
#   native-host-manifest.json, and unreferenced QA modules
#   (atspi-guide.js, ax-inspect.js, style-inspect.js).
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
OUT=""
EPOCH="${SOURCE_DATE_EPOCH:-1704067200}"

while [[ $# -gt 0 ]]; do
  case "$1" in
    --out)
      [[ $# -ge 2 ]] || { echo "package-extension: --out requires a file path" >&2; exit 2; }
      OUT="$2"
      shift 2
      ;;
    -h|--help)
      sed -n '2,16p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//'
      exit 0
      ;;
    *)
      echo "package-extension: unknown argument: $1 (use --help)" >&2
      exit 2
      ;;
  esac
done

if ! [[ "$EPOCH" =~ ^[0-9]+$ ]] || (( EPOCH < 315532800 )); then
  echo "package-extension: SOURCE_DATE_EPOCH must be an integer >= 315532800 (got: $EPOCH)" >&2
  exit 2
fi

if ! command -v python3 >/dev/null 2>&1; then
  echo "package-extension: python3 is required to build a reproducible ZIP archive" >&2
  exit 1
fi

RUNTIME_FILES=(
  background.js
  content.js
  manifest.json
  popup.html
  popup.js
)

for rel in "${RUNTIME_FILES[@]}"; do
  if [[ ! -f "$SCRIPT_DIR/$rel" ]]; then
    echo "package-extension: missing required runtime file: $SCRIPT_DIR/$rel" >&2
    exit 1
  fi
done

if [[ -z "$OUT" ]]; then
  VERSION="$(python3 - "$SCRIPT_DIR/manifest.json" <<'PY'
import json, sys
with open(sys.argv[1], "r", encoding="utf-8") as fh:
    data = json.load(fh)
print(data["version"])
PY
)"
  OUT="$REPO_ROOT/dist/begira-extension-${VERSION}.zip"
fi

mkdir -p "$(dirname "$OUT")"

python3 - "$SCRIPT_DIR" "$OUT" "$EPOCH" "${RUNTIME_FILES[@]}" <<'PY'
import datetime
import hashlib
import json
import os
import sys
import zipfile

ext_dir = sys.argv[1]
out_path = sys.argv[2]
epoch = int(sys.argv[3])
files = sorted(sys.argv[4:])

# Guard production manifest invariants before packaging.
with open(os.path.join(ext_dir, "manifest.json"), "r", encoding="utf-8") as fh:
    manifest = json.load(fh)

if "host_permissions" in manifest:
    raise SystemExit("package-extension: refusing to package manifest with host_permissions")
if "optional_host_permissions" in manifest:
    raise SystemExit("package-extension: refusing to package manifest with optional_host_permissions")
perms = list(manifest.get("permissions", []))
if "debugger" in perms or "host_permissions" in perms:
    raise SystemExit("package-extension: refusing to package manifest with forbidden permissions")

dt = datetime.datetime.fromtimestamp(epoch, tz=datetime.timezone.utc)
zip_time = (dt.year, dt.month, dt.day, dt.hour, dt.minute, dt.second)

tmp_path = out_path + ".tmp"
try:
    with zipfile.ZipFile(tmp_path, "w", compression=zipfile.ZIP_DEFLATED, compresslevel=9) as zf:
        for rel in files:
            src = os.path.join(ext_dir, rel)
            with open(src, "rb") as fh:
                payload = fh.read()
            info = zipfile.ZipInfo(filename=rel, date_time=zip_time)
            info.create_system = 3  # Unix
            info.external_attr = (0o100644 << 16)
            info.compress_type = zipfile.ZIP_DEFLATED
            zf.writestr(info, payload, compress_type=zipfile.ZIP_DEFLATED, compresslevel=9)
    os.replace(tmp_path, out_path)
finally:
    if os.path.exists(tmp_path):
        os.unlink(tmp_path)

h = hashlib.sha256()
with open(out_path, "rb") as fh:
    for chunk in iter(lambda: fh.read(65536), b""):
        h.update(chunk)

print(f"{h.hexdigest()}  {out_path}")
PY
