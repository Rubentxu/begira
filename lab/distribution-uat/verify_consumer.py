#!/usr/bin/env python3
"""BEG-163 — Clean consumer verification for staged Begira release artifacts.

Zero external Python dependencies (stdlib only).
Does NOT rebuild Begira from source; consumes exact staged release artifacts.
Supports offline Podman container isolation (preferred when a minimal Debian
image is cached) or a strict sanitized `env -i` fallback.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import resource
import shutil
import signal
import struct
import subprocess
import sys
import tarfile
import tempfile
import time
import zipfile
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any

EXPECTED_CAPABILITY_DOMAINS = (
    "core",
    "observability",
    "desktop",
    "browser",
    "cognitive",
    "perception",
    "predictive",
    "voice",
)
EXPECTED_EXTENSION_FILES = (
    "background.js",
    "content.js",
    "manifest.json",
    "popup.html",
    "popup.js",
)
BROWSER_MANIFEST_SUBPATHS = (
    ".config/google-chrome/NativeMessagingHosts/com.begira.tab.json",
    ".config/chromium/NativeMessagingHosts/com.begira.tab.json",
    ".config/BraveSoftware/Brave-Browser/NativeMessagingHosts/com.begira.tab.json",
    ".config/microsoft-edge/NativeMessagingHosts/com.begira.tab.json",
)
TEST_EXTENSION_ID = "abcdefghijklmnopqrstuvwxyzabcdef"


@dataclass
class CheckResult:
    id: str
    category: str
    status: str  # PASS | FAIL | BLOCKED | NOT_RUN
    detail: str
    required: bool = True
    duration_ms: float | None = None
    data: dict[str, Any] = field(default_factory=dict)

    def to_dict(self) -> dict[str, Any]:
        out: dict[str, Any] = {
            "id": self.id,
            "category": self.category,
            "status": self.status,
            "required": self.required,
            "detail": self.detail,
        }
        if self.duration_ms is not None:
            out["duration_ms"] = round(self.duration_ms, 2)
        if self.data:
            out["data"] = self.data
        return out


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as fh:
        for chunk in iter(lambda: fh.read(1024 * 1024), b""):
            h.update(chunk)
    return h.hexdigest()


def parse_sha256sums(path: Path) -> dict[str, str]:
    entries: dict[str, str] = {}
    for raw in path.read_text(encoding="utf-8").splitlines():
        line = raw.strip()
        if not line:
            continue
        digest, name = raw.split("  ", 1)
        if len(digest) != 64 or any(c not in "0123456789abcdef" for c in digest):
            raise ValueError(f"invalid sha256 digest in SHA256SUMS for {name!r}: {digest!r}")
        if name in entries:
            raise ValueError(f"duplicate entry in SHA256SUMS: {name!r}")
        entries[name] = digest
    return entries


def validate_tar_members(tar_path: Path) -> tuple[list[str], str | None]:
    members: list[str] = []
    error: str | None = None
    with tarfile.open(tar_path, "r:*") as tf:
        for m in tf.getmembers():
            name = m.name
            if name.startswith("/") or name == ".." or "/../" in f"/{name}/":
                return members, f"unsafe tar path: {name!r}"
            if m.issym() or m.islnk() or not (m.isfile() or m.isdir()):
                return members, f"disallowed tar entry type: {name!r}"
            members.append(name)
    if not members:
        error = "empty archive"
    return members, error


def read_elf_header(binary_path: Path) -> dict[str, Any]:
    with binary_path.open("rb") as fh:
        hdr = fh.read(20)
    if len(hdr) < 20 or hdr[:4] != b"\x7fELF":
        return {"is_elf": False}
    ei_class = hdr[4]
    ei_data = hdr[5]
    endian = "<" if ei_data == 1 else ">"
    e_type, e_machine = struct.unpack(f"{endian}HH", hdr[16:20])
    machine_names = {62: "x86_64", 183: "aarch64"}
    return {
        "is_elf": True,
        "class": "ELF64" if ei_class == 2 else "ELF32",
        "endian": "little" if ei_data == 1 else "big",
        "type": e_type,
        "machine_id": e_machine,
        "machine": machine_names.get(e_machine, f"unknown({e_machine})"),
    }


def measure_host_peak_rss(binary: Path, args: list[str], env: dict[str, str]) -> dict[str, Any]:
    """Measure exact peak RSS (ru_maxrss) of a single child process via os.wait4."""
    t0 = time.perf_counter()
    devnull = os.open(os.devnull, os.O_WRONLY)
    try:
        pid = os.fork()
        if pid == 0:
            os.dup2(devnull, 1)
            os.dup2(devnull, 2)
            os.close(devnull)
            os.execve(str(binary), [str(binary), *args], env)
        _, status, rusage = os.wait4(pid, 0)
        elapsed_ms = (time.perf_counter() - t0) * 1000.0
        exit_code = os.waitstatus_to_exitcode(status)
        return {
            "command": f"begira {' '.join(args)}",
            "exit_code": exit_code,
            "elapsed_ms": round(elapsed_ms, 2),
            "peak_rss_kib": rusage.ru_maxrss,
            "peak_rss_mib": round(rusage.ru_maxrss / 1024.0, 2),
        }
    finally:
        os.close(devnull)


def encode_native_msg(payload: dict[str, Any]) -> bytes:
    raw = json.dumps(payload, separators=(",", ":")).encode("utf-8")
    return struct.pack("<I", len(raw)) + raw


def decode_native_msg(stream: bytes) -> dict[str, Any]:
    if len(stream) < 4:
        raise ValueError(f"native messaging response too short ({len(stream)} bytes)")
    (length,) = struct.unpack("<I", stream[:4])
    if len(stream) < 4 + length:
        raise ValueError(f"truncated native messaging payload: expected {length}, got {len(stream) - 4}")
    return json.loads(stream[4 : 4 + length].decode("utf-8"))


class SandboxRunner:
    """Executes consumer commands in either offline Podman or sanitized env -i."""

    def __init__(
        self,
        mode: str,
        sandbox_host: Path,
        bundle_host: Path,
        installer_host: Path,
        podman_image: str,
    ) -> None:
        self.mode = mode
        self.sandbox_host = sandbox_host
        self.bundle_host = bundle_host
        self.installer_host = installer_host
        self.podman_image = podman_image
        self.container_id: str | None = None
        self.glibc_version: str | None = None

        if self.mode == "podman":
            self.sandbox_root = "/sandbox"
            self.bundle_root = "/bundle"
            self.installer_path = "/installer.sh"
        else:
            self.sandbox_root = str(sandbox_host)
            self.bundle_root = str(bundle_host)
            self.installer_path = str(installer_host)

        self.bin_dir = f"{self.sandbox_root}/bin"
        self.begira_bin = f"{self.bin_dir}/begira"
        self.home_dir = f"{self.sandbox_root}/home"
        self.xdg_config = f"{self.home_dir}/.config"
        self.xdg_data = f"{self.home_dir}/.local/share"
        self.xdg_state = f"{self.home_dir}/.local/state"
        self.xdg_cache = f"{self.home_dir}/.cache"
        self.xdg_runtime = f"{self.sandbox_root}/run"
        self.tmp_dir = f"{self.sandbox_root}/tmp"
        self.ext_dir = f"{self.xdg_data}/begira/extensions"
        self.update_target_dir = f"{self.sandbox_root}/update-target"
        self.update_target_bin = f"{self.update_target_dir}/begira"

        for sub in (
            "bin",
            "home/.config",
            "home/.local/share",
            "home/.local/state",
            "home/.cache",
            "run",
            "tmp",
            "update-target",
        ):
            p = sandbox_host / sub
            p.mkdir(parents=True, exist_ok=True)
            if sub == "run":
                os.chmod(p, 0o700)

    def env_dict(self, include_bin: bool = True) -> dict[str, str]:
        path_val = f"{self.bin_dir}:/usr/bin:/bin" if include_bin else "/usr/bin:/bin"
        return {
            "PATH": path_val,
            "HOME": self.home_dir,
            "XDG_CONFIG_HOME": self.xdg_config,
            "XDG_DATA_HOME": self.xdg_data,
            "XDG_STATE_HOME": self.xdg_state,
            "XDG_CACHE_HOME": self.xdg_cache,
            "XDG_RUNTIME_DIR": self.xdg_runtime,
            "TMPDIR": self.tmp_dir,
            "LC_ALL": "C",
        }

    def start(self) -> None:
        if self.mode == "podman":
            cmd = [
                "podman",
                "run",
                "-d",
                "--rm",
                "--pull=never",
                "--network=none",
                "--security-opt",
                "label=disable",
                "-v",
                f"{self.sandbox_host}:/sandbox",
                "-v",
                f"{self.bundle_host}:/bundle:ro",
                "-v",
                f"{self.installer_host}:/installer.sh:ro",
                self.podman_image,
                "sleep",
                "300",
            ]
            proc = subprocess.run(cmd, capture_output=True, text=True, check=True)
            self.container_id = proc.stdout.strip()
            ldd = self.exec_cmd(["sh", "-c", "ldd --version 2>&1 | head -n 1"], include_bin=False)
            self.glibc_version = ldd.stdout.strip() if ldd.returncode == 0 else None
        else:
            ldd = self.exec_cmd(["sh", "-c", "ldd --version 2>&1 | head -n 1"], include_bin=False)
            self.glibc_version = ldd.stdout.strip() if ldd.returncode == 0 else None

    def stop(self) -> None:
        if self.container_id:
            subprocess.run(
                ["podman", "rm", "-f", self.container_id],
                capture_output=True,
                text=True,
            )
            self.container_id = None

    def _wrap_cmd(
        self, args: list[str], include_bin: bool = True, interactive: bool = False
    ) -> list[str]:
        env_items = [f"{k}={v}" for k, v in self.env_dict(include_bin=include_bin).items()]
        env_prefix = ["env", "-i", *env_items]
        if self.mode == "podman":
            assert self.container_id is not None
            base = ["podman", "exec"]
            if interactive:
                base.append("-i")
            return [*base, self.container_id, *env_prefix, *args]
        return [*env_prefix, *args]

    def exec_cmd(
        self,
        args: list[str],
        *,
        include_bin: bool = True,
        input_bytes: bytes | None = None,
        timeout: float = 30.0,
        text: bool = True,
    ) -> subprocess.CompletedProcess[Any]:
        cmd = self._wrap_cmd(args, include_bin=include_bin, interactive=input_bytes is not None)
        return subprocess.run(
            cmd,
            input=input_bytes,
            capture_output=True,
            text=text if input_bytes is None else False,
            timeout=timeout,
        )

    def spawn_interactive(self, args: list[str]) -> subprocess.Popen[bytes]:
        cmd = self._wrap_cmd(args, include_bin=True, interactive=True)
        return subprocess.Popen(
            cmd,
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            bufsize=0,
        )

    def spawn_background(self, args: list[str]) -> subprocess.Popen[str]:
        cmd = self._wrap_cmd(args, include_bin=True, interactive=False)
        return subprocess.Popen(
            cmd,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
        )

    def host_path(self, sandbox_path: str) -> Path:
        if sandbox_path.startswith(self.sandbox_root):
            rel = sandbox_path[len(self.sandbox_root) :].lstrip("/")
            return self.sandbox_host / rel
        raise ValueError(f"path outside sandbox root: {sandbox_path}")


def detect_isolation(requested: str, podman_image: str) -> tuple[str, str]:
    if requested == "sanitized-env":
        return "sanitized-env", "explicitly requested"
    podman = shutil.which("podman")
    if podman:
        check_img = subprocess.run(
            [podman, "image", "exists", podman_image],
            capture_output=True,
            text=True,
        )
        if check_img.returncode == 0:
            probe = subprocess.run(
                [
                    podman,
                    "run",
                    "--rm",
                    "--pull=never",
                    "--network=none",
                    "--security-opt",
                    "label=disable",
                    podman_image,
                    "sh",
                    "-c",
                    "echo ok",
                ],
                capture_output=True,
                text=True,
                timeout=15,
            )
            if probe.returncode == 0 and probe.stdout.strip() == "ok":
                return "podman", f"offline container {podman_image} (--pull=never --network=none)"
            if requested == "podman":
                raise RuntimeError(f"podman probe failed: {probe.stderr.strip()}")
            return "sanitized-env", f"podman probe failed: {probe.stderr.strip()}"
        if requested == "podman":
            raise RuntimeError(f"cached podman image not found: {podman_image}")
        return "sanitized-env", f"podman image not cached: {podman_image}"
    if requested == "podman":
        raise RuntimeError("podman binary not found")
    return "sanitized-env", "podman not installed"


def run_mcp_handshake(runner: SandboxRunner, socket_path: str) -> CheckResult:
    t0 = time.perf_counter()
    proc = runner.spawn_interactive([runner.begira_bin, "mcp", "--socket", socket_path])
    assert proc.stdin is not None and proc.stdout is not None and proc.stderr is not None

    def send(msg: dict[str, Any]) -> None:
        raw = (json.dumps(msg, separators=(",", ":")) + "\n").encode("utf-8")
        proc.stdin.write(raw)
        proc.stdin.flush()

    def recv_json(deadline: float) -> dict[str, Any]:
        import select

        while True:
            remaining = deadline - time.monotonic()
            if remaining <= 0:
                raise TimeoutError("timed out waiting for MCP JSON-RPC response")
            ready, _, _ = select.select([proc.stdout], [], [], remaining)
            if not ready:
                raise TimeoutError("timed out waiting for MCP stdout")
            line = proc.stdout.readline()
            if not line:
                err = proc.stderr.read().decode("utf-8", errors="replace").strip()
                raise EOFError(f"MCP server closed stdout unexpectedly (stderr={err!r})")
            text = line.decode("utf-8", errors="replace").strip()
            if text:
                return json.loads(text)

    try:
        deadline = time.monotonic() + 10.0
        send(
            {
                "jsonrpc": "2.0",
                "id": 1,
                "method": "initialize",
                "params": {
                    "protocolVersion": "2025-06-18",
                    "capabilities": {},
                    "clientInfo": {"name": "beg-163-consumer-uat", "version": "0.1.0"},
                },
            }
        )
        init_resp = recv_json(deadline)
        if "error" in init_resp or init_resp.get("id") != 1:
            return CheckResult(
                "mcp.stdio_handshake",
                "mcp",
                "FAIL",
                f"initialize failed: {init_resp}",
                duration_ms=(time.perf_counter() - t0) * 1000.0,
            )

        send({"jsonrpc": "2.0", "method": "notifications/initialized", "params": {}})
        send({"jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {}})
        list_resp = recv_json(deadline)
        tools = list_resp.get("result", {}).get("tools", [])
        if list_resp.get("id") != 2 or len(tools) != 10:
            return CheckResult(
                "mcp.stdio_handshake",
                "mcp",
                "FAIL",
                f"expected 10 MCP tools, got {len(tools)} (resp={list_resp})",
                duration_ms=(time.perf_counter() - t0) * 1000.0,
            )

        non_readonly = [
            t.get("name")
            for t in tools
            if not (t.get("annotations") or {}).get("readOnlyHint") is True
        ]
        if non_readonly:
            return CheckResult(
                "mcp.stdio_handshake",
                "mcp",
                "FAIL",
                f"tools missing readOnlyHint=true: {non_readonly}",
                duration_ms=(time.perf_counter() - t0) * 1000.0,
            )

        send(
            {
                "jsonrpc": "2.0",
                "id": 3,
                "method": "tools/call",
                "params": {"name": "begira_get_status", "arguments": {}},
            }
        )
        call_resp = recv_json(deadline)
        if "error" in call_resp or call_resp.get("id") != 3:
            return CheckResult(
                "mcp.stdio_handshake",
                "mcp",
                "FAIL",
                f"tools/call begira_get_status failed: {call_resp}",
                duration_ms=(time.perf_counter() - t0) * 1000.0,
            )
        content = call_resp.get("result", {}).get("content", [])
        is_error = call_resp.get("result", {}).get("isError", False)
        if is_error or not content:
            return CheckResult(
                "mcp.stdio_handshake",
                "mcp",
                "FAIL",
                f"begira_get_status returned isError={is_error} content={content}",
                duration_ms=(time.perf_counter() - t0) * 1000.0,
            )

        status_text = content[0].get("text", "")
        status_obj = json.loads(status_text)
        status_state = status_obj.get("data", {}).get("state")
        if status_obj.get("tool") != "begira_get_status" or status_state != "running":
            return CheckResult(
                "mcp.stdio_handshake",
                "mcp",
                "FAIL",
                f"unexpected begira_get_status payload: {status_obj}",
                duration_ms=(time.perf_counter() - t0) * 1000.0,
            )
        return CheckResult(
            "mcp.stdio_handshake",
            "mcp",
            "PASS",
            f"protocol={init_resp['result'].get('protocolVersion')}, 10 readOnlyHint=true tools, begira_get_status state={status_state}",
            duration_ms=(time.perf_counter() - t0) * 1000.0,
            data={
                "protocol_version": init_resp["result"].get("protocolVersion"),
                "server_info": init_resp["result"].get("serverInfo"),
                "tool_count": len(tools),
                "tool_names": [t["name"] for t in tools],
                "all_read_only": True,
                "status_state": status_state,
            },
        )
    except Exception as exc:
        return CheckResult(
            "mcp.stdio_handshake",
            "mcp",
            "FAIL",
            f"MCP handshake exception: {exc}",
            duration_ms=(time.perf_counter() - t0) * 1000.0,
        )
    finally:
        try:
            proc.stdin.close()
        except Exception:
            pass
        try:
            proc.wait(timeout=3)
        except subprocess.TimeoutExpired:
            proc.kill()
            proc.wait()


def main() -> int:
    repo_root = Path(__file__).resolve().parents[2]
    parser = argparse.ArgumentParser(description="BEG-163 clean consumer artifact verification")
    parser.add_argument(
        "--bundle-dir",
        type=Path,
        default=Path("/dev/shm/beg-160-stage/v0.1.0"),
        help="Path to staged release directory",
    )
    parser.add_argument(
        "--installer",
        type=Path,
        default=repo_root / "packaging" / "install.sh",
        help="Path to POSIX install.sh",
    )
    parser.add_argument(
        "--out-json",
        type=Path,
        default=repo_root / "lab" / "distribution-uat" / "results.json",
        help="Path to output JSON report",
    )
    parser.add_argument(
        "--isolation",
        choices=("auto", "podman", "sanitized-env"),
        default="auto",
        help="Isolation mode",
    )
    parser.add_argument(
        "--podman-image",
        default="docker.io/library/debian:bookworm-slim",
        help="Cached Podman image for offline clean Linux consumer run",
    )
    parser.add_argument(
        "--keep-sandbox",
        action="store_true",
        help="Do not delete temporary sandbox directory (for debugging)",
    )
    args = parser.parse_args()

    bundle_dir: Path = args.bundle_dir.resolve()
    installer_path: Path = args.installer.resolve()
    if not bundle_dir.is_dir():
        print(f"error: bundle dir not found: {bundle_dir}", file=sys.stderr)
        return 2
    if not installer_path.is_file():
        print(f"error: installer not found: {installer_path}", file=sys.stderr)
        return 2

    checks: list[CheckResult] = []
    metrics: dict[str, Any] = {
        "artifacts": {},
        "extracted_binary_bytes": {},
        "install_ms": None,
        "startup_ms": {},
        "peak_rss": {},
    }

    # --- 1. Integrity & manifest inspection ---
    manifest_path = bundle_dir / "release-manifest.json"
    sums_path = bundle_dir / "SHA256SUMS"
    manifest: dict[str, Any] = {}
    sums_entries: dict[str, str] = {}

    t0 = time.perf_counter()
    sha_cmd = subprocess.run(
        ["sha256sum", "-c", "--strict", "SHA256SUMS"],
        cwd=bundle_dir,
        capture_output=True,
        text=True,
    )
    if sha_cmd.returncode == 0 and manifest_path.is_file() and sums_path.is_file():
        manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
        sums_entries = parse_sha256sums(sums_path)
        manifest_map = {a["name"]: a for a in manifest.get("artifacts", [])}
        mismatches: list[str] = []
        for name, digest in sorted(sums_entries.items()):
            fpath = bundle_dir / name
            size = fpath.stat().st_size
            metrics["artifacts"][name] = {"size_bytes": size, "sha256": digest}
            ma = manifest_map.get(name)
            if not ma:
                mismatches.append(f"{name}: missing from release-manifest.json")
            elif ma["sha256"] != digest or ma["size_bytes"] != size:
                mismatches.append(f"{name}: manifest mismatch")
        if set(manifest_map) != set(sums_entries):
            mismatches.append("artifact set mismatch between SHA256SUMS and release-manifest.json")
        checks.append(
            CheckResult(
                "bundle.sha256_and_manifest",
                "integrity",
                "PASS" if not mismatches else "FAIL",
                (
                    f"sha256sum -c --strict passed for {len(sums_entries)} artifacts; matches release-manifest.json"
                    if not mismatches
                    else "; ".join(mismatches)
                ),
                duration_ms=(time.perf_counter() - t0) * 1000.0,
            )
        )
    else:
        checks.append(
            CheckResult(
                "bundle.sha256_and_manifest",
                "integrity",
                "FAIL",
                f"sha256sum failed (rc={sha_cmd.returncode}): {sha_cmd.stderr.strip()} {sha_cmd.stdout.strip()}",
                duration_ms=(time.perf_counter() - t0) * 1000.0,
            )
        )

    version = manifest.get("version", "0.1.0")
    x86_tgz = bundle_dir / f"begira-{version}-x86_64-unknown-linux-gnu.tar.gz"
    x86_zst = bundle_dir / f"begira-{version}-x86_64-unknown-linux-gnu.tar.zst"
    arm_tgz = bundle_dir / f"begira-{version}-aarch64-unknown-linux-gnu.tar.gz"
    ext_zip = bundle_dir / f"begira-extension-{version}.zip"
    sbom_path = bundle_dir / f"begira-{version}-sbom.cdx.json"

    # Safe tar listing & SBOM check
    t0 = time.perf_counter()
    members_x86, err_x86 = validate_tar_members(x86_tgz)
    members_arm, err_arm = validate_tar_members(arm_tgz)
    if err_x86 or err_arm:
        checks.append(
            CheckResult(
                "bundle.tar_safety",
                "integrity",
                "FAIL",
                f"x86_64 err={err_x86}; aarch64 err={err_arm}",
                duration_ms=(time.perf_counter() - t0) * 1000.0,
            )
        )
    else:
        checks.append(
            CheckResult(
                "bundle.tar_safety",
                "integrity",
                "PASS",
                f"no absolute/traversal/link entries (x86_64={len(members_x86)}, aarch64={len(members_arm)})",
                duration_ms=(time.perf_counter() - t0) * 1000.0,
            )
        )

    # Verify SBOM CycloneDX JSON
    t0 = time.perf_counter()
    try:
        sbom = json.loads(sbom_path.read_text(encoding="utf-8"))
        ok = sbom.get("bomFormat") == "CycloneDX" and isinstance(sbom.get("components"), list)
        checks.append(
            CheckResult(
                "bundle.sbom_cyclonedx",
                "integrity",
                "PASS" if ok else "FAIL",
                f"bomFormat={sbom.get('bomFormat')} specVersion={sbom.get('specVersion')} components={len(sbom.get('components', []))}",
                duration_ms=(time.perf_counter() - t0) * 1000.0,
            )
        )
    except Exception as exc:
        checks.append(
            CheckResult(
                "bundle.sbom_cyclonedx",
                "integrity",
                "FAIL",
                f"invalid SBOM JSON: {exc}",
                duration_ms=(time.perf_counter() - t0) * 1000.0,
            )
        )

    # Extension ZIP inspection
    t0 = time.perf_counter()
    try:
        with zipfile.ZipFile(ext_zip, "r") as zf:
            names = sorted(zf.namelist())
            ext_manifest = json.loads(zf.read("manifest.json").decode("utf-8"))
        perms = ext_manifest.get("permissions", [])
        forbidden = [
            k
            for k in ("host_permissions", "optional_host_permissions")
            if ext_manifest.get(k)
        ]
        if "debugger" in perms:
            forbidden.append("permissions.debugger")
        ok = tuple(names) == EXPECTED_EXTENSION_FILES and not forbidden
        checks.append(
            CheckResult(
                "extension.zip_contract",
                "extension",
                "PASS" if ok else "FAIL",
                f"files={names}, permissions={perms}, forbidden={forbidden}, mv={ext_manifest.get('manifest_version')}, version={ext_manifest.get('version')}",
                duration_ms=(time.perf_counter() - t0) * 1000.0,
                data={"files": names, "permissions": perms, "manifest_version": ext_manifest.get("manifest_version")},
            )
        )
    except Exception as exc:
        checks.append(
            CheckResult(
                "extension.zip_contract",
                "extension",
                "FAIL",
                f"extension zip check failed: {exc}",
                duration_ms=(time.perf_counter() - t0) * 1000.0,
            )
        )

    # --- 2. Create sandbox & detect isolation ---
    shm_base = Path("/dev/shm") if Path("/dev/shm").is_dir() else Path(tempfile.gettempdir())
    sandbox_host = Path(tempfile.mkdtemp(prefix="beg-163-tmp-", dir=shm_base))
    iso_mode, iso_reason = detect_isolation(args.isolation, args.podman_image)
    runner = SandboxRunner(iso_mode, sandbox_host, bundle_dir, installer_path, args.podman_image)

    head_sha = subprocess.run(
        ["git", "-C", str(repo_root), "rev-parse", "HEAD"],
        capture_output=True,
        text=True,
    ).stdout.strip()

    try:
        runner.start()

        # Verify .tar.zst binary matches .tar.gz binary identically
        zstd_bin = shutil.which("zstd")
        if zstd_bin and x86_zst.is_file():
            t0 = time.perf_counter()
            probe_dir = sandbox_host / "zst-probe"
            tgz_dir = probe_dir / "tgz"
            zst_dir = probe_dir / "zst"
            tgz_dir.mkdir(parents=True)
            zst_dir.mkdir(parents=True)
            subprocess.run(["tar", "-xzf", str(x86_tgz), "-C", str(tgz_dir)], check=True)
            with subprocess.Popen([zstd_bin, "-d", "-c", str(x86_zst)], stdout=subprocess.PIPE) as zp:
                assert zp.stdout is not None
                subprocess.run(["tar", "-xf", "-", "-C", str(zst_dir)], stdin=zp.stdout, check=True)
                zp.wait()
                if zp.returncode != 0:
                    raise RuntimeError(f"zstd exited {zp.returncode}")
            h_tgz = sha256_file(tgz_dir / "begira")
            h_zst = sha256_file(zst_dir / "begira")
            x86_bin_bytes = (tgz_dir / "begira").stat().st_size
            metrics["extracted_binary_bytes"]["x86_64-unknown-linux-gnu"] = x86_bin_bytes
            checks.append(
                CheckResult(
                    "bundle.x86_64_zst_matches_tgz",
                    "integrity",
                    "PASS" if h_tgz == h_zst else "FAIL",
                    f"x86_64 binary sha256 tgz==zst ({h_tgz[:16]}...), size={x86_bin_bytes} bytes",
                    duration_ms=(time.perf_counter() - t0) * 1000.0,
                )
            )
            shutil.rmtree(probe_dir, ignore_errors=True)
        else:
            checks.append(
                CheckResult(
                    "bundle.x86_64_zst_matches_tgz",
                    "integrity",
                    "BLOCKED",
                    "zstd not available on host",
                    required=False,
                )
            )

        # Verify no rustc / cargo in isolation environment
        no_rust = runner.exec_cmd(
            [
                "sh",
                "-c",
                "r=$(command -v rustc 2>/dev/null || true); c=$(command -v cargo 2>/dev/null || true); printf '%s|%s' \"$r\" \"$c\"",
            ],
            include_bin=False,
        )
        r_path, c_path = (no_rust.stdout.split("|", 1) + [""])[:2]
        rust_absent = (not r_path) and (not c_path)
        checks.append(
            CheckResult(
                "isolation.no_rust_toolchain",
                "isolation",
                "PASS" if rust_absent else "FAIL",
                f"mode={iso_mode} ({iso_reason}); rustc={r_path or 'absent'}, cargo={c_path or 'absent'}, glibc={runner.glibc_version or 'unknown'}",
                data={
                    "mode": iso_mode,
                    "reason": iso_reason,
                    "podman_image": args.podman_image if iso_mode == "podman" else None,
                    "glibc": runner.glibc_version,
                    "rustc_found": bool(r_path),
                    "cargo_found": bool(c_path),
                },
            )
        )

        # --- 3. Install via packaging/install.sh --from-bundle --offline ---
        t0 = time.perf_counter()
        inst = runner.exec_cmd(
            [
                "sh",
                runner.installer_path,
                "--from-bundle",
                runner.bundle_root,
                "--offline",
                "--install-dir",
                runner.bin_dir,
                "--ext-dir",
                runner.ext_dir,
            ],
            include_bin=False,
        )
        install_ms = (time.perf_counter() - t0) * 1000.0
        metrics["install_ms"] = round(install_ms, 2)
        installed_bin_host = runner.host_path(runner.begira_bin)
        installed_ext_host = runner.host_path(f"{runner.ext_dir}/begira-extension-{version}.zip")
        ok_install = inst.returncode == 0 and installed_bin_host.is_file() and installed_ext_host.is_file()
        checks.append(
            CheckResult(
                "install.offline_bundle",
                "install",
                "PASS" if ok_install else "FAIL",
                (
                    f"installed begira ({installed_bin_host.stat().st_size} bytes) and extension zip ({installed_ext_host.stat().st_size} bytes)"
                    if ok_install
                    else f"install.sh rc={inst.returncode}: {inst.stderr.strip()} {inst.stdout.strip()}"
                ),
                duration_ms=install_ms,
            )
        )
        if not ok_install:
            raise RuntimeError("install failed; cannot proceed with runtime consumer checks")

        metrics["extracted_binary_bytes"]["x86_64-unknown-linux-gnu"] = installed_bin_host.stat().st_size
        x86_elf = read_elf_header(installed_bin_host)

        # --- 4. Core CLI smoke: version, --version, capabilities, doctor ---
        for check_id, label, cli_args in (
            ("cli.version", "version", ["version"]),
            ("cli.version_flag", "--version", ["--version"]),
        ):
            t0 = time.perf_counter()
            res = runner.exec_cmd([runner.begira_bin, *cli_args])
            ms = (time.perf_counter() - t0) * 1000.0
            metrics["startup_ms"][f"begira {label}"] = round(ms, 2)
            expected = f"begira {version}"
            ok = res.returncode == 0 and res.stdout.strip() == expected
            checks.append(
                CheckResult(
                    check_id,
                    "cli",
                    "PASS" if ok else "FAIL",
                    f"rc={res.returncode}, stdout={res.stdout.strip()!r}, elf={x86_elf.get('class')}/{x86_elf.get('machine')}",
                    duration_ms=ms,
                )
            )

        t0 = time.perf_counter()
        caps_res = runner.exec_cmd([runner.begira_bin, "capabilities", "--json"])
        caps_ms = (time.perf_counter() - t0) * 1000.0
        metrics["startup_ms"]["begira capabilities --json"] = round(caps_ms, 2)
        try:
            caps = json.loads(caps_res.stdout)
            cap_map = {c["name"]: c["status"] for c in caps.get("capabilities", [])}
            missing = [d for d in EXPECTED_CAPABILITY_DOMAINS if d not in cap_map]
            ok = (
                caps_res.returncode == 0
                and not missing
                and len(cap_map) == 8
                and cap_map.get("core") == "operational"
            )
            checks.append(
                CheckResult(
                    "cli.capabilities_json",
                    "cli",
                    "PASS" if ok else "FAIL",
                    f"domains={len(cap_map)}, core={cap_map.get('core')}, features={caps.get('features')}, missing={missing}",
                    duration_ms=caps_ms,
                    data={"capabilities": cap_map, "features": caps.get("features")},
                )
            )
        except Exception as exc:
            checks.append(
                CheckResult(
                    "cli.capabilities_json",
                    "cli",
                    "FAIL",
                    f"invalid capabilities JSON (rc={caps_res.returncode}): {exc}",
                    duration_ms=caps_ms,
                )
            )

        t0 = time.perf_counter()
        doc_res = runner.exec_cmd([runner.begira_bin, "doctor", "--json"])
        doc_ms = (time.perf_counter() - t0) * 1000.0
        metrics["startup_ms"]["begira doctor --json"] = round(doc_ms, 2)
        try:
            doc = json.loads(doc_res.stdout)
            summary = doc.get("summary", {})
            ok = doc_res.returncode == 0 and summary.get("error", 1) == 0
            checks.append(
                CheckResult(
                    "cli.doctor_json",
                    "cli",
                    "PASS" if ok else "FAIL",
                    f"rc={doc_res.returncode}, summary={summary}, install_source={doc.get('install_source')}",
                    duration_ms=doc_ms,
                    data={"summary": summary, "install_source": doc.get("install_source")},
                )
            )
        except Exception as exc:
            checks.append(
                CheckResult(
                    "cli.doctor_json",
                    "cli",
                    "FAIL",
                    f"invalid doctor JSON (rc={doc_res.returncode}): {exc}",
                    duration_ms=doc_ms,
                )
            )

        # Measure peak RSS on host via os.wait4 (explicitly labeled host_env_i_wait4_ru_maxrss)
        host_env = {
            "PATH": "/usr/bin:/bin",
            "HOME": str(sandbox_host / "home"),
            "XDG_CONFIG_HOME": str(sandbox_host / "home/.config"),
            "XDG_DATA_HOME": str(sandbox_host / "home/.local/share"),
            "XDG_STATE_HOME": str(sandbox_host / "home/.local/state"),
            "XDG_CACHE_HOME": str(sandbox_host / "home/.cache"),
            "XDG_RUNTIME_DIR": str(sandbox_host / "run"),
            "TMPDIR": str(sandbox_host / "tmp"),
            "LC_ALL": "C",
        }
        metrics["peak_rss"] = {
            "measurement_scope": "host_env_i_wait4_ru_maxrss",
            "commands": [
                measure_host_peak_rss(installed_bin_host, ["version"], host_env),
                measure_host_peak_rss(installed_bin_host, ["capabilities", "--json"], host_env),
                measure_host_peak_rss(installed_bin_host, ["doctor", "--json"], host_env),
            ],
        }

        # --- 5. First observed PTY session + status/screen/events + MCP stdio + revoke ---
        sock_path = f"{runner.xdg_runtime}/beg-163-session.sock"
        sock_host = runner.host_path(sock_path)
        t0 = time.perf_counter()
        sess_proc = runner.spawn_background(
            [
                runner.begira_bin,
                "run",
                "--socket",
                sock_path,
                "--pty",
                "--",
                "sh",
                "-c",
                "echo CONSUMER_OK; sleep 20",
            ]
        )
        try:
            deadline = time.monotonic() + 8.0
            while time.monotonic() < deadline and not sock_host.exists():
                if sess_proc.poll() is not None:
                    break
                time.sleep(0.05)

            if not sock_host.exists():
                out, err = sess_proc.communicate(timeout=3)
                checks.append(
                    CheckResult(
                        "session.observed_pty_and_revoke",
                        "session",
                        "FAIL",
                        f"session socket never appeared (rc={sess_proc.returncode}, out={out.strip()!r}, err={err.strip()!r})",
                        duration_ms=(time.perf_counter() - t0) * 1000.0,
                    )
                )
                checks.append(
                    CheckResult(
                        "mcp.stdio_handshake",
                        "mcp",
                        "BLOCKED",
                        "observed PTY session did not start",
                    )
                )
            else:
                # Wait briefly for CONSUMER_OK to flush into screen model
                screen_json: dict[str, Any] = {}
                screen_text = ""
                for _ in range(25):
                    scr_res = runner.exec_cmd([runner.begira_bin, "screen", "--socket", sock_path])
                    if scr_res.returncode == 0 and "CONSUMER_OK" in scr_res.stdout:
                        screen_json = json.loads(scr_res.stdout)
                        screen_text = scr_res.stdout
                        break
                    time.sleep(0.1)

                st_res = runner.exec_cmd([runner.begira_bin, "status", "--socket", sock_path])
                ev_res = runner.exec_cmd([runner.begira_bin, "events", "--socket", sock_path])
                st_ok = st_res.returncode == 0 and json.loads(st_res.stdout).get("state") == "running"
                scr_ok = "CONSUMER_OK" in screen_text
                ev_ok = ev_res.returncode == 0 and isinstance(json.loads(ev_res.stdout), dict)

                # Real MCP stdio handshake against the live observed session
                mcp_check = run_mcp_handshake(runner, sock_path)
                checks.append(mcp_check)

                # Revoke and confirm socket disappears
                rev_res = runner.exec_cmd([runner.begira_bin, "revoke", "--socket", sock_path])
                rev_state = None
                if rev_res.returncode == 0:
                    rev_state = json.loads(rev_res.stdout).get("state")
                rev_deadline = time.monotonic() + 5.0
                while time.monotonic() < rev_deadline and sock_host.exists():
                    time.sleep(0.05)
                sock_gone = not sock_host.exists()

                ok_sess = st_ok and scr_ok and ev_ok and rev_state == "revoked" and sock_gone
                checks.append(
                    CheckResult(
                        "session.observed_pty_and_revoke",
                        "session",
                        "PASS" if ok_sess else "FAIL",
                        f"status_ok={st_ok}, screen_has_CONSUMER_OK={scr_ok}, events_ok={ev_ok}, revoke_state={rev_state}, socket_removed={sock_gone}",
                        duration_ms=(time.perf_counter() - t0) * 1000.0,
                        data={"screen_rev": screen_json.get("rev")},
                    )
                )
        finally:
            if sess_proc.poll() is None:
                sess_proc.terminate()
                try:
                    sess_proc.wait(timeout=4)
                except subprocess.TimeoutExpired:
                    sess_proc.kill()
                    sess_proc.wait()

        # --- 6. Selective capability setup (core vs browser) ---
        t0 = time.perf_counter()
        setup_core = runner.exec_cmd(
            [runner.begira_bin, "setup", "--capability", "core", "--non-interactive", "--json"]
        )
        core_manifests = [
            str(p)
            for p in BROWSER_MANIFEST_SUBPATHS
            if (runner.host_path(runner.home_dir) / p).exists()
        ]
        ok_core = setup_core.returncode == 0 and not core_manifests
        checks.append(
            CheckResult(
                "setup.selective_core_no_manifest",
                "setup",
                "PASS" if ok_core else "FAIL",
                f"rc={setup_core.returncode}, browser_manifests_written={core_manifests}",
                duration_ms=(time.perf_counter() - t0) * 1000.0,
            )
        )

        t0 = time.perf_counter()
        setup_browser = runner.exec_cmd(
            [
                runner.begira_bin,
                "setup",
                "--capability",
                "browser",
                "--extension-id",
                TEST_EXTENSION_ID,
                "--non-interactive",
                "--json",
            ]
        )
        found_manifests: list[Path] = []
        manifest_issues: list[str] = []
        expected_origin = f"chrome-extension://{TEST_EXTENSION_ID}/"
        for sub in BROWSER_MANIFEST_SUBPATHS:
            mp = runner.host_path(runner.home_dir) / sub
            if mp.is_file():
                found_manifests.append(mp)
                data = json.loads(mp.read_text(encoding="utf-8"))
                if data.get("path") != runner.begira_bin:
                    manifest_issues.append(f"{sub}: path={data.get('path')!r} != {runner.begira_bin!r}")
                if expected_origin not in data.get("allowed_origins", []):
                    manifest_issues.append(f"{sub}: missing origin {expected_origin!r}")
        ok_browser = setup_browser.returncode == 0 and bool(found_manifests) and not manifest_issues
        checks.append(
            CheckResult(
                "setup.selective_browser_manifest",
                "setup",
                "PASS" if ok_browser else "FAIL",
                f"rc={setup_browser.returncode}, manifests_written={[str(p.relative_to(runner.host_path(runner.home_dir))) for p in found_manifests]}, issues={manifest_issues}",
                duration_ms=(time.perf_counter() - t0) * 1000.0,
            )
        )

        # --- 7. Native Messaging tab-host LE+JSON smoke ---
        t0 = time.perf_counter()
        nm_req = encode_native_msg({"type": "status"})
        nm_res = runner.exec_cmd([runner.begira_bin, "tab-host"], input_bytes=nm_req, text=False)
        try:
            nm_payload = decode_native_msg(nm_res.stdout)
            ok_nm = (
                nm_res.returncode == 0
                and nm_payload.get("type") == "status"
                and nm_payload.get("hostVersion") == version
                and nm_payload.get("contractVersion") == 1
            )
            checks.append(
                CheckResult(
                    "extension.tab_host_native_messaging",
                    "extension",
                    "PASS" if ok_nm else "FAIL",
                    f"rc={nm_res.returncode}, type={nm_payload.get('type')}, hostVersion={nm_payload.get('hostVersion')}, contractVersion={nm_payload.get('contractVersion')}, sharing={nm_payload.get('sharing')}",
                    duration_ms=(time.perf_counter() - t0) * 1000.0,
                    data={
                        "hostVersion": nm_payload.get("hostVersion"),
                        "contractVersion": nm_payload.get("contractVersion"),
                        "type": nm_payload.get("type"),
                        "sharing": nm_payload.get("sharing"),
                    },
                )
            )
        except Exception as exc:
            checks.append(
                CheckResult(
                    "extension.tab_host_native_messaging",
                    "extension",
                    "FAIL",
                    f"tab-host framing/parse error (rc={nm_res.returncode}): {exc}; stderr={nm_res.stderr!r}",
                    duration_ms=(time.perf_counter() - t0) * 1000.0,
                )
            )

        # --- 8. N-1 -> N update & interrupted/corrupt recovery ---
        stub_host = runner.host_path(runner.update_target_bin)
        stub_host.write_text("#!/bin/sh\nif [ \"${1:-}\" = \"version\" ] || [ \"${1:-}\" = \"--version\" ]; then echo 'begira 0.0.9'; exit 0; fi\nexit 2\n", encoding="utf-8")
        os.chmod(stub_host, 0o755)

        exact_x86_sha = sums_entries[x86_tgz.name]
        wrong_sha = "0" * 64
        x86_tgz_in_env = f"{runner.bundle_root}/{x86_tgz.name}"

        # Negative A: checksum mismatch
        t0 = time.perf_counter()
        upd_bad_sha = runner.exec_cmd(
            [
                runner.begira_bin,
                "update",
                "--from-archive",
                x86_tgz_in_env,
                "--checksum",
                wrong_sha,
                "--target-bin",
                runner.update_target_bin,
                "--json",
            ]
        )
        still_old_a = runner.exec_cmd([runner.update_target_bin, "version"]).stdout.strip() == "begira 0.0.9"
        checks.append(
            CheckResult(
                "update.reject_bad_checksum",
                "update",
                "PASS" if upd_bad_sha.returncode != 0 and still_old_a else "FAIL",
                f"rc={upd_bad_sha.returncode}, target_preserved_0_0_9={still_old_a}",
                duration_ms=(time.perf_counter() - t0) * 1000.0,
            )
        )

        # Negative B: truncated/corrupt archive (with matching digest of the corrupt bytes)
        corrupt_host = sandbox_host / "tmp" / "corrupt.tar.gz"
        corrupt_bytes = x86_tgz.read_bytes()[:4096]
        corrupt_host.write_bytes(corrupt_bytes)
        corrupt_sha = hashlib.sha256(corrupt_bytes).hexdigest()
        corrupt_in_env = f"{runner.tmp_dir}/corrupt.tar.gz"
        t0 = time.perf_counter()
        upd_corrupt = runner.exec_cmd(
            [
                runner.begira_bin,
                "update",
                "--from-archive",
                corrupt_in_env,
                "--checksum",
                corrupt_sha,
                "--target-bin",
                runner.update_target_bin,
                "--json",
            ]
        )
        still_old_b = runner.exec_cmd([runner.update_target_bin, "version"]).stdout.strip() == "begira 0.0.9"
        checks.append(
            CheckResult(
                "update.reject_corrupt_archive",
                "update",
                "PASS" if upd_corrupt.returncode != 0 and still_old_b else "FAIL",
                f"rc={upd_corrupt.returncode}, target_preserved_0_0_9={still_old_b}",
                duration_ms=(time.perf_counter() - t0) * 1000.0,
            )
        )

        # Positive: N-1 -> N atomic upgrade + rollback.json
        t0 = time.perf_counter()
        upd_ok = runner.exec_cmd(
            [
                runner.begira_bin,
                "update",
                "--from-archive",
                x86_tgz_in_env,
                "--checksum",
                exact_x86_sha,
                "--target-bin",
                runner.update_target_bin,
                "--json",
            ]
        )
        new_ver = runner.exec_cmd([runner.update_target_bin, "version"]).stdout.strip()
        backup_root = runner.host_path(runner.xdg_state) / "begira" / "update-backup"
        rollback_files = sorted(backup_root.glob("**/rollback.json")) if backup_root.is_dir() else []
        rollback_valid = False
        if rollback_files:
            try:
                rb = json.loads(rollback_files[-1].read_text(encoding="utf-8"))
                rollback_valid = isinstance(rb, dict) and bool(rb)
            except Exception:
                rollback_valid = False
        ok_upd = upd_ok.returncode == 0 and new_ver == f"begira {version}" and rollback_valid
        checks.append(
            CheckResult(
                "update.n_minus_1_to_n_atomic",
                "update",
                "PASS" if ok_upd else "FAIL",
                f"rc={upd_ok.returncode}, upgraded_version={new_ver!r}, rollback_json_count={len(rollback_files)}, rollback_valid={rollback_valid}",
                duration_ms=(time.perf_counter() - t0) * 1000.0,
            )
        )

        # --- 9. Clean uninstall preserving config & findings ---
        cfg_sentinel = runner.host_path(runner.xdg_config) / "begira" / "config.toml"
        cfg_sentinel.parent.mkdir(parents=True, exist_ok=True)
        cfg_content = "schema_version = 1\ndefault_profile = \"core\"\n"
        cfg_sentinel.write_text(cfg_content, encoding="utf-8")

        finding_sentinel = runner.host_path(runner.xdg_data) / "begira" / "findings" / "keep.txt"
        finding_sentinel.parent.mkdir(parents=True, exist_ok=True)
        finding_content = "beg-163-preserve-me\n"
        finding_sentinel.write_text(finding_content, encoding="utf-8")

        t0 = time.perf_counter()
        uninst = runner.exec_cmd(
            [
                runner.begira_bin,
                "uninstall",
                "--target-bin",
                runner.update_target_bin,
                "--json",
            ]
        )
        bin_removed = not stub_host.exists()
        remaining_manifests = [
            sub
            for sub in BROWSER_MANIFEST_SUBPATHS
            if (runner.host_path(runner.home_dir) / sub).exists()
        ]
        cfg_kept = cfg_sentinel.is_file() and cfg_sentinel.read_text(encoding="utf-8") == cfg_content
        finding_kept = (
            finding_sentinel.is_file()
            and finding_sentinel.read_text(encoding="utf-8") == finding_content
        )
        ok_uninst = (
            uninst.returncode == 0
            and bin_removed
            and not remaining_manifests
            and cfg_kept
            and finding_kept
        )
        checks.append(
            CheckResult(
                "uninstall.clean_preserves_data",
                "uninstall",
                "PASS" if ok_uninst else "FAIL",
                f"rc={uninst.returncode}, bin_removed={bin_removed}, remaining_manifests={len(remaining_manifests)}, config_kept={cfg_kept}, finding_kept={finding_kept}",
                duration_ms=(time.perf_counter() - t0) * 1000.0,
            )
        )

        # --- 10. ARM64 (aarch64) static inspection & runtime probe ---
        t0 = time.perf_counter()
        arm_probe_dir = sandbox_host / "arm64-probe"
        arm_probe_dir.mkdir(parents=True, exist_ok=True)
        subprocess.run(["tar", "-xzf", str(arm_tgz), "-C", str(arm_probe_dir)], check=True)
        arm_bin = arm_probe_dir / "begira"
        arm_elf = read_elf_header(arm_bin)
        metrics["extracted_binary_bytes"]["aarch64-unknown-linux-gnu"] = arm_bin.stat().st_size
        elf_ok = arm_elf.get("is_elf") and arm_elf.get("class") == "ELF64" and arm_elf.get("machine") == "aarch64"
        checks.append(
            CheckResult(
                "aarch64.elf_header_and_sha256",
                "arm64",
                "PASS" if elf_ok else "FAIL",
                f"ELF={arm_elf.get('class')}/{arm_elf.get('machine')}, size={arm_bin.stat().st_size} bytes, sha256={sums_entries.get(arm_tgz.name, '')[:16]}...",
                duration_ms=(time.perf_counter() - t0) * 1000.0,
            )
        )

        qemu = shutil.which("qemu-aarch64-static") or shutil.which("qemu-aarch64")
        if qemu:
            t0 = time.perf_counter()
            qr = subprocess.run([qemu, str(arm_bin), "version"], capture_output=True, text=True)
            if qr.returncode == 0 and qr.stdout.strip() == f"begira {version}":
                checks.append(
                    CheckResult(
                        "aarch64.runtime_execution",
                        "arm64",
                        "PASS",
                        f"executed via {Path(qemu).name}: {qr.stdout.strip()!r}",
                        required=False,
                        duration_ms=(time.perf_counter() - t0) * 1000.0,
                    )
                )
            else:
                reason = (qr.stderr or qr.stdout).strip().splitlines()[0] if (qr.stderr or qr.stdout).strip() else f"exit {qr.returncode}"
                checks.append(
                    CheckResult(
                        "aarch64.runtime_execution",
                        "arm64",
                        "BLOCKED",
                        f"{Path(qemu).name} rc={qr.returncode}: {reason}",
                        required=False,
                        duration_ms=(time.perf_counter() - t0) * 1000.0,
                    )
                )
        else:
            checks.append(
                CheckResult(
                    "aarch64.runtime_execution",
                    "arm64",
                    "BLOCKED",
                    "no qemu-aarch64 user-mode emulator or ARM64 host available",
                    required=False,
                )
            )

        # --- 11. Honest NOT_RUN external / manual checks ---
        checks.append(
            CheckResult(
                "distribution.homebrew_local_install",
                "external",
                "NOT_RUN",
                "packaging/homebrew/begira.rb retains zero placeholder sha256 digests until published GitHub Release tag per BEG-160 contract",
                required=False,
            )
        )
        checks.append(
            CheckResult(
                "distribution.online_gh_release_download",
                "external",
                "NOT_RUN",
                f"GitHub Release v{version} not published remotely yet; verified offline staged bundle only",
                required=False,
            )
        )
        checks.append(
            CheckResult(
                "extension.real_chrome_click",
                "external",
                "NOT_RUN",
                "requires interactive Chromium load-unpacked + user click gesture outside headless consumer sandbox",
                required=False,
            )
        )
        checks.append(
            CheckResult(
                "perception.live_gpu_models",
                "external",
                "NOT_RUN",
                "no GPU inference models/ASR/TTS engines provisioned in clean consumer test",
                required=False,
            )
        )
        signing_status = manifest.get("signing", {}).get("status", "NOT_RUN")
        checks.append(
            CheckResult(
                "integrity.cosign_signature",
                "integrity",
                "NOT_RUN" if signing_status != "PASS" else "PASS",
                f"release-manifest.json signing.status={signing_status} ({manifest.get('signing', {}).get('detail', 'none')})",
                required=False,
            )
        )
        slsa_status = manifest.get("slsa_provenance", {}).get("status", "NOT_RUN")
        checks.append(
            CheckResult(
                "integrity.slsa_provenance",
                "integrity",
                "NOT_RUN" if slsa_status != "PASS" else "PASS",
                f"release-manifest.json slsa_provenance.status={slsa_status} ({manifest.get('slsa_provenance', {}).get('detail', 'none')})",
                required=False,
            )
        )

    finally:
        runner.stop()
        if not args.keep_sandbox:
            shutil.rmtree(sandbox_host, ignore_errors=True)

    counts = {"PASS": 0, "FAIL": 0, "BLOCKED": 0, "NOT_RUN": 0}
    for c in checks:
        counts[c.status] = counts.get(c.status, 0) + 1
    required_failures = [c.id for c in checks if c.required and c.status == "FAIL"]

    report = {
        "schema": "begira.consumer-verification/v1",
        "task": "BEG-163",
        "timestamp_utc": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "verifier_git_sha": head_sha,
        "artifact_source_git_sha": manifest.get("git_sha"),
        "artifact_git_dirty": manifest.get("git_dirty"),
        "version": version,
        "bundle_dir": str(bundle_dir),
        "isolation": {
            "mode": iso_mode,
            "reason": iso_reason,
            "podman_image": args.podman_image if iso_mode == "podman" else None,
            "glibc": runner.glibc_version,
        },
        "host": {
            "os": os.uname().sysname,
            "release": os.uname().release,
            "machine": os.uname().machine,
            "python": sys.version.split()[0],
        },
        "summary": counts,
        "required_failures": required_failures,
        "metrics": metrics,
        "checks": [c.to_dict() for c in checks],
    }

    args.out_json.parent.mkdir(parents=True, exist_ok=True)
    args.out_json.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")

    print(f"BEG-163 consumer verification ({iso_mode}) — v{version}")
    print(f"Artifact source SHA: {manifest.get('git_sha')} (dirty={manifest.get('git_dirty')})")
    print(f"Verifier repo SHA:   {head_sha}")
    print("-" * 92)
    print(f"{'CHECK':42s} {'STATUS':8s} {'MS':8s} DETAIL")
    print("-" * 92)
    for c in checks:
        ms_s = f"{c.duration_ms:7.1f}" if c.duration_ms is not None else "      -"
        print(f"{c.id:42s} {c.status:8s} {ms_s} {c.detail}")
    print("-" * 92)
    print(
        f"Summary: PASS={counts['PASS']} FAIL={counts['FAIL']} BLOCKED={counts['BLOCKED']} NOT_RUN={counts['NOT_RUN']}"
    )
    print(f"Report written: {args.out_json}")
    return 1 if required_failures or counts["FAIL"] > 0 else 0


if __name__ == "__main__":
    raise SystemExit(main())
