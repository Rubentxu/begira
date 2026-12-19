// BEG-160 — Local PipelineK (0.103.0) release pipeline for Begira.
//
// Builds Linux x86_64/ARM64 release artifacts once per SHA outside Git,
// verifies checksums/layout/SBOM/manifest strictly, and keeps remote GitHub
// Releases upload gated behind BEGIRA_ALLOW_PUBLISH=1 (never run by default).
//
// Real DSL verified against `pipelinek dsl index` (PipelineK 0.103.0).
// Remote publishing requires explicit operator opt-in:
//   BEGIRA_ALLOW_PUBLISH=1 BEGIRA_RELEASE_TAG=v0.1.0 ...
//
// When running with PipelineK sandbox filtering, forward required env keys via
// PIPELINE_SANDBOX_ALLOW_EXTRA and toolchain paths via PIPELINE_SANDBOX_PATH_KEEP.

pipeline {
    parameters {
        string("version", defaultValue = "0.1.0")
        string("stage_dir", defaultValue = "/dev/shm/beg-160-stage/v0.1.0")
        string("target_dir", defaultValue = "/dev/shm/beg-160-target")
        boolean("skip_build", defaultValue = false)
        boolean("publish", defaultValue = false)
    }

    environment {
        env("SOURCE_DATE_EPOCH", "1704067200")
        env("BEGIRA_DEFAULT_VERSION", "0.1.0")
        env("BEGIRA_DEFAULT_STAGE_DIR", "/dev/shm/beg-160-stage/v0.1.0")
        env("BEGIRA_DEFAULT_TARGET_DIR", "/dev/shm/beg-160-target")
    }

    stages {
        stage("preflight") {
            steps {
                sh("""
                    set -eu
                    echo "HEAD=$(git rev-parse HEAD)"
                    cat rust-toolchain.toml
                    for t in cargo zig cargo-zigbuild tar gzip zstd sha256sum python3; do
                        command -v "${'$'}t" >/dev/null 2>&1 || { echo "missing tool: ${'$'}t" >&2; exit 1; }
                    done
                    bash -n packaging/package-release.sh
                    sh -n packaging/install.sh
                    echo "preflight: OK"
                """.trimIndent())
            }
        }

        stage("build-and-stage") {
            steps {
                sh("""
                    set -eu
                    STAGE_DIR="${'$'}{BEGIRA_STAGE_DIR:-${'$'}BEGIRA_DEFAULT_STAGE_DIR}"
                    TARGET_DIR="${'$'}{BEGIRA_TARGET_DIR:-${'$'}BEGIRA_DEFAULT_TARGET_DIR}"
                    SKIP_FLAG=""
                    if [ "${'$'}{BEGIRA_SKIP_BUILD:-0}" = "1" ]; then
                        SKIP_FLAG="--skip-build"
                    fi
                    if [ "${'$'}{BEGIRA_VERIFY_ONLY:-0}" = "1" ]; then
                        echo "build-and-stage: skipped (BEGIRA_VERIFY_ONLY=1)"
                        exit 0
                    fi
                    packaging/package-release.sh \
                        --stage-dir "${'$'}STAGE_DIR" \
                        --target-dir "${'$'}TARGET_DIR" \
                        --check-repro \
                        ${'$'}SKIP_FLAG
                """.trimIndent())
            }
        }

        stage("verify-stage") {
            steps {
                sh("""
                    set -eu
                    STAGE_DIR="${'$'}{BEGIRA_STAGE_DIR:-${'$'}BEGIRA_DEFAULT_STAGE_DIR}"
                    VERSION="${'$'}{BEGIRA_VERSION:-${'$'}BEGIRA_DEFAULT_VERSION}"
                    packaging/package-release.sh \
                        --verify-only "${'$'}STAGE_DIR" \
                        --version "${'$'}VERSION"
                """.trimIndent())
            }
        }

        stage("publish-github-release") {
            whenEnvIs("BEGIRA_ALLOW_PUBLISH", "1")
            steps {
                sh("""
                    set -eu
                    STAGE_DIR="${'$'}{BEGIRA_STAGE_DIR:-${'$'}BEGIRA_DEFAULT_STAGE_DIR}"
                    TAG="${'$'}{BEGIRA_RELEASE_TAG:-}"
                    [ -n "${'$'}TAG" ] || { echo "BEGIRA_RELEASE_TAG is required when BEGIRA_ALLOW_PUBLISH=1" >&2; exit 1; }
                    command -v gh >/dev/null 2>&1 || { echo "gh CLI is required to publish" >&2; exit 1; }
                    python3 - "${'$'}TAG" "${'$'}STAGE_DIR" <<'PY'
import os, subprocess, sys
tag, stage = sys.argv[1], sys.argv[2]
sums_path = os.path.join(stage, "SHA256SUMS")
manifest_path = os.path.join(stage, "release-manifest.json")
assets = [sums_path, manifest_path]
with open(sums_path, "r", encoding="utf-8") as fh:
    for line in fh:
        line = line.rstrip("\n")
        if not line:
            continue
        _, name = line.split("  ", 1)
        if "/" in name or "\\" in name or name in (".", ".."):
            raise SystemExit(f"publish: unsafe filename in SHA256SUMS: {name!r}")
        full = os.path.join(stage, name)
        if not os.path.isfile(full) or os.path.islink(full):
            raise SystemExit(f"publish: missing or symlinked asset: {full}")
        assets.append(full)
subprocess.run(["gh", "release", "upload", tag, *assets, "--clobber"], check=True)
PY
                """.trimIndent())
            }
        }
    }

    post {
        success {
            echo("begira release pipeline finished: SUCCESS (remote publish only runs when BEGIRA_ALLOW_PUBLISH=1)")
        }
        failure {
            echo("begira release pipeline finished: FAILURE")
        }
        always {
            echo("begira release pipeline complete")
        }
    }
}
