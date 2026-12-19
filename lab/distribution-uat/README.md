# BEG-163 — Clean Consumer Verification (`lab/distribution-uat`)

Reproducible, stdlib-only Python consumer verification harness for **staged Begira release artifacts** (zero rebuild from source). Validates offline installation, CLI behavior, live PTY observation, real MCP stdio handshake, selective capability setup, MV3 extension + `tab-host` Native Messaging framing, `N-1 -> N` atomic update with corrupt/mismatch rejection, clean `uninstall` preserving user data, and honest reporting of blocked/unrun checks.

> [!NOTE]
> `/lab/` is marked `export-ignore` in `.gitattributes`, so this harness and its reports are excluded from automatic GitHub source archives.

## Usage

```bash
# Default: auto-selects offline Podman (docker.io/library/debian:bookworm-slim)
# when cached, otherwise falls back to sanitized `env -i`.
python3 lab/distribution-uat/verify_consumer.py \
  --bundle-dir /dev/shm/beg-160-stage/v0.1.0 \
  --installer packaging/install.sh \
  --out-json lab/distribution-uat/results.json

# Force sanitized `env -i` fallback (no container runtime):
python3 lab/distribution-uat/verify_consumer.py --isolation sanitized-env
```

### PipelineK integration (optional post-stage gate)

`packaging/release.pipeline.kts` is left untouched in BEG-163 so BEG-160's verified pipeline definition stays stable. After `stage("verify-stage")`, run:

```bash
python3 lab/distribution-uat/verify_consumer.py \
  --bundle-dir "${BEGIRA_STAGE_DIR:-/dev/shm/beg-160-stage/v0.1.0}" \
  --installer packaging/install.sh \
  --out-json lab/distribution-uat/results.json
```

Exit code is `0` when zero `FAIL` checks occur (`BLOCKED` and `NOT_RUN` checks are reported explicitly and never converted to `PASS`).

## Latest Measured Run

- **Schema:** `begira.consumer-verification/v1` (`results.json`)
- **Timestamp (UTC):** `2026-12-19T19:55:14Z`
- **Version:** `0.1.0`
- **Verifier repo SHA:** `e844032844f415519aadde2805f065d37d79f71b`
- **Artifact source SHA:** `b767fbbff2d844cc373f30590dde7a90bc80cc85` (`git_dirty: true`, staged by BEG-160)
- **Bundle dir:** `/dev/shm/beg-160-stage/v0.1.0`
- **Isolation:** `podman` — offline container `docker.io/library/debian:bookworm-slim` (`--pull=never --network=none --security-opt label=disable`, `GLIBC 2.36-9+deb12u14`, `rustc`/`cargo` absent)
- **Host:** `Linux 7.3.6-ogc4.1.fc45.x86_64` (`x86_64`), Python `3.15.2`
- **Summary:** `PASS=21`, `FAIL=0`, `BLOCKED=1`, `NOT_RUN=6`

### Artifact Sizes & Digests

| Artifact | Size (bytes) | SHA-256 |
| --- | ---: | --- |
| `begira-0.1.0-x86_64-unknown-linux-gnu.tar.gz` | 5,224,976 | `09fd4c32d530926e481c5cd55d3275452ebcd364a04910bcbb32152785688528` |
| `begira-0.1.0-x86_64-unknown-linux-gnu.tar.zst` | 4,470,558 | `2d241239c4a3692481f00e1a41e9c024d13d3932d091fbece5fc0113be032044` |
| `begira-0.1.0-aarch64-unknown-linux-gnu.tar.gz` | 4,422,606 | `028f041b481e0a085abc6d389077952f3b4de1340279f7999aec0547c6716812` |
| `begira-0.1.0-aarch64-unknown-linux-gnu.tar.zst` | 3,879,920 | `60a90d2d2f973d6b35ecf1dd3d87ca784ee5663772e76e26d7a5af2692898fcc` |
| `begira-extension-0.1.0.zip` | 18,398 | `ca4b2f71e9f24f9fc4060dc69aa05e4b5db031eb2581c658d3c3d9eb7e05ca41` |
| `begira-0.1.0-sbom.cdx.json` | 131,665 | `dc92250f4ce81a11ef84be02ec46b67369a365c0e200b67462855775957cd134` |
| Extracted binary (`x86_64-unknown-linux-gnu`) | 14,908,176 | `1909867559b44181...` (`tar.gz` == `tar.zst`) |
| Extracted binary (`aarch64-unknown-linux-gnu`) | 11,248,096 | (ELF64 `aarch64` verified statically) |

### Performance & Resource Metrics

- **Offline install (`packaging/install.sh` inside Podman):** `453.26 ms`
- **Container `podman exec` wall-clock startup latency (includes `podman exec` overhead):**
  - `begira version`: `224.74 ms`
  - `begira --version`: `185.39 ms`
  - `begira capabilities --json`: `186.34 ms`
  - `begira doctor --json`: `171.85 ms`
- **Host `env -i` direct `os.wait4` (`ru_maxrss`) measurements (`measurement_scope: "host_env_i_wait4_ru_maxrss"`):**

| Command | Exit | Elapsed (ms) | Peak RSS (KiB) | Peak RSS (MiB) |
| --- | ---: | ---: | ---: | ---: |
| `begira version` | 0 | 4.63 | 16,932 | 16.54 |
| `begira capabilities --json` | 0 | 811.72 | 173,120 | 169.06 |
| `begira doctor --json` | 0 | 645.60 | 151,956 | 148.39 |

