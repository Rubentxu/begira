#!/usr/bin/env bash
# BEG-160 — Build, package, checksum, generate SBOM, optionally sign,
# and verify Begira Linux release artifacts outside the Git working tree.
#
# Usage:
#   packaging/package-release.sh [options]
#   packaging/package-release.sh --verify-only <stage_dir>
#
# Options:
#   --stage-dir DIR      Output staging directory outside Git (required for build)
#   --target-dir DIR     Cargo target directory outside Git (default: /dev/shm/begira-release-target)
#   --targets LIST       Comma-separated zigbuild targets
#                        (default: x86_64-unknown-linux-gnu.2.28,aarch64-unknown-linux-gnu.2.28)
#   --version VER        Override version assertion (defaults to Cargo.toml version)
#   --skip-build         Reuse pre-built binaries from --target-dir
#   --skip-sbom          Skip CycloneDX SBOM generation (records NOT_RUN in manifest)
#   --skip-sign          Skip cosign signing even if env vars are set (records NOT_RUN)
#   --check-repro        Verify deterministic archive + extension ZIP repacking
#   --verify-only DIR    Strictly verify an existing stage directory (no build)
#   -h, --help           Show this help text
#
# Environment:
#   SOURCE_DATE_EPOCH       Fixed UNIX timestamp >= 315532800 (default: 1704067200)
#   BEGIRA_COSIGN_KEY       Optional cosign private key path/URI (enables key-based signing)
#   BEGIRA_COSIGN_KEYLESS   Set to 1 to opt into keyless OIDC cosign signing
#   BEGIRA_ALLOW_STAGE_IN_REPO  Set to 1 only if intentionally staging inside repo
#   BEGIRA_SKIP_BUILD       Alternative to --skip-build (1 = skip)
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"

DEFAULT_TARGETS="x86_64-unknown-linux-gnu.2.28,aarch64-unknown-linux-gnu.2.28"
STAGE_DIR=""
TARGET_DIR="/dev/shm/begira-release-target"
TARGETS="$DEFAULT_TARGETS"
VERSION_OVERRIDE=""
SKIP_BUILD="${BEGIRA_SKIP_BUILD:-0}"
SKIP_SBOM=0
SKIP_SIGN=0
CHECK_REPRO=0
VERIFY_ONLY_DIR=""
EPOCH="${SOURCE_DATE_EPOCH:-1704067200}"
TMP_SBOM_FILE=""
WORK_TMP=""

cleanup() {
  if [[ -n "$TMP_SBOM_FILE" && -f "$TMP_SBOM_FILE" ]]; then
    rm -f "$TMP_SBOM_FILE"
  fi
  if [[ -n "$WORK_TMP" && -d "$WORK_TMP" ]]; then
    rm -rf "$WORK_TMP"
  fi
}
trap cleanup EXIT

usage() {
  sed -n '2,27p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//'
}

die() {
  echo "package-release: $*" >&2
  exit 1
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --stage-dir)
      [[ $# -ge 2 ]] || die "--stage-dir requires a path"
      STAGE_DIR="$2"
      shift 2
      ;;
    --target-dir)
      [[ $# -ge 2 ]] || die "--target-dir requires a path"
      TARGET_DIR="$2"
      shift 2
      ;;
    --targets)
      [[ $# -ge 2 ]] || die "--targets requires a comma-separated list"
      TARGETS="$2"
      shift 2
      ;;
    --version)
      [[ $# -ge 2 ]] || die "--version requires a version string"
      VERSION_OVERRIDE="$2"
      shift 2
      ;;
    --skip-build)
      SKIP_BUILD=1
      shift
      ;;
    --skip-sbom)
      SKIP_SBOM=1
      shift
      ;;
    --skip-sign)
      SKIP_SIGN=1
      shift
      ;;
    --check-repro)
      CHECK_REPRO=1
      shift
      ;;
    --verify-only)
      [[ $# -ge 2 ]] || die "--verify-only requires a stage directory path"
      VERIFY_ONLY_DIR="$2"
      shift 2
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      die "unknown argument: $1 (use --help)"
      ;;
  esac
done

read_cargo_version() {
  python3 - "$REPO_ROOT/Cargo.toml" <<'PY'
import sys, tomllib
with open(sys.argv[1], "rb") as fh:
    data = tomllib.load(fh)
print(data["package"]["version"])
PY
}

read_pinned_channel() {
  python3 - "$REPO_ROOT/rust-toolchain.toml" <<'PY'
import sys, tomllib
with open(sys.argv[1], "rb") as fh:
    data = tomllib.load(fh)
print(data["toolchain"]["channel"])
PY
}

read_ext_version() {
  python3 - "$REPO_ROOT/extension/manifest.json" <<'PY'
import json, sys
with open(sys.argv[1], "r", encoding="utf-8") as fh:
    data = json.load(fh)
print(data["version"])
PY
}

validate_epoch() {
  if ! [[ "$EPOCH" =~ ^[0-9]+$ ]] || (( EPOCH < 315532800 )); then
    die "SOURCE_DATE_EPOCH must be an integer >= 315532800 (got: $EPOCH)"
  fi
}

is_inside_repo() {
  local candidate="$1"
  python3 - "$REPO_ROOT" "$candidate" <<'PY'
import os, sys
repo = os.path.realpath(sys.argv[1])
cand = os.path.realpath(sys.argv[2])
try:
    common = os.path.commonpath([repo, cand])
except ValueError:
    raise SystemExit(1)
raise SystemExit(0 if common == repo else 1)
PY
}

verify_stage() {
  local dir="$1"
  local expected_ver="$2"
  local expected_ext_ver="$3"

  [[ -d "$dir" ]] || die "verify: stage directory does not exist: $dir"
  [[ -f "$dir/SHA256SUMS" ]] || die "verify: missing SHA256SUMS in $dir"
  [[ -f "$dir/release-manifest.json" ]] || die "verify: missing release-manifest.json in $dir"

  echo "verify: checking SHA256SUMS format, duplicates, and digests..."
  python3 - "$dir" <<'PY'
import os, re, sys

stage = sys.argv[1]
sums_path = os.path.join(stage, "SHA256SUMS")
seen = set()
entries = []
hex64 = re.compile(r"^[0-9a-f]{64}$")

with open(sums_path, "r", encoding="utf-8") as fh:
    lines = fh.read().splitlines()

if not lines:
    raise SystemExit("verify: SHA256SUMS is empty")

for idx, line in enumerate(lines, 1):
    if "  " not in line:
        raise SystemExit(f"verify: malformed SHA256SUMS line {idx}: {line!r}")
    digest, name = line.split("  ", 1)
    if not hex64.match(digest):
        raise SystemExit(f"verify: invalid sha256 digest on line {idx}: {digest!r}")
    if not name or "/" in name or "\\" in name or name in (".", "..") or "\x00" in name:
        raise SystemExit(f"verify: unsafe filename in SHA256SUMS line {idx}: {name!r}")
    if name in seen:
        raise SystemExit(f"verify: duplicate entry in SHA256SUMS: {name}")
    seen.add(name)
    full = os.path.join(stage, name)
    if not os.path.isfile(full) or os.path.islink(full):
        raise SystemExit(f"verify: missing or symlinked artifact listed in SHA256SUMS: {name}")
    entries.append(name)

allowed_extra = {"SHA256SUMS", "release-manifest.json"}
for entry in sorted(os.listdir(stage)):
    if entry in seen or entry in allowed_extra:
        continue
    if entry.endswith((".sig", ".pem", ".bundle")):
        continue
    raise SystemExit(f"verify: unexpected unchecksummed file in stage dir: {entry}")

print(f"verify: SHA256SUMS structure OK ({len(entries)} entries)")
PY

  (cd "$dir" && sha256sum -c --strict SHA256SUMS) || die "verify: sha256sum -c failed"

  echo "verify: checking release-manifest.json, archive layouts, extension zip, and SBOM..."
  python3 - "$dir" "$expected_ver" "$expected_ext_ver" <<'PY'
import json, os, subprocess, sys, zipfile

stage, expected_ver, expected_ext_ver = sys.argv[1], sys.argv[2], sys.argv[3]
manifest_path = os.path.join(stage, "release-manifest.json")
with open(manifest_path, "r", encoding="utf-8") as fh:
    manifest = json.load(fh)

if manifest.get("schema") != "begira.release-manifest/v1":
    raise SystemExit(f"verify: unexpected manifest schema: {manifest.get('schema')!r}")
if manifest.get("version") != expected_ver:
    raise SystemExit(
        f"verify: version mismatch in manifest: got {manifest.get('version')!r}, expected {expected_ver!r}"
    )
if manifest.get("extension_version") != expected_ext_ver:
    raise SystemExit(
        f"verify: extension_version mismatch: got {manifest.get('extension_version')!r}, expected {expected_ext_ver!r}"
    )

sums = {}
with open(os.path.join(stage, "SHA256SUMS"), "r", encoding="utf-8") as fh:
    for line in fh:
        digest, name = line.rstrip("\n").split("  ", 1)
        sums[name] = digest

artifacts = manifest.get("artifacts", [])
if not artifacts:
    raise SystemExit("verify: release-manifest.json lists zero artifacts")

ext_zip_name = f"begira-extension-{expected_ext_ver}.zip"
expected_archive_entries = sorted(["LICENSE", "README.md", "begira", ext_zip_name])

saw_ext_zip = False
saw_tgz = 0
saw_zst = 0

for art in artifacts:
    name = art.get("name", "")
    if name not in sums:
        raise SystemExit(f"verify: manifest artifact missing from SHA256SUMS: {name}")
    if art.get("sha256") != sums[name]:
        raise SystemExit(
            f"verify: manifest sha256 mismatch for {name}: manifest={art.get('sha256')} sums={sums[name]}"
        )
    path = os.path.join(stage, name)
    actual_size = os.path.getsize(path)
    if art.get("size_bytes") != actual_size:
        raise SystemExit(
            f"verify: manifest size mismatch for {name}: manifest={art.get('size_bytes')} actual={actual_size}"
        )
    if name == ext_zip_name:
        saw_ext_zip = True
        with zipfile.ZipFile(path, "r") as zf:
            znames = sorted(zf.namelist())
            expected_z = ["background.js", "content.js", "manifest.json", "popup.html", "popup.js"]
            if znames != expected_z:
                raise SystemExit(f"verify: unexpected extension zip entries: {znames}")
            ext_manifest = json.loads(zf.read("manifest.json").decode("utf-8"))
            if ext_manifest.get("version") != expected_ext_ver:
                raise SystemExit(f"verify: extension manifest version mismatch: {ext_manifest.get('version')!r}")
            for forbidden in ("host_permissions", "optional_host_permissions"):
                if forbidden in ext_manifest:
                    raise SystemExit(f"verify: forbidden field {forbidden} in extension manifest")
            if "debugger" in ext_manifest.get("permissions", []):
                raise SystemExit("verify: forbidden debugger permission in extension manifest")
    elif name.endswith(".tar.gz") or name.endswith(".tar.zst"):
        if name.endswith(".tar.gz"):
            saw_tgz += 1
        else:
            saw_zst += 1
        res = subprocess.run(
            ["tar", "-tvf", path],
            env={**os.environ, "LC_ALL": "C"},
            capture_output=True,
            text=True,
            check=False,
        )
        if res.returncode != 0:
            raise SystemExit(f"verify: failed to list archive {name}: {res.stderr.strip()}")
        found = []
        begira_exec = False
        for line in res.stdout.splitlines():
            line = line.rstrip("\r\n")
            if not line:
                continue
            if line[0] != "-":
                raise SystemExit(f"verify: non-regular entry in {name}: {line}")
            if " -> " in line:
                raise SystemExit(f"verify: link entry in {name}: {line}")
            parts = line.split(None, 5)
            if len(parts) < 6:
                raise SystemExit(f"verify: unparseable tar listing in {name}: {line}")
            perms, entry_path = parts[0], parts[5]
            if entry_path.startswith("/") or ".." in entry_path.split("/") or "/" in entry_path:
                raise SystemExit(f"verify: non-flat or unsafe path in {name}: {entry_path}")
            if entry_path == "begira" and perms.startswith("-rwx"):
                begira_exec = True
            found.append(entry_path)
        if sorted(found) != expected_archive_entries:
            raise SystemExit(f"verify: archive {name} entries {sorted(found)} != {expected_archive_entries}")
        if not begira_exec:
            raise SystemExit(f"verify: begira binary is not executable in {name}")

if not saw_ext_zip:
    raise SystemExit(f"verify: missing {ext_zip_name} in manifest artifacts")
if saw_tgz == 0 or saw_zst == 0:
    raise SystemExit(f"verify: expected both .tar.gz and .tar.zst archives (got tgz={saw_tgz}, zst={saw_zst})")

sbom_info = manifest.get("sbom", {})
if sbom_info.get("status") == "GENERATED":
    sbom_name = sbom_info.get("file", "")
    if sbom_name not in sums:
        raise SystemExit(f"verify: SBOM {sbom_name} missing from SHA256SUMS")
    with open(os.path.join(stage, sbom_name), "r", encoding="utf-8") as fh:
        sbom = json.load(fh)
    if sbom.get("bomFormat") != "CycloneDX":
        raise SystemExit(f"verify: invalid CycloneDX bomFormat: {sbom.get('bomFormat')!r}")
    print(f"verify: SBOM OK ({sbom_name}, specVersion={sbom.get('specVersion')}, components={len(sbom.get('components', []))})")

print(f"verify: manifest and archive layout OK ({saw_tgz} .tar.gz, {saw_zst} .tar.zst, extension={ext_zip_name})")
PY

  # Smoke-check the host-architecture binary if present in the stage directory.
  local host_arch host_tgz
  host_arch="$(uname -m)"
  host_tgz="$dir/begira-${expected_ver}-${host_arch}-unknown-linux-gnu.tar.gz"
  if [[ -f "$host_tgz" ]]; then
    local smoke_tmp
    smoke_tmp="$(mktemp -d)"
    tar -xzf "$host_tgz" -C "$smoke_tmp" begira
    local got_ver
    got_ver="$("$smoke_tmp/begira" --version)"
    rm -rf "$smoke_tmp"
    if [[ "$got_ver" != "begira ${expected_ver}" ]]; then
      die "verify: host binary --version returned '$got_ver', expected 'begira ${expected_ver}'"
    fi
    echo "verify: host binary smoke OK ($got_ver)"
  fi

  echo "verify: PASS ($dir)"
}

select_toolchain_for_target() {
  local rust_target="$1"
  local pinned_channel="$2"
  local pinned_ver stable_ver

  pinned_ver="$(rustc +"$pinned_channel" --version)"
  if grep -Fxq "$rust_target" < <(rustup target list --installed --toolchain "$pinned_channel"); then
    SELECTED_TC="$pinned_channel"
    SELECTED_VER="$pinned_ver"
    return 0
  fi

  if grep -q '^stable' < <(rustup toolchain list); then
    stable_ver="$(rustc +stable --version)"
    if [[ "$stable_ver" == "$pinned_ver" ]] && grep -Fxq "$rust_target" < <(rustup target list --installed --toolchain stable); then
      SELECTED_TC="stable"
      SELECTED_VER="$stable_ver"
      echo "toolchain: target '$rust_target' absent on '$pinned_channel', using '+stable' (exact compiler match: $stable_ver)"
      return 0
    fi
    die "target '$rust_target' missing on '$pinned_channel' ($pinned_ver); '+stable' is '$stable_ver' or lacks target"
  fi

  die "target '$rust_target' not installed on pinned toolchain '$pinned_channel' ($pinned_ver)"
}

pack_tarballs() {
  local pkg_dir="$1"
  local out_prefix="$2"
  local ext_zip_name="$3"

  local -a entries
  entries=("LICENSE" "README.md" "begira" "$ext_zip_name")

  # Deterministic GNU tar stream piped into deterministic gzip (-n) and single-threaded zstd (-T1).
  LC_ALL=C tar \
    --sort=name \
    --mtime="@${EPOCH}" \
    --owner=0 \
    --group=0 \
    --numeric-owner \
    -cf - \
    -C "$pkg_dir" \
    "${entries[@]}" \
    | gzip -n -9 > "${out_prefix}.tar.gz"

  LC_ALL=C tar \
    --sort=name \
    --mtime="@${EPOCH}" \
    --owner=0 \
    --group=0 \
    --numeric-owner \
    -cf - \
    -C "$pkg_dir" \
    "${entries[@]}" \
    | zstd -f -q -9 -T1 --no-progress -o "${out_prefix}.tar.zst"
}

VERSION="${VERSION_OVERRIDE:-$(read_cargo_version)}"
EXT_VERSION="$(read_ext_version)"
PINNED_CHANNEL="$(read_pinned_channel)"

if [[ -n "$VERIFY_ONLY_DIR" ]]; then
  verify_stage "$VERIFY_ONLY_DIR" "$VERSION" "$EXT_VERSION"
  exit 0
fi

validate_epoch
[[ -n "$STAGE_DIR" ]] || die "--stage-dir is required (or use --verify-only <dir>)"

for cmd in cargo zig tar gzip zstd sha256sum python3; do
  command -v "$cmd" >/dev/null 2>&1 || die "required tool not found: $cmd"
done
if ! command -v cargo-zigbuild >/dev/null 2>&1; then
  die "required tool not found: cargo-zigbuild"
fi

mkdir -p "$STAGE_DIR"
if [[ "${BEGIRA_ALLOW_STAGE_IN_REPO:-0}" != "1" ]] && is_inside_repo "$STAGE_DIR"; then
  die "refusing to stage artifacts inside Git repository ($STAGE_DIR); pass a path outside Git"
fi

if [[ "$SKIP_BUILD" != "1" ]]; then
  mkdir -p "$TARGET_DIR"
  if is_inside_repo "$TARGET_DIR"; then
    die "refusing to use cargo target dir inside Git repository ($TARGET_DIR)"
  fi
fi

# Clean stage dir of prior artifacts from the same run? Refuse non-empty unexpected files only if not overwriting cleanly.
WORK_TMP="$(mktemp -d)"

GIT_SHA="$(git -C "$REPO_ROOT" rev-parse HEAD)"
GIT_DIRTY="false"
if [[ -n "$(git -C "$REPO_ROOT" status --porcelain)" ]]; then
  GIT_DIRTY="true"
fi

echo "packaging: begira v${VERSION} (ext v${EXT_VERSION}) sha=${GIT_SHA} dirty=${GIT_DIRTY} epoch=${EPOCH}"
echo "packaging: stage=${STAGE_DIR}"

# 1. Build reproducible browser extension ZIP once.
EXT_ZIP_NAME="begira-extension-${EXT_VERSION}.zip"
EXT_ZIP_PATH="$STAGE_DIR/$EXT_ZIP_NAME"
SOURCE_DATE_EPOCH="$EPOCH" "$REPO_ROOT/extension/package-extension.sh" --out "$EXT_ZIP_PATH"

EXT_REPRO_STATUS="NOT_RUN"
if [[ "$CHECK_REPRO" == "1" ]]; then
  EXT_ZIP_CHECK="$WORK_TMP/$EXT_ZIP_NAME"
  SOURCE_DATE_EPOCH="$EPOCH" "$REPO_ROOT/extension/package-extension.sh" --out "$EXT_ZIP_CHECK"
  h1="$(sha256sum "$EXT_ZIP_PATH" | awk '{print $1}')"
  h2="$(sha256sum "$EXT_ZIP_CHECK" | awk '{print $1}')"
  if [[ "$h1" != "$h2" ]]; then
    die "reproducibility check failed for $EXT_ZIP_NAME ($h1 != $h2)"
  fi
  EXT_REPRO_STATUS="PASS"
  echo "repro: $EXT_ZIP_NAME deterministic ($h1)"
fi

# 2. Build (once per SHA) and package each target.
IFS=',' read -r -a TARGET_LIST <<< "$TARGETS"
TOOLCHAIN_RECORDS_FILE="$WORK_TMP/toolchains.jsonl"
REPRO_RECORDS_FILE="$WORK_TMP/repro.jsonl"
: > "$TOOLCHAIN_RECORDS_FILE"
: > "$REPRO_RECORDS_FILE"

for raw_target in "${TARGET_LIST[@]}"; do
  zig_target="$(echo "$raw_target" | tr -d '[:space:]')"
  [[ -n "$zig_target" ]] || continue
  rust_target="${zig_target%%.[0-9]*}"
  glibc_floor=""
  if [[ "$zig_target" != "$rust_target" ]]; then
    glibc_floor="${zig_target#"${rust_target}".}"
  fi

  select_toolchain_for_target "$rust_target" "$PINNED_CHANNEL"
  echo "toolchain: ${rust_target} -> ${SELECTED_TC} (${SELECTED_VER})"

  bin_path="$TARGET_DIR/$rust_target/release/begira"
  if [[ "$SKIP_BUILD" != "1" ]]; then
    echo "build: cargo zigbuild --locked --release --target ${zig_target} (default profile: wasm-analyzer)"
    RUSTUP_TOOLCHAIN="$SELECTED_TC" cargo zigbuild \
      --manifest-path "$REPO_ROOT/Cargo.toml" \
      --locked \
      --release \
      --target "$zig_target" \
      --target-dir "$TARGET_DIR"
  fi
  [[ -f "$bin_path" ]] || die "expected built binary missing: $bin_path"

  pkg_dir="$WORK_TMP/pkg-${rust_target}"
  mkdir -p "$pkg_dir"
  cp "$bin_path" "$pkg_dir/begira"
  chmod 0755 "$pkg_dir/begira"
  cp "$EXT_ZIP_PATH" "$pkg_dir/$EXT_ZIP_NAME"
  chmod 0644 "$pkg_dir/$EXT_ZIP_NAME"
  cp "$REPO_ROOT/LICENSE" "$pkg_dir/LICENSE"
  chmod 0644 "$pkg_dir/LICENSE"
  cp "$REPO_ROOT/README.md" "$pkg_dir/README.md"
  chmod 0644 "$pkg_dir/README.md"

  out_prefix="$STAGE_DIR/begira-${VERSION}-${rust_target}"
  pack_tarballs "$pkg_dir" "$out_prefix" "$EXT_ZIP_NAME"
  echo "staged: ${out_prefix}.tar.gz"
  echo "staged: ${out_prefix}.tar.zst"

  python3 - "$rust_target" "$zig_target" "$glibc_floor" "$SELECTED_TC" "$SELECTED_VER" >> "$TOOLCHAIN_RECORDS_FILE" <<'PY'
import json, sys
print(json.dumps({
    "rust_target": sys.argv[1],
    "zig_target": sys.argv[2],
    "glibc_floor": sys.argv[3] or None,
    "toolchain": sys.argv[4],
    "rustc_version": sys.argv[5],
}))
PY

  if [[ "$CHECK_REPRO" == "1" ]]; then
    repro_prefix="$WORK_TMP/repro-${rust_target}"
    pack_tarballs "$pkg_dir" "$repro_prefix" "$EXT_ZIP_NAME"
    gz1="$(sha256sum "${out_prefix}.tar.gz" | awk '{print $1}')"
    gz2="$(sha256sum "${repro_prefix}.tar.gz" | awk '{print $1}')"
    zst1="$(sha256sum "${out_prefix}.tar.zst" | awk '{print $1}')"
    zst2="$(sha256sum "${repro_prefix}.tar.zst" | awk '{print $1}')"
    if [[ "$gz1" != "$gz2" ]]; then
      die "reproducibility check failed for begira-${VERSION}-${rust_target}.tar.gz ($gz1 != $gz2)"
    fi
    if [[ "$zst1" != "$zst2" ]]; then
      die "reproducibility check failed for begira-${VERSION}-${rust_target}.tar.zst ($zst1 != $zst2)"
    fi
    echo "repro: ${rust_target} archives deterministic (gz=$gz1, zst=$zst1)"
    python3 - "$rust_target" "$gz1" "$zst1" >> "$REPRO_RECORDS_FILE" <<'PY'
import json, sys
print(json.dumps({
    "target": sys.argv[1],
    "tar_gz_sha256": sys.argv[2],
    "tar_zst_sha256": sys.argv[3],
    "status": "PASS",
}))
PY
  fi
done

# 3. Generate CycloneDX SBOM (default features matching release binary).
SBOM_NAME="begira-${VERSION}-sbom.cdx.json"
SBOM_STATUS="NOT_RUN"
SBOM_REASON="Skipped via --skip-sbom"

if [[ "$SKIP_SBOM" != "1" ]]; then
  if command -v cargo-cyclonedx >/dev/null 2>&1; then
    sbom_stem="begira-${VERSION}-sbom-tmp-$$"
    TMP_SBOM_FILE="$REPO_ROOT/${sbom_stem}.json"
    echo "sbom: generating CycloneDX 1.5 JSON via cargo-cyclonedx..."
    SOURCE_DATE_EPOCH="$EPOCH" cargo cyclonedx \
      --manifest-path "$REPO_ROOT/Cargo.toml" \
      --format json \
      --spec-version 1.5 \
      --override-filename "$sbom_stem" \
      --target x86_64-unknown-linux-gnu
    [[ -f "$TMP_SBOM_FILE" ]] || die "cargo-cyclonedx did not produce $TMP_SBOM_FILE"
    mv "$TMP_SBOM_FILE" "$STAGE_DIR/$SBOM_NAME"
    TMP_SBOM_FILE=""
    SBOM_STATUS="GENERATED"
    SBOM_REASON="cargo-cyclonedx 1.5 JSON for default feature set (wasm-analyzer)"
  else
    SBOM_STATUS="NOT_RUN"
    SBOM_REASON="cargo-cyclonedx not installed"
    echo "sbom: NOT_RUN ($SBOM_REASON)"
  fi
fi

# 4. Generate deterministic SHA256SUMS over staged distributable files.
echo "checksums: writing SHA256SUMS..."
SUM_FILES=()
while IFS= read -r -d '' f; do
  base="$(basename "$f")"
  case "$base" in
    SHA256SUMS|release-manifest.json|*.sig|*.pem|*.bundle) continue ;;
    *) SUM_FILES+=("$base") ;;
  esac