### Check Results (`PASS=21`, `FAIL=0`, `BLOCKED=1`, `NOT_RUN=6`)

| Check | Status | ms | Detail |
| --- | --- | ---: | --- |
| `bundle.sha256_and_manifest` | `PASS` | 64.1 | `sha256sum -c --strict` passed for 6 artifacts; matches `release-manifest.json` |
| `bundle.tar_safety` | `PASS` | 72.5 | No absolute/traversal/link entries (`x86_64=4`, `aarch64=4`) |
| `bundle.sbom_cyclonedx` | `PASS` | 2.1 | `bomFormat=CycloneDX`, `specVersion=1.5`, `components=106` |
| `extension.zip_contract` | `PASS` | 1.6 | Exact 5 runtime files; MV3 `0.1.0`; no `debugger`, `host_permissions`, or `optional_host_permissions` |
| `bundle.x86_64_zst_matches_tgz` | `PASS` | 214.9 | `x86_64` binary SHA-256 `tar.gz == tar.zst` (`14,908,176` bytes) |
| `isolation.no_rust_toolchain` | `PASS` | - | Offline `podman` (`debian:bookworm-slim`, `GLIBC 2.36`); `rustc`/`cargo` absent |
| `install.offline_bundle` | `PASS` | 453.3 | Installed `begira` binary and `begira-extension-0.1.0.zip` |
| `cli.version` | `PASS` | 224.7 | `rc=0`, `stdout='begira 0.1.0'`, `ELF64/x86_64` |
| `cli.version_flag` | `PASS` | 185.4 | `rc=0`, `stdout='begira 0.1.0'`, `ELF64/x86_64` |
| `cli.capabilities_json` | `PASS` | 186.3 | 8 domains listed, `core=operational`, `wasm_analyzer=true`, `jev_real=false` |
| `cli.doctor_json` | `PASS` | 171.8 | `rc=0`, `summary={ok: 7, warn: 0, error: 0, not_run: 9}` |
| `mcp.stdio_handshake` | `PASS` | 99.0 | Protocol `2025-06-18`, 10 `readOnlyHint: true` tools, `begira_get_status` `state=running` |
| `session.observed_pty_and_revoke` | `PASS` | 1005.6 | `status`, `screen` (`CONSUMER_OK`), `events`, `revoke` (`state=revoked`), socket removed |
| `setup.selective_core_no_manifest` | `PASS` | 156.0 | `rc=0`, no browser manifests written |
| `setup.selective_browser_manifest` | `PASS` | 160.3 | `rc=0`, wrote `.config/google-chrome/NativeMessagingHosts/com.begira.tab.json` with exact installed binary path and `allowed_origins` |
| `extension.tab_host_native_messaging` | `PASS` | 176.6 | LE+JSON `{"type":"status"}` returned `type=status`, `hostVersion=0.1.0`, `contractVersion=1`, `sharing=false` |
| `update.reject_bad_checksum` | `PASS` | 403.3 | `rc=1`, stub `0.0.9` preserved intact |
| `update.reject_corrupt_archive` | `PASS` | 405.4 | `rc=1`, stub `0.0.9` preserved intact |
| `update.n_minus_1_to_n_atomic` | `PASS` | 721.4 | `rc=0`, upgraded to `begira 0.1.0`, valid `rollback.json` created |
| `uninstall.clean_preserves_data` | `PASS` | 178.8 | `rc=0`, target binary & browser manifest removed; `config.toml` & `findings/keep.txt` preserved intact |
| `aarch64.elf_header_and_sha256` | `PASS` | 71.7 | `ELF64/aarch64`, `11,248,096` bytes, SHA-256 verified |
| `aarch64.runtime_execution` | `BLOCKED` | 4.3 | `qemu-aarch64-static` rc=255: `Could not open '/lib/ld-linux-aarch64.so.1': No such file or directory` |
| `distribution.homebrew_local_install` | `NOT_RUN` | - | `packaging/homebrew/begira.rb` retains zero placeholder digests until GitHub Release tag |
| `distribution.online_gh_release_download` | `NOT_RUN` | - | GitHub Release `v0.1.0` not published yet; offline staged bundle only |
| `extension.real_chrome_click` | `NOT_RUN` | - | Requires interactive Chromium load-unpacked + user click gesture |
| `perception.live_gpu_models` | `NOT_RUN` | - | No GPU inference/ASR/TTS models provisioned in clean consumer test |
| `integrity.cosign_signature` | `NOT_RUN` | - | `release-manifest.json` reports `signing.status=NOT_RUN` |
| `integrity.slsa_provenance` | `NOT_RUN` | - | `release-manifest.json` reports `slsa_provenance.status=NOT_RUN` |

## Observations from the Packaged Binary

1. **No runtime regressions on GLIBC 2.36** (`debian:bookworm-slim`) without Rust/Cargo/network.
2. **Minor CLI usage mismatch (non-blocking):** `begira run --help` prints a shorter usage line that omits `--pty`, even though top-level `begira --help` documents `--pty` and `begira run --pty` operates normally.
3. **Host `capabilities`/`doctor` RSS & latency:** Direct host `env -i` runs showed `169.06 MiB` / `811.72 ms` for `capabilities --json` and `148.39 MiB` / `645.60 ms` for `doctor --json` (versus `16.54 MiB` / `4.63 ms` for `version`). Worth profiling in a future performance task.