done < <(find "$STAGE_DIR" -maxdepth 1 -type f -print0 | LC_ALL=C sort -z)

[[ "${#SUM_FILES[@]}" -gt 0 ]] || die "no files staged to checksum"
(cd "$STAGE_DIR" && sha256sum "${SUM_FILES[@]}" > SHA256SUMS)
(cd "$STAGE_DIR" && sha256sum -c --strict SHA256SUMS >/dev/null)

# 5. Optional cosign signing (never fakes signatures or SLSA provenance).
SIGNING_STATUS="NOT_RUN"
SIGNING_MODE="none"
SIGNING_REASON="No BEGIRA_COSIGN_KEY configured and BEGIRA_COSIGN_KEYLESS!=1"

if [[ "$SKIP_SIGN" == "1" ]]; then
  SIGNING_REASON="Skipped via --skip-sign"
elif [[ -n "${BEGIRA_COSIGN_KEY:-}" ]]; then
  command -v cosign >/dev/null 2>&1 || die "BEGIRA_COSIGN_KEY set but cosign is not installed"
  echo "signing: signing SHA256SUMS with cosign key..."
  cosign sign-blob --yes \
    --key "$BEGIRA_COSIGN_KEY" \
    --output-signature "$STAGE_DIR/SHA256SUMS.sig" \
    "$STAGE_DIR/SHA256SUMS"
  SIGNING_STATUS="SIGNED"
  SIGNING_MODE="cosign-key"
  SIGNING_REASON="SHA256SUMS signed with configured key"
elif [[ "${BEGIRA_COSIGN_KEYLESS:-0}" == "1" ]]; then
  command -v cosign >/dev/null 2>&1 || die "BEGIRA_COSIGN_KEYLESS=1 but cosign is not installed"
  echo "signing: signing SHA256SUMS with keyless cosign..."
  cosign sign-blob --yes \
    --output-signature "$STAGE_DIR/SHA256SUMS.sig" \
    --output-certificate "$STAGE_DIR/SHA256SUMS.pem" \
    "$STAGE_DIR/SHA256SUMS"
  SIGNING_STATUS="SIGNED"
  SIGNING_MODE="cosign-keyless"
  SIGNING_REASON="SHA256SUMS signed with keyless OIDC"
else
  echo "signing: NOT_RUN ($SIGNING_REASON)"
fi

# 6. Write release-manifest.json.
python3 - "$STAGE_DIR" "$VERSION" "$EXT_VERSION" "$GIT_SHA" "$GIT_DIRTY" "$EPOCH" \
  "$PINNED_CHANNEL" "$SBOM_STATUS" "$SBOM_NAME" "$SBOM_REASON" \
  "$SIGNING_STATUS" "$SIGNING_MODE" "$SIGNING_REASON" \
  "$CHECK_REPRO" "$EXT_REPRO_STATUS" "$TOOLCHAIN_RECORDS_FILE" "$REPRO_RECORDS_FILE" <<'PY'
import json, os, sys

(
    stage, version, ext_version, git_sha, git_dirty, epoch,
    pinned_channel, sbom_status, sbom_name, sbom_reason,
    signing_status, signing_mode, signing_reason,
    check_repro, ext_repro_status, tc_file, repro_file,
) = sys.argv[1:]

with open(tc_file, "r", encoding="utf-8") as fh:
    toolchains = [json.loads(line) for line in fh if line.strip()]
with open(repro_file, "r", encoding="utf-8") as fh:
    repro_targets = [json.loads(line) for line in fh if line.strip()]

artifacts = []
with open(os.path.join(stage, "SHA256SUMS"), "r", encoding="utf-8") as fh:
    for line in fh:
        digest, name = line.rstrip("\n").split("  ", 1)
        path = os.path.join(stage, name)
        artifacts.append({
            "name": name,
            "size_bytes": os.path.getsize(path),
            "sha256": digest,
        })

manifest = {
    "schema": "begira.release-manifest/v1",
    "name": "begira",
    "version": version,
    "extension_version": ext_version,
    "git_sha": git_sha,
    "git_dirty": git_dirty == "true",
    "source_date_epoch": int(epoch),
    "profile": {
        "default_features": ["wasm-analyzer"],
        "excluded_features": ["jev-real"],
        "lockfile_mode": "--locked",
    },
    "pinned_toolchain_channel": pinned_channel,
    "toolchains": toolchains,
    "artifacts": artifacts,
    "sbom": {
        "status": sbom_status,
        "file": sbom_name if sbom_status == "GENERATED" else None,
        "detail": sbom_reason,
    },
    "signing": {
        "status": signing_status,
        "mode": signing_mode,
        "detail": signing_reason,
    },
    "slsa_provenance": {
        "status": "NOT_RUN",
        "detail": "Local release pipeline does not mint SLSA provenance attestations.",
    },
    "reproducibility": {
        "status": "PASS" if (check_repro == "1" and ext_repro_status == "PASS" and all(r["status"] == "PASS" for r in repro_targets)) else "NOT_RUN",
        "scope": "archive_and_extension_determinism" if check_repro == "1" else "none",
        "extension_zip_determinism": ext_repro_status,
        "archives": repro_targets,
        "full_clean_compiler_rebuild_repro": "NOT_RUN",
    },
    "remote_publish": {
        "status": "NOT_RUN",
        "detail": "Staging only; remote GitHub Releases upload requires explicit BEGIRA_ALLOW_PUBLISH=1.",
    },
}

out_path = os.path.join(stage, "release-manifest.json")
with open(out_path, "w", encoding="utf-8") as fh:
    json.dump(manifest, fh, indent=2)
    fh.write("\n")
PY

# 7. Self-verify staged artifacts before returning success.
verify_stage "$STAGE_DIR" "$VERSION" "$EXT_VERSION"
