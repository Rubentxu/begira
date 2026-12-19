//! Onboarding, diagnostics, capability discovery, offline update, and uninstall CLI (BEG-159).
//!
//! All code in this module is `std`-only so `--no-default-features` remains free
//! of external crates. Existing probes (`wayland`, `perception`, `voice`, `predict`)
//! and XDG/config management (`config`) are reused directly with zero duplication.

use std::collections::BTreeSet;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::config::{self, Config, LoadOutcome, XdgDirs};
use crate::jsonwire::{self, json_string, obj_get, obj_get_str, parse_json, Json};
use crate::perception::{self, AdapterMode};
use crate::predict::{self, ForecastOutcome};
use crate::tabhost;
use crate::voice::{self, EngineState};
use crate::wayland;

/// Canonical ordered list of Begira progressive capability profiles.
pub const CAPABILITY_NAMES: &[&str] = &[
    "core",
    "observability",
    "desktop",
    "browser",
    "cognitive",
    "perception",
    "predictive",
    "voice",
];

/// Native Messaging host manifest file name.
pub const NATIVE_HOST_MANIFEST: &str = "com.begira.tab.json";
/// Native Messaging host identifier registered in browser manifests.
pub const NATIVE_HOST_NAME: &str = "com.begira.tab";
/// Placeholder extension ID written when `--extension-id` is omitted.
pub const PLACEHOLDER_EXTENSION_ID: &str = "REPLACE-WITH-EXTENSION-ID";
/// Known MCP/ACP agent harness CLI names checked on `PATH`.
const KNOWN_HARNESSES: &[&str] = &["codex", "claude", "opencode", "agy"];
/// Maximum bytes read from short-lived hardware probe commands.
const MAX_PROBE_OUTPUT_BYTES: usize = 64 * 1024;
/// Default timeout for optional read-only GPU/runtime probes.
const PROBE_TIMEOUT_MS: u64 = 1500;
/// Maximum archive/binary walk depth when staging offline updates.
const MAX_STAGE_WALK_DEPTH: usize = 3;

/// Classification for each progressive capability profile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CapabilityStatus {
    Operational,
    NeedsConfig,
    ExperimentalPartial,
    AbsentNotRun,
}

impl CapabilityStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Operational => "operational",
            Self::NeedsConfig => "needs_config",
            Self::ExperimentalPartial => "experimental_partial",
            Self::AbsentNotRun => "absent_not_run",
        }
    }
}

/// Summary of one progressive capability profile.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CapabilityProfile {
    pub name: &'static str,
    pub status: CapabilityStatus,
    pub reason: String,
    pub note: Option<String>,
}

impl CapabilityProfile {
    fn to_json(&self) -> String {
        format!(
            "{{\"name\":{},\"status\":{},\"reason\":{},\"note\":{}}}",
            json_string(self.name),
            json_string(self.status.as_str()),
            json_string(&self.reason),
            opt_json_str(self.note.as_deref()),
        )
    }
}

/// Heuristic installation origin for a `begira` binary path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InstallSource {
    Homebrew,
    SystemManaged,
    CargoDev,
    User,
    Unknown,
}

impl InstallSource {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Homebrew => "homebrew",
            Self::SystemManaged => "system_managed",
            Self::CargoDev => "cargo_dev",
            Self::User => "user",
            Self::Unknown => "unknown",
        }
    }

    pub fn is_managed(self) -> bool {
        matches!(self, Self::Homebrew | Self::SystemManaged)
    }

    pub fn upgrade_hint(self) -> &'static str {
        match self {
            Self::Homebrew => "brew upgrade begira",
            Self::SystemManaged => "upgrade via your system package manager",
            Self::CargoDev => "rebuild with cargo build --release (or pass --target-bin for a user install)",
            Self::User | Self::Unknown => {
                "begira update --from-archive <tarball> --checksum <sha256>"
            }
        }
    }

    pub fn uninstall_hint(self) -> &'static str {
        match self {
            Self::Homebrew => "brew uninstall begira",
            Self::SystemManaged => "remove via your system package manager",
            Self::CargoDev => "development build preserved (remove target/ manually or pass --target-bin)",
            Self::User | Self::Unknown => "user-space binary removable by begira uninstall",
        }
    }
}

/// Classify a binary path into a heuristic install source.
pub fn detect_install_source(path: &Path, home: Option<&Path>) -> InstallSource {
    let s = path.to_string_lossy();
    if s.contains("/linuxbrew/")
        || s.contains("/.linuxbrew/")
        || s.contains("/opt/homebrew/")
        || s.contains("/Cellar/begira/")
    {
        return InstallSource::Homebrew;
    }
    if s.contains("/target/debug/")
        || s.contains("/target/release/")
        || s.contains("/target-beg")
    {
        return InstallSource::CargoDev;
    }
    if let Some(h) = home {
        if path.starts_with(h.join(".local/bin"))
            || path.starts_with(h.join(".cargo/bin"))
            || path.starts_with(h.join(".local/share/begira"))
            || path.starts_with(h)
        {
            return InstallSource::User;
        }
    }
    if s.starts_with("/usr/")
        || s.starts_with("/bin/")
        || s.starts_with("/sbin/")
        || s.starts_with("/nix/store/")
        || s.starts_with("/snap/")
    {
        return InstallSource::SystemManaged;
    }
    InstallSource::Unknown
}

/// Best-effort read-only GPU / runtime inventory. Never fails core.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GpuSummary {
    pub drm_cards: Vec<String>,
    pub nvidia_smi: Option<String>,
    pub rocminfo: Option<String>,
    pub vulkaninfo: Option<String>,
    pub runtimes: Vec<String>,
}

impl GpuSummary {
    fn to_json(&self) -> String {
        let cards: Vec<String> = self.drm_cards.iter().map(|s| json_string(s)).collect();
        let runtimes: Vec<String> = self.runtimes.iter().map(|s| json_string(s)).collect();
        format!(
            "{{\"drm_cards\":[{}],\"nvidia_smi\":{},\"rocminfo\":{},\"vulkaninfo\":{},\"runtimes\":[{}]}}",
            cards.join(","),
            opt_json_str(self.nvidia_smi.as_deref()),
            opt_json_str(self.rocminfo.as_deref()),
            opt_json_str(self.vulkaninfo.as_deref()),
            runtimes.join(","),
        )
    }
}

/// Minimal host summary emitted by `capabilities` and `doctor`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostSummary {
    pub os: &'static str,
    pub arch: &'static str,
    pub session_type: Option<String>,
    pub gpu: GpuSummary,
}

impl HostSummary {
    fn to_json(&self) -> String {
        format!(
            "{{\"os\":{},\"arch\":{},\"session_type\":{},\"gpu\":{}}}",
            json_string(self.os),
            json_string(self.arch),
            opt_json_str(self.session_type.as_deref()),
            self.gpu.to_json(),
        )
    }
}

/// Supported Chromium-family browser manifest locations (mirrors `extension/install-host.sh`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrowserTarget {
    pub browser: &'static str,
    pub config_dir: PathBuf,
    pub manifest_path: PathBuf,
}

pub fn browser_targets(home: &Path) -> Vec<BrowserTarget> {
    let base = home.join(".config");
    [
        ("chrome", "google-chrome"),
        ("chromium", "chromium"),
        ("brave", "BraveSoftware/Brave-Browser"),
        ("edge", "microsoft-edge"),
    ]
    .into_iter()
    .map(|(browser, subdir)| {
        let config_dir = base.join(subdir);
        let manifest_path = config_dir
            .join("NativeMessagingHosts")
            .join(NATIVE_HOST_MANIFEST);
        BrowserTarget {
            browser,
            config_dir,
            manifest_path,
        }
    })
    .collect()
}

/// Inspection result for one browser Native Messaging manifest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManifestInspection {
    pub browser: &'static str,
    pub path: PathBuf,
    pub state: &'static str, // "valid" | "placeholder_origin" | "invalid" | "dangling_symlink" | "missing"
    pub host_path: Option<String>,
    pub host_executable: bool,
    pub origins: Vec<String>,
    pub remediation: Option<String>,
}

impl ManifestInspection {
    fn to_json(&self) -> String {
        let origins: Vec<String> = self.origins.iter().map(|s| json_string(s)).collect();
        format!(
            "{{\"browser\":{},\"path\":{},\"state\":{},\"host_path\":{},\"host_executable\":{},\"origins\":[{}],\"remediation\":{}}}",
            json_string(self.browser),
            json_string(&self.path.to_string_lossy()),
            json_string(self.state),
            opt_json_str(self.host_path.as_deref()),
            self.host_executable,
            origins.join(","),
            opt_json_str(self.remediation.as_deref()),
        )
    }
}

/// Single diagnostic check reported by `begira doctor`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DoctorCheck {
    pub id: String,
    pub category: &'static str,
    pub status: &'static str, // "ok" | "warn" | "error" | "not_run"
    pub detail: String,
    pub remediation: Option<String>,
}

impl DoctorCheck {
    fn ok(id: impl Into<String>, category: &'static str, detail: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            category,
            status: "ok",
            detail: detail.into(),
            remediation: None,
        }
    }

    fn warn(
        id: impl Into<String>,
        category: &'static str,
        detail: impl Into<String>,
        remediation: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            category,
            status: "warn",
            detail: detail.into(),
            remediation: Some(remediation.into()),
        }
    }

    fn err(
        id: impl Into<String>,
        category: &'static str,
        detail: impl Into<String>,
        remediation: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            category,
            status: "error",
            detail: detail.into(),
            remediation: Some(remediation.into()),
        }
    }

    fn not_run(
        id: impl Into<String>,
        category: &'static str,
        detail: impl Into<String>,
        remediation: Option<String>,
    ) -> Self {
        Self {
            id: id.into(),
            category,
            status: "not_run",
            detail: detail.into(),
            remediation,
        }
    }

    fn to_json(&self) -> String {
        format!(
            "{{\"id\":{},\"category\":{},\"status\":{},\"detail\":{},\"remediation\":{}}}",
            json_string(&self.id),
            json_string(self.category),
            json_string(self.status),
            json_string(&self.detail),
            opt_json_str(self.remediation.as_deref()),
        )
    }
}

// ── CLI entrypoints ──────────────────────────────────────────────────────────

/// `begira capabilities [--json]`
pub fn cmd_capabilities(args: &[String]) -> i32 {
    let usage = "usage: begira capabilities [--json]";
    let mut json = false;
    for arg in args {
        match arg.as_str() {
            "--json" => json = true,
            "help" | "--help" | "-h" => {
                println!("{usage}");
                return 0;
            }
            other => {
                eprintln!("begira capabilities: unknown argument: {other}\n{usage}");
                return 2;
            }
        }
    }

    let xdg = XdgDirs::from_env();
    let home = env_home();
    let host = collect_host_summary();
    let manifests = home
        .as_deref()
        .map(|h| inspect_browser_manifests(h))
        .unwrap_or_default();
    let harnesses = detect_harnesses();
    let profiles = evaluate_all_capabilities(&xdg, &manifests, &harnesses);

    if json {
        let caps: Vec<String> = profiles.iter().map(CapabilityProfile::to_json).collect();
        println!(
            "{{\"version\":{},\"host_contract_version\":{},\"features\":{{\"wasm_analyzer\":{},\"jev_real\":{}}},\"host\":{},\"harnesses\":[{}],\"capabilities\":[{}]}}",
            json_string(env!("CARGO_PKG_VERSION")),
            tabhost::HOST_CONTRACT_VERSION,
            cfg!(feature = "wasm-analyzer"),
            cfg!(feature = "jev-real"),
            host.to_json(),
            harnesses
                .iter()
                .map(|h| json_string(h))
                .collect::<Vec<_>>()
                .join(","),
            caps.join(","),
        );
    } else {
        println!(
            "begira {} (host contract v{}, os={}, arch={}, session={})",
            env!("CARGO_PKG_VERSION"),
            tabhost::HOST_CONTRACT_VERSION,
            host.os,
            host.arch,
            host.session_type.as_deref().unwrap_or("none")
        );
        if !host.gpu.runtimes.is_empty() || !host.gpu.drm_cards.is_empty() {
            println!(
                "gpu: cards={} runtimes={}",
                host.gpu.drm_cards.len(),
                if host.gpu.runtimes.is_empty() {
                    "none".to_string()
                } else {
                    host.gpu.runtimes.join(",")
                }
            );
        }
        println!();
        for p in &profiles {
            println!("{:<14} {:<20} {}", p.name, p.status.as_str(), p.reason);
            if let Some(note) = &p.note {
                println!("               note: {note}");
            }
        }
    }
    0
}

/// `begira doctor [--capability <name>] [--json]`
pub fn cmd_doctor(args: &[String]) -> i32 {
    let usage = "usage: begira doctor [--capability <name>] [--json]";
    let mut json = false;
    let mut filter_cap: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--json" => json = true,
            "--capability" => {
                i += 1;
                let Some(val) = args.get(i) else {
                    eprintln!("begira doctor: --capability requires a name\n{usage}");
                    return 2;
                };
                if !CAPABILITY_NAMES.contains(&val.as_str()) {
                    eprintln!(
                        "begira doctor: unknown capability '{val}' (expected one of: {})\n{usage}",
                        CAPABILITY_NAMES.join(", ")
                    );
                    return 2;
                }
                filter_cap = Some(val.clone());
            }
            "help" | "--help" | "-h" => {
                println!("{usage}");
                return 0;
            }
            other => {
                eprintln!("begira doctor: unknown argument: {other}\n{usage}");
                return 2;
            }
        }
        i += 1;
    }

    let xdg = XdgDirs::from_env();
    let home = env_home();
    let exe = std::env::current_exe().ok();
    let install_source = exe
        .as_deref()
        .map(|p| detect_install_source(p, home.as_deref()))
        .unwrap_or(InstallSource::Unknown);
    let host = collect_host_summary();
    let harnesses = detect_harnesses();
    let manifests = home
        .as_deref()
        .map(inspect_browser_manifests)
        .unwrap_or_default();

    let mut checks: Vec<DoctorCheck> = Vec::new();
    let want = |name: &str| filter_cap.as_deref().map_or(true, |f| f == name);

    // 1. Binary identity & version
    if let Some(p) = &exe {
        checks.push(DoctorCheck::ok(
            "binary.identity",
            "binary",
            format!(
                "begira {} ({}, source={}, contract=v{})",
                env!("CARGO_PKG_VERSION"),
                p.display(),
                install_source.as_str(),
                tabhost::HOST_CONTRACT_VERSION
            ),
        ));
    } else {
        checks.push(DoctorCheck::warn(
            "binary.identity",
            "binary",
            "could not resolve current executable path",
            "verify Begira is installed cleanly on PATH",
        ));
    }

    // 2. Config validity & permissions
    match xdg.config_file() {
        Some(cfg_path) => match Config::load_from(&cfg_path) {
            Ok((_, LoadOutcome::Default)) => {
                checks.push(DoctorCheck::ok(
                    "config.file",
                    "config",
                    format!("using defaults ({} not created yet)", cfg_path.display()),
                ));
            }
            Ok((_, LoadOutcome::FromFile { path })) => {
                checks.push(DoctorCheck::ok(
                    "config.file",
                    "config",
                    format!("valid config v{} at {}", config::SCHEMA_VERSION, path.display()),
                ));
                if let Some(m) = file_mode(&path) {
                    if m & 0o077 != 0 {
                        checks.push(DoctorCheck::warn(
                            "config.file_mode",
                            "config",
                            format!("config file mode is {m:04o} (expected 0600)"),
                            format!("chmod 0600 '{}'", path.display()),
                        ));
                    } else {
                        checks.push(DoctorCheck::ok(
                            "config.file_mode",
                            "config",
                            format!("config file mode {m:04o}"),
                        ));
                    }
                }
            }
            Err(err) => {
                checks.push(DoctorCheck::err(
                    "config.file",
                    "config",
                    format!("invalid config at {}: {err}", cfg_path.display()),
                    format!(
                        "fix or inspect '{}' (or run 'begira config init --force' to reset)",
                        cfg_path.display()
                    ),
                ));
            }
        },
        None => {
            checks.push(DoctorCheck::warn(
                "config.file",
                "config",
                "no XDG config path resolved",
                "set HOME or XDG_CONFIG_HOME to an absolute path",
            ));
        }
    }

    // 3. XDG directories & permissions
    if let Some(cfg_dir) = xdg.config_dir() {
        check_dir_perm(&mut checks, "xdg.config_dir", &cfg_dir, true);
    }
    if let Some(data_dir) = xdg.data_dir() {
        check_dir_perm(&mut checks, "xdg.data_dir", &data_dir, false);
    }
    if let Some(state_dir) = xdg.state_dir() {
        check_dir_perm(&mut checks, "xdg.state_dir", &state_dir, false);
    }
    if let Some(cache_dir) = xdg.cache_dir() {
        check_dir_perm(&mut checks, "xdg.cache_dir", &cache_dir, false);
    }

    // 4. Socket dir writability & PTY readiness
    if want("core") || filter_cap.is_none() {
        match probe_socket_dir(&xdg) {
            Ok(sock_dir) => checks.push(DoctorCheck::ok(
                "core.socket_dir",
                "core",
                format!("writable Unix socket directory: {}", sock_dir.display()),
            )),
            Err(msg) => checks.push(DoctorCheck::err(
                "core.socket_dir",
                "core",
                format!("socket directory probe failed: {msg}"),
                "ensure XDG_RUNTIME_DIR or /tmp exists and is writable",
            )),
        }
        match probe_pty_readiness() {
            Ok(()) => checks.push(DoctorCheck::ok(
                "core.pty",
                "core",
                "/dev/ptmx opened successfully",
            )),
            Err(msg) => checks.push(DoctorCheck::err(
                "core.pty",
                "core",
                format!("PTY probe failed: {msg}"),
                "check /dev/ptmx permissions or container PTY allocation",
            )),
        }
    }

    // 5. Native Messaging manifests
    if want("browser") {
        let mut any_valid = false;
        let mut any_placeholder = false;
        for m in &manifests {
            match m.state {
                "valid" => {
                    any_valid = true;
                    checks.push(DoctorCheck::ok(
                        format!("browser.manifest.{}", m.browser),
                        "browser",
                        format!("valid manifest at {}", m.path.display()),
                    ));
                }
                "placeholder_origin" => {
                    any_placeholder = true;
                    checks.push(DoctorCheck::warn(
                        format!("browser.manifest.{}", m.browser),
                        "browser",
                        format!(
                            "manifest has placeholder extension ID at {}",
                            m.path.display()
                        ),
                        m.remediation
                            .clone()
                            .unwrap_or_else(|| "begira setup --capability browser --extension-id <ID>".to_string()),
                    ));
                }
                "dangling_symlink" => {
                    checks.push(DoctorCheck::err(
                        format!("browser.manifest.{}", m.browser),
                        "browser",
                        format!("dangling symlink at {}", m.path.display()),
                        m.remediation
                            .clone()
                            .unwrap_or_else(|| "begira uninstall && begira setup --capability browser".to_string()),
                    ));
                }
                "invalid" => {
                    checks.push(DoctorCheck::err(
                        format!("browser.manifest.{}", m.browser),
                        "browser",
                        format!("invalid manifest at {}", m.path.display()),
                        m.remediation
                            .clone()
                            .unwrap_or_else(|| "begira setup --capability browser".to_string()),
                    ));
                }
                _ => {}
            }
        }
        if !any_valid && !any_placeholder && manifests.iter().all(|m| m.state == "missing") {
            checks.push(DoctorCheck::not_run(
                "browser.manifest",
                "browser",
                "no Native Messaging host manifests installed (chrome/chromium/brave/edge)",
                Some("run 'begira setup --capability browser --extension-id <ID>'".to_string()),
            ));
        }
    }

    // 6. Agent harnesses on PATH
    if want("cognitive") || filter_cap.is_none() {
        if harnesses.is_empty() {
            checks.push(DoctorCheck::not_run(
                "agents.harnesses",
                "cognitive",
                "no MCP/ACP agent harnesses found on PATH (codex, claude, opencode, agy)",
                Some("install a supported agent CLI and use 'begira setup --mcp-client <name>'".to_string()),
            ));
        } else {
            checks.push(DoctorCheck::ok(
                "agents.harnesses",
                "cognitive",
                format!("detected on PATH: {}", harnesses.join(", ")),
            ));
        }
    }

    // 7. Hardware / GPU read-only summary
    checks.push(DoctorCheck::ok(
        "host.gpu",
        "host",
        if host.gpu.drm_cards.is_empty() && host.gpu.runtimes.is_empty() {
            "no DRM cards or GPU runtimes detected (CPU-only core unaffected)".to_string()
        } else {
            format!(
                "cards={} runtimes={}",
                host.gpu.drm_cards.len(),
                if host.gpu.runtimes.is_empty() {
                    "none".to_string()
                } else {
                    host.gpu.runtimes.join(",")
                }
            )
        },
    ));

    // 8. Reused capability probes (filtered when --capability is set)
    if want("observability") {
        checks.push(DoctorCheck::not_run(
            "observability.obi",
            "observability",
            "OBI/eBPF is strictly read-only external-producer consumption (no kernel probes installed or privileges elevated)",
            Some("point an authorized external OTLP/OBI producer at POST /v1/traces and check 'begira obi-status'".to_string()),
        ));
    }
    if want("desktop") {
        let p = wayland::probe_portal();
        if p.coverage == "present" && p.pipewire_socket_present {
            checks.push(DoctorCheck::ok(
                "desktop.wayland_portal",
                "desktop",
                "portal reachable and PipeWire socket present (capture still requires explicit human gesture)",
            ));
        } else if p.coverage == "present" {
            checks.push(DoctorCheck::warn(
                "desktop.wayland_portal",
                "desktop",
                "portal reachable but PipeWire socket is absent",
                "ensure PipeWire is running in your graphical session",
            ));
        } else {
            let reason = p.absent_reason.unwrap_or_else(|| "unavailable".to_string());
            checks.push(DoctorCheck::not_run(
                "desktop.wayland_portal",
                "desktop",
                format!("portal absent ({reason})"),
                Some("run inside a Wayland session with xdg-desktop-portal and PipeWire".to_string()),
            ));
        }
    }
    if want("perception") {
        let adapters = perception::probe_adapters();
        let real_count = adapters.iter().filter(|a| a.real_present).count();
        if real_count == adapters.len() && !adapters.is_empty() {
            checks.push(DoctorCheck::ok(
                "perception.adapters",
                "perception",
                format!("all {real_count} perception adapters present"),
            ));
        } else if real_count > 0 {
            checks.push(DoctorCheck::warn(
                "perception.adapters",
                "perception",
                format!(
                    "{real_count}/{} perception adapters present (others NOT_RUN)",
                    adapters.len()
                ),
                "run 'begira perception' for per-adapter details",
            ));
        } else {
            checks.push(DoctorCheck::not_run(
                "perception.adapters",
                "perception",
                "no real perception models detected (double-only fixtures; real inference NOT_RUN)",
                Some("run 'begira perception' for model lookup paths".to_string()),
            ));
        }
    }
    if want("predictive") {
        let rep = predict::probe_baseline();
        let drift_abstained = matches!(rep.drift_outcome, ForecastOutcome::Abstained { .. });
        let stale_discarded = matches!(rep.stale_outcome, ForecastOutcome::DiscardedStale);
        if rep.stationary_prediction.is_some() && drift_abstained && stale_discarded {
            checks.push(DoctorCheck::ok(
                "predictive.baseline",
                "predictive",
                "EWMA/CUSUM baseline probe passed (stationary predicted, drift abstained, stale discarded)",
            ));
        } else {
            checks.push(DoctorCheck::warn(
                "predictive.baseline",
                "predictive",
                "EWMA/CUSUM baseline probe did not meet expected outcomes",
                "run 'begira predict' to inspect the probe report",
            ));
        }
    }
    if want("voice") {
        let engines = voice::probe_engines();
        let external_real: Vec<&str> = engines
            .iter()
            .filter(|e| e.component != "vad" && e.state == EngineState::Real)
            .map(|e| e.id)
            .collect();
        if !external_real.is_empty() {
            checks.push(DoctorCheck::ok(
                "voice.engines",
                "voice",
                format!("in-process VAD + external engines on PATH: {}", external_real.join(", ")),
            ));
        } else {
            checks.push(DoctorCheck::not_run(
                "voice.engines",
                "voice",
                "in-process VAD available; external ASR/TTS (whisper, piper, espeak-ng) NOT_RUN",
                Some("install whisper/piper/espeak-ng on PATH for local ASR/TTS".to_string()),
            ));
        }
    }

    let ok_count = checks.iter().filter(|c| c.status == "ok").count();
    let warn_count = checks.iter().filter(|c| c.status == "warn").count();
    let err_count = checks.iter().filter(|c| c.status == "error").count();
    let not_run_count = checks.iter().filter(|c| c.status == "not_run").count();
    let exit_code = if err_count > 0 { 1 } else { 0 };

    if json {
        let checks_json: Vec<String> = checks.iter().map(DoctorCheck::to_json).collect();
        let manifests_json: Vec<String> = manifests.iter().map(ManifestInspection::to_json).collect();
        println!(
            "{{\"version\":{},\"install_source\":{},\"binary\":{},\"host_contract_version\":{},\"host\":{},\"manifests\":[{}],\"harnesses\":[{}],\"summary\":{{\"ok\":{},\"warn\":{},\"error\":{},\"not_run\":{}}},\"checks\":[{}]}}",
            json_string(env!("CARGO_PKG_VERSION")),
            json_string(install_source.as_str()),
            opt_json_str(exe.as_ref().map(|p| p.to_string_lossy()).as_deref()),
            tabhost::HOST_CONTRACT_VERSION,
            host.to_json(),
            manifests_json.join(","),
            harnesses
                .iter()
                .map(|h| json_string(h))
                .collect::<Vec<_>>()
                .join(","),
            ok_count,
            warn_count,
            err_count,
            not_run_count,
            checks_json.join(","),
        );
    } else {
        println!(
            "begira doctor — v{} ({}, contract v{})",
            env!("CARGO_PKG_VERSION"),
            install_source.as_str(),
            tabhost::HOST_CONTRACT_VERSION
        );
        for c in &checks {
            println!("[{:<7}] {:<26} {}", c.status.to_uppercase(), c.id, c.detail);
            if let Some(rem) = &c.remediation {
                println!("          fix: {rem}");
            }
        }
        println!(
            "summary: ok={ok_count} warn={warn_count} error={err_count} not_run={not_run_count}"
        );
    }

    exit_code
}

/// `begira setup [--capability core,browser,...] [--non-interactive] [--mcp-client codex|claude|opencode] [--apply-mcp] [--extension-id ID] [--dry-run] [--json]`
pub fn cmd_setup(args: &[String]) -> i32 {
    let usage = "usage: begira setup [--capability core,browser,...] [--non-interactive] \
                 [--mcp-client codex|claude|opencode] [--apply-mcp] [--extension-id ID] [--dry-run] [--json]";
    let mut json = false;
    let mut dry_run = false;
    let mut apply_mcp = false;
    let mut _non_interactive = false;
    let mut mcp_client: Option<String> = None;
    let mut extension_id: Option<String> = None;
    let mut selected: BTreeSet<String> = BTreeSet::new();
    let mut explicit_caps = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--json" => json = true,
            "--dry-run" => dry_run = true,
            "--non-interactive" => _non_interactive = true,
            "--apply-mcp" => apply_mcp = true,
            "--capability" => {
                i += 1;
                let Some(val) = args.get(i) else {
                    eprintln!("begira setup: --capability requires a value\n{usage}");
                    return 2;
                };
                explicit_caps = true;
                for part in val.split(',') {
                    let cap = part.trim();
                    if cap.is_empty() || !CAPABILITY_NAMES.contains(&cap) {
                        eprintln!(
                            "begira setup: unknown capability '{cap}' (expected one of: {})\n{usage}",
                            CAPABILITY_NAMES.join(", ")
                        );
                        return 2;
                    }
                    selected.insert(cap.to_string());
                }
            }
            "--mcp-client" => {
                i += 1;
                let Some(val) = args.get(i) else {
                    eprintln!("begira setup: --mcp-client requires codex|claude|opencode\n{usage}");
                    return 2;
                };
                if !matches!(val.as_str(), "codex" | "claude" | "opencode") {
                    eprintln!("begira setup: unsupported --mcp-client '{val}' (expected codex|claude|opencode)\n{usage}");
                    return 2;
                }
                mcp_client = Some(val.clone());
            }
            "--extension-id" => {
                i += 1;
                let Some(val) = args.get(i) else {
                    eprintln!("begira setup: --extension-id requires an ID\n{usage}");
                    return 2;
                };
                if !is_valid_extension_id(val) {
                    eprintln!("begira setup: invalid --extension-id '{val}' (expected [A-Za-z0-9_-]{{8,64}})");
                    return 2;
                }
                extension_id = Some(val.clone());
            }
            "help" | "--help" | "-h" => {
                println!("{usage}");
                return 0;
            }
            other => {
                eprintln!("begira setup: unknown argument: {other}\n{usage}");
                return 2;
            }
        }
        i += 1;
    }

    // Default to `core` only; always include `core` as the baseline.
    if !explicit_caps {
        selected.insert("core".to_string());
    } else {
        selected.insert("core".to_string());
    }

    let xdg = XdgDirs::from_env();
    let home = env_home();
    let exe = match std::env::current_exe() {
        Ok(p) => p,
        Err(err) => {
            eprintln!("begira setup: could not resolve current executable: {err}");
            return 1;
        }
    };

    let mut actions: Vec<String> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();
    let mut exit_code = 0;

    // 1. Ensure XDG dirs (0700 on config_dir) and initialize config.toml only if missing.
    let dir_targets: Vec<(&str, PathBuf, bool)> = [
        ("config_dir", xdg.config_dir(), true),
        ("data_dir", xdg.data_dir(), false),
        ("findings_dir", Some(xdg.findings_dir()), false),
        ("models_dir", xdg.models_dir(), false),
        ("extensions_dir", xdg.extensions_dir(), false),
        ("state_dir", xdg.state_dir(), false),
        ("cache_dir", xdg.cache_dir(), false),
    ]
    .into_iter()
    .filter_map(|(label, opt, secure)| opt.map(|p| (label, p, secure)))
    .collect();

    for (label, dir, secure) in &dir_targets {
        if dry_run {
            let state = if dir.exists() { "exists" } else { "would_create" };
            actions.push(format!("{label}: {state} ({})", dir.display()));
            continue;
        }
        let res = if *secure {
            config::ensure_secure_dir(dir)
        } else {
            fs::create_dir_all(dir)
        };
        match res {
            Ok(()) => actions.push(format!("{label}: ensured ({})", dir.display())),
            Err(err) => {
                eprintln!("begira setup: failed to ensure {label} ({}): {err}", dir.display());
                return 1;
            }
        }
    }

    if let Some(cfg_file) = xdg.config_file() {
        if fs::symlink_metadata(&cfg_file).is_ok() {
            match Config::load_from(&cfg_file) {
                Ok(_) => actions.push(format!(
                    "config_file: preserved existing ({})",
                    cfg_file.display()
                )),
                Err(err) => {
                    warnings.push(format!(
                        "existing config at {} is invalid and was NOT overwritten: {err}",
                        cfg_file.display()
                    ));
                    exit_code = 1;
                }
            }
        } else if dry_run {
            actions.push(format!("config_file: would_init ({})", cfg_file.display()));
        } else if let Err(err) = config::init_config_file(&cfg_file, false) {
            eprintln!("begira setup: failed to init {}: {err}", cfg_file.display());
            return 1;
        } else {
            actions.push(format!("config_file: initialized ({})", cfg_file.display()));
        }
    } else {
        warnings.push("no XDG config path resolved (set HOME or XDG_CONFIG_HOME)".to_string());
    }

    // 2. Browser Native Messaging host manifest when `browser` is selected.
    let mut browser_paths: Vec<String> = Vec::new();
    if selected.contains("browser") {
        let Some(h) = home.as_deref() else {
            eprintln!("begira setup: HOME is required to install browser Native Messaging manifests");
            return 1;
        };
        match install_browser_manifests(h, &exe, extension_id.as_deref(), dry_run) {
            Ok((paths, used_script)) => {
                for p in &paths {
                    let verb = if dry_run { "would_write" } else { "installed" };
                    let via = if used_script { "install-host.sh" } else { "builtin" };
                    actions.push(format!("browser_manifest: {verb} {p} (via {via})"));
                }
                browser_paths = paths;
                if extension_id.is_none() {
                    warnings.push(format!(
                        "no --extension-id provided; placeholder '{PLACEHOLDER_EXTENSION_ID}' written — re-run with --extension-id <ID> after loading the extension"
                    ));
                }
            }
            Err(err) => {
                eprintln!("begira setup: browser manifest setup failed: {err}");
                return 1;
            }
        }
    }

    // 3. MCP client integration snippet (explicit --apply-mcp required to execute native CLI).
    let mut mcp_snippet: Option<String> = None;
    let mut mcp_applied = false;
    if let Some(client) = mcp_client.as_deref() {
        let exe_s = exe.to_string_lossy();
        let (snippet, apply_cmd) = mcp_client_instructions(client, &exe_s);
        mcp_snippet = Some(snippet.clone());
        if apply_mcp && !dry_run {
            if let Some((prog, cmd_args)) = apply_cmd {
                if find_on_path(prog).is_some() {
                    match Command::new(prog).args(&cmd_args).status() {
                        Ok(st) if st.success() => {
                            mcp_applied = true;
                            actions.push(format!("mcp_client: executed {prog} for {client}"));
                        }
                        Ok(st) => {
                            warnings.push(format!(
                                "{prog} exited with {st}; run manually: {snippet}"
                            ));
                        }
                        Err(err) => {
                            warnings.push(format!(
                                "failed to execute {prog}: {err}; run manually: {snippet}"
                            ));
                        }
                    }
                } else {
                    warnings.push(format!(
                        "{prog} not found on PATH; run manually: {snippet}"
                    ));
                }
            } else {
                warnings.push(format!(
                    "{client} has no automatic CLI registration command; add this snippet manually"
                ));
            }
        } else {
            actions.push(format!(
                "mcp_client: printed {client} instructions (note: per-session --socket <SOCK>)"
            ));
        }
    }

    // 4. Minimal functional smoke check (skipped on --dry-run).
    let mut smoke_ok = true;
    let mut smoke_detail = "skipped (dry-run)".to_string();
    if !dry_run {
        let mut failures: Vec<String> = Vec::new();
        if let Err(e) = probe_socket_dir(&xdg) {
            failures.push(format!("socket_dir: {e}"));
        }
        match run_probe_cmd(&exe.to_string_lossy(), &["version"], PROBE_TIMEOUT_MS) {
            Some(out) if out.trim().starts_with("begira ") => {}
            Some(out) => failures.push(format!("unexpected version output: {}", out.trim())),
            None => failures.push("self-exec '<exe> version' failed".to_string()),
        }
        if failures.is_empty() {
            smoke_detail = "config/socket/version smoke check passed".to_string();
        } else {
            smoke_ok = false;
            smoke_detail = failures.join("; ");
            exit_code = 1;
        }
    }

    // 5. Re-evaluate capabilities for summary.
    let manifests = home
        .as_deref()
        .map(inspect_browser_manifests)
        .unwrap_or_default();
    let harnesses = detect_harnesses();
    let profiles = evaluate_all_capabilities(&xdg, &manifests, &harnesses);

    if json {
        let sel_json: Vec<String> = selected.iter().map(|s| json_string(s)).collect();
        let act_json: Vec<String> = actions.iter().map(|s| json_string(s)).collect();
        let warn_json: Vec<String> = warnings.iter().map(|s| json_string(s)).collect();
        let bp_json: Vec<String> = browser_paths.iter().map(|s| json_string(s)).collect();
        let caps_json: Vec<String> = profiles.iter().map(CapabilityProfile::to_json).collect();
        println!(
            "{{\"dry_run\":{},\"selected\":[{}],\"actions\":[{}],\"warnings\":[{}],\"browser_manifests\":[{}],\"mcp_client\":{},\"mcp_snippet\":{},\"mcp_applied\":{},\"smoke\":{{\"ok\":{},\"detail\":{}}},\"capabilities\":[{}]}}",
            dry_run,
            sel_json.join(","),
            act_json.join(","),
            warn_json.join(","),
            bp_json.join(","),
            opt_json_str(mcp_client.as_deref()),
            opt_json_str(mcp_snippet.as_deref()),
            mcp_applied,
            smoke_ok,
            json_string(&smoke_detail),
            caps_json.join(","),
        );
    } else {
        println!(
            "begira setup{} (capabilities: {})",
            if dry_run { " [dry-run]" } else { "" },
            selected.iter().cloned().collect::<Vec<_>>().join(",")
        );
        for a in &actions {
            println!("  - {a}");
        }
        if let Some(snippet) = &mcp_snippet {
            println!("\nMCP client configuration (per-session --socket <SOCK> model):");
            println!("  {snippet}");
        }
        for w in &warnings {
            println!("  ! warning: {w}");
        }
        println!("smoke: {smoke_detail}");
        println!("capabilities:");
        for p in &profiles {
            println!("  {:<14} {:<20} {}", p.name, p.status.as_str(), p.reason);
        }
    }

    exit_code
}

/// `begira update [--check] [--from-archive <path> --checksum <sha256>] [--target-bin <path>] [--dry-run] [--json]`
pub fn cmd_update(args: &[String]) -> i32 {
    let usage = "usage: begira update [--check] [--from-archive <path> --checksum <sha256>] \
                 [--target-bin <path>] [--dry-run] [--json]";
    let mut json = false;
    let mut dry_run = false;
    let mut check_only = false;
    let mut from_archive: Option<PathBuf> = None;
    let mut checksum: Option<String> = None;
    let mut target_bin: Option<PathBuf> = None;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--json" => json = true,
            "--dry-run" => dry_run = true,
            "--check" => check_only = true,
            "--from-archive" => {
                i += 1;
                let Some(val) = args.get(i) else {
                    eprintln!("begira update: --from-archive requires a path\n{usage}");
                    return 2;
                };
                from_archive = Some(PathBuf::from(val));
            }
            "--checksum" => {
                i += 1;
                let Some(val) = args.get(i) else {
                    eprintln!("begira update: --checksum requires a sha256 hex digest\n{usage}");
                    return 2;
                };
                checksum = Some(val.trim().to_ascii_lowercase());
            }
            "--target-bin" => {
                i += 1;
                let Some(val) = args.get(i) else {
                    eprintln!("begira update: --target-bin requires a path\n{usage}");
                    return 2;
                };
                target_bin = Some(PathBuf::from(val));
            }
            "help" | "--help" | "-h" => {
                println!("{usage}");
                return 0;
            }
            other => {
                eprintln!("begira update: unknown argument: {other}\n{usage}");
                return 2;
            }
        }
        i += 1;
    }

    let xdg = XdgDirs::from_env();
    let home = env_home();
    let target = match target_bin.or_else(|| std::env::current_exe().ok()) {
        Some(p) => p,
        None => {
            eprintln!("begira update: could not determine target binary path");
            return 1;
        }
    };

    // Inspect target with symlink_metadata before install-source detection, backup, or replace.
    let (target_exists, target_mode) = match fs::symlink_metadata(&target) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return emit_update_error(
                    json,
                    "invalid_target",
                    "refusing to replace symlink target binary",
                    &target,
                    false,
                    None,
                );
            }
            if !meta.file_type().is_file() {
                return emit_update_error(
                    json,
                    "invalid_target",
                    "refusing to replace non-regular target path",
                    &target,
                    false,
                    None,
                );
            }
            (true, meta.permissions().mode() & 0o777)
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => (false, 0o755),
        Err(err) => {
            return emit_update_error(
                json,
                "invalid_target",
                &format!("cannot inspect target binary {}: {err}", target.display()),
                &target,
                false,
                None,
            );
        }
    };

    let source = detect_install_source(&target, home.as_deref());

    // Refuse overwriting managed package installs (Homebrew, system package manager).
    if source.is_managed() {
        let hint = source.upgrade_hint();
        if json {
            println!(
                "{{\"status\":\"managed_install\",\"install_source\":{},\"target_bin\":{},\"dry_run\":{},\"remediation\":{}}}",
                json_string(source.as_str()),
                json_string(&target.to_string_lossy()),
                dry_run,
                json_string(hint),
            );
        } else {
            println!(
                "begira update: {} is managed by {} — use: {hint}",
                target.display(),
                source.as_str()
            );
        }
        return if check_only { 0 } else { 1 };
    }

    // Without an explicit archive + checksum, do NOT touch the network or fake success.
    let Some(archive) = from_archive else {
        let msg = "online auto-update is NOT_RUN: supply --from-archive <tarball> --checksum <sha256> for verified offline updates";
        if json {
            println!(
                "{{\"status\":\"not_run\",\"check_only\":{},\"install_source\":{},\"current_version\":{},\"target_bin\":{},\"dry_run\":{},\"reason\":{}}}",
                check_only,
                json_string(source.as_str()),
                json_string(env!("CARGO_PKG_VERSION")),
                json_string(&target.to_string_lossy()),
                dry_run,
                json_string(msg),
            );
        } else {
            println!("begira update: NOT_RUN — {msg}");
        }
        return 0;
    };

    // Fail-closed: checksum is mandatory and must be a 64-char hex SHA-256 digest.
    let Some(expected_sha) = checksum else {
        eprintln!("begira update: --checksum <sha256> is required with --from-archive");
        return 2;
    };
    if !is_valid_sha256_hex(&expected_sha) {
        eprintln!("begira update: invalid --checksum (expected 64 hexadecimal SHA-256 characters)");
        return 2;
    }

    // 1. Copy archive into a private staging dir first, then verify SHA-256 on the
    // private copy (eliminates hash-then-extract TOCTOU).
    let stamp = unique_stamp();
    let stage_root = xdg
        .cache_dir()
        .unwrap_or_else(|| std::env::temp_dir().join(config::APP_DIR_NAME))
        .join("updates")
        .join(format!("stage-{stamp}"));
    let extract_dir = stage_root.join("extracted");
    if let Err(err) = fs::create_dir_all(&extract_dir) {
        return emit_update_error(
            json,
            "staging_failed",
            &format!("failed to create staging dir {}: {err}", stage_root.display()),
            &target,
            false,
            None,
        );
    }
    let _ = fs::set_permissions(&stage_root, fs::Permissions::from_mode(0o700));
    let staged_archive = stage_root.join("archive.tar");
    if let Err(err) = copy_and_sync(&archive, &staged_archive, 0o600) {
        let _ = fs::remove_dir_all(&stage_root);
        return emit_update_error(
            json,
            "archive_read_failed",
            &format!("failed to stage archive {}: {err}", archive.display()),
            &target,
            false,
            None,
        );
    }

    let actual_sha = match sha256_file(&staged_archive) {
        Ok(d) => d,
        Err(err) => {
            let _ = fs::remove_dir_all(&stage_root);
            return emit_update_error(
                json,
                "archive_read_failed",
                &format!("failed to hash staged archive: {err}"),
                &target,
                false,
                None,
            );
        }
    };
    if actual_sha != expected_sha {
        let _ = fs::remove_dir_all(&stage_root);
        return emit_update_error(
            json,
            "checksum_mismatch",
            "archive SHA-256 mismatch; refusing to extract or replace binary",
            &target,
            false,
            None,
        );
    }

    // 2. Validate archive entries (reject absolute, '..', symlinks, hardlinks, devices)
    // and extract with --no-same-owner --no-same-permissions.
    let extract_res = extract_archive(&staged_archive, &extract_dir);
    if let Err(msg) = extract_res {
        let _ = fs::remove_dir_all(&stage_root);
        return emit_update_error(json, "extract_failed", &msg, &target, false, None);
    }

    let Some(staged_bin) = find_staged_binary(&extract_dir) else {
        let _ = fs::remove_dir_all(&stage_root);
        return emit_update_error(
            json,
            "binary_not_found",
            "archive did not contain a regular 'begira' binary",
            &target,
            false,
            None,
        );
    };

    // Ensure executable bit on staged binary before verifying it runs.
    let _ = fs::set_permissions(&staged_bin, fs::Permissions::from_mode(0o755));
    let Some(new_version_line) =
        run_probe_cmd(&staged_bin.to_string_lossy(), &["version"], PROBE_TIMEOUT_MS)
            .map(|s| s.trim().to_string())
            .filter(|s| s.starts_with("begira "))
    else {
        let _ = fs::remove_dir_all(&stage_root);
        return emit_update_error(
            json,
            "staged_verify_failed",
            "extracted binary failed '<staged> version' smoke check",
            &target,
            false,
            None,
        );
    };

    if dry_run || check_only {
        let _ = fs::remove_dir_all(&stage_root);
        if json {
            println!(
                "{{\"status\":\"verified_dry_run\",\"dry_run\":{},\"check_only\":{},\"checksum_verified\":true,\"sha256\":{},\"new_version\":{},\"target_bin\":{}}}",
                dry_run,
                check_only,
                json_string(&actual_sha),
                json_string(&new_version_line),
                json_string(&target.to_string_lossy()),
            );
        } else {
            println!(
                "begira update [dry-run]: verified {} (sha256={}) -> would replace {}",
                new_version_line,
                actual_sha,
                target.display()
            );
        }
        return 0;
    }

    // 3. Back up existing target binary and write rollback metadata.
    let prev_version = target_exists
        .then(|| {
            run_probe_cmd(&target.to_string_lossy(), &["version"], PROBE_TIMEOUT_MS)
                .map(|s| s.trim().to_string())
        })
        .flatten();
    let backup_dir = xdg
        .state_dir_or_tmp()
        .join("update-backup")
        .join(format!("backup-{stamp}"));
    let mut backup_path: Option<PathBuf> = None;
    if target_exists {
        if let Err(err) = fs::create_dir_all(&backup_dir) {
            let _ = fs::remove_dir_all(&stage_root);
            return emit_update_error(
                json,
                "backup_failed",
                &format!("failed to create backup dir: {err}"),
                &target,
                false,
                None,
            );
        }
        let bak = backup_dir.join("begira.bak");
        if let Err(err) = copy_and_sync(&target, &bak, target_mode) {
            let _ = fs::remove_dir_all(&stage_root);
            return emit_update_error(
                json,
                "backup_failed",
                &format!("failed to back up {}: {err}", target.display()),
                &target,
                false,
                None,
            );
        }
        let meta = format!(
            "{{\"target_bin\":{},\"backup_path\":{},\"previous_version\":{},\"new_version\":{},\"archive_sha256\":{},\"timestamp\":{}}}\n",
            json_string(&target.to_string_lossy()),
            json_string(&bak.to_string_lossy()),
            opt_json_str(prev_version.as_deref()),
            json_string(&new_version_line),
            json_string(&actual_sha),
            json_string(&stamp),
        );
        let _ = fs::write(backup_dir.join("rollback.json"), meta);
        backup_path = Some(bak);
    }

    // 4. Atomic sibling copy + fsync + rename replacement (preserving target mode)
    // with automatic rollback on failure.
    let parent = match target.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };
    let tmp_dest = parent.join(format!(".begira.update.tmp.{stamp}"));
    let replace_res = (|| -> io::Result<()> {
        copy_and_sync(&staged_bin, &tmp_dest, target_mode)?;
        fs::rename(&tmp_dest, &target)?;
        Ok(())
    })();

    if let Err(err) = replace_res {
        let _ = fs::remove_file(&tmp_dest);
        let rolled_back = rollback_from_backup(backup_path.as_deref(), &target, target_mode);
        let _ = fs::remove_dir_all(&stage_root);
        return emit_update_error(
            json,
            "replace_failed",
            &format!("atomic replace failed: {err}"),
            &target,
            rolled_back,
            backup_path.as_deref(),
        );
    }

    // 5. Post-replace verification; rollback automatically on failure.
    let verified_after = run_probe_cmd(&target.to_string_lossy(), &["version"], PROBE_TIMEOUT_MS)
        .map(|s| s.trim().to_string())
        .filter(|s| s == &new_version_line);
    let _ = fs::remove_dir_all(&stage_root);

    if verified_after.is_none() {
        let rolled_back = rollback_from_backup(backup_path.as_deref(), &target, target_mode);
        return emit_update_error(
            json,
            "post_verify_failed",
            "installed binary failed post-replace verification",
            &target,
            rolled_back,
            backup_path.as_deref(),
        );
    }

    if json {
        println!(
            "{{\"status\":\"updated\",\"checksum_verified\":true,\"sha256\":{},\"previous_version\":{},\"new_version\":{},\"target_bin\":{},\"backup_path\":{}}}",
            json_string(&actual_sha),
            opt_json_str(prev_version.as_deref()),
            json_string(&new_version_line),
            json_string(&target.to_string_lossy()),
            opt_json_str(backup_path.as_ref().map(|p| p.to_string_lossy()).as_deref()),
        );
    } else {
        println!(
            "begira update: updated {} -> {} ({})",
            target.display(),
            new_version_line,
            backup_path
                .as_ref()
                .map(|p| format!("backup={}", p.display()))
                .unwrap_or_else(|| "no previous binary".to_string())
        );
    }
    0
}

/// `begira uninstall [--purge-cache] [--purge-data --yes] [--target-bin <path>] [--dry-run] [--json]`
pub fn cmd_uninstall(args: &[String]) -> i32 {
    let usage = "usage: begira uninstall [--purge-cache] [--purge-data --yes] \
                 [--target-bin <path>] [--dry-run] [--json]";
    let mut json = false;
    let mut dry_run = false;
    let mut purge_cache = false;
    let mut purge_data = false;
    let mut yes = false;
    let mut target_bin: Option<PathBuf> = None;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--json" => json = true,
            "--dry-run" => dry_run = true,
            "--purge-cache" => purge_cache = true,
            "--purge-data" => purge_data = true,
            "--yes" => yes = true,
            "--target-bin" => {
                i += 1;
                let Some(val) = args.get(i) else {
                    eprintln!("begira uninstall: --target-bin requires a path\n{usage}");
                    return 2;
                };
                target_bin = Some(PathBuf::from(val));
            }
            "help" | "--help" | "-h" => {
                println!("{usage}");
                return 0;
            }
            other => {
                eprintln!("begira uninstall: unknown argument: {other}\n{usage}");
                return 2;
            }
        }
        i += 1;
    }

    // Fail-closed: never purge user data/findings/models without explicit --yes.
    if purge_data && !yes {
        eprintln!(
            "begira uninstall: --purge-data requires --yes to prevent accidental loss of findings/models"
        );
        return 2;
    }

    let xdg = XdgDirs::from_env();
    let home = env_home();
    let explicit_target = target_bin.is_some();
    let target = target_bin.or_else(|| std::env::current_exe().ok());

    let mut removed: Vec<String> = Vec::new();
    let mut preserved: Vec<String> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();
    let mut exit_code = 0;

    // 1. Remove Native Messaging host manifests (including dangling symlinks).
    if let Some(h) = home.as_deref() {
        for t in browser_targets(h) {
            if fs::symlink_metadata(&t.manifest_path).is_ok() {
                if dry_run {
                    removed.push(format!("would_remove manifest: {}", t.manifest_path.display()));
                } else {
                    match fs::remove_file(&t.manifest_path) {
                        Ok(()) => removed.push(format!("manifest: {}", t.manifest_path.display())),
                        Err(err) => {
                            warnings.push(format!(
                                "failed to remove manifest {}: {err}",
                                t.manifest_path.display()
                            ));
                            exit_code = 1;
                        }
                    }
                }
            }
        }
    }

    // 2. Remove binary (refuse managed installs like Homebrew/system package managers).
    if let Some(bin) = &target {
        let source = detect_install_source(bin, home.as_deref());
        if source.is_managed() {
            let hint = source.uninstall_hint();
            warnings.push(format!(
                "refusing to remove {} binary {} — use: {hint}",
                source.as_str(),
                bin.display()
            ));
            preserved.push(format!("binary ({}): {}", source.as_str(), bin.display()));
            exit_code = 1;
        } else if source == InstallSource::CargoDev && !explicit_target {
            preserved.push(format!("binary (cargo_dev): {}", bin.display()));
            warnings.push(source.uninstall_hint().to_string());
        } else if fs::symlink_metadata(bin).is_ok() {
            if dry_run {
                removed.push(format!("would_remove binary: {}", bin.display()));
            } else {
                match fs::remove_file(bin) {
                    Ok(()) => removed.push(format!("binary: {}", bin.display())),
                    Err(err) => {
                        warnings.push(format!("failed to remove binary {}: {err}", bin.display()));
                        exit_code = 1;
                    }
                }
            }
        }
    }

    // 3. Config dir is ALWAYS preserved by uninstall.
    if let Some(cfg_dir) = xdg.config_dir() {
        if cfg_dir.exists() {
            preserved.push(format!("config_dir: {}", cfg_dir.display()));
        }
    }

    // 4. Cache dir removed only with --purge-cache (refuse symlinks).
    if let Some(cache_dir) = xdg.cache_dir() {
        remove_dir_if_real(
            "cache_dir",
            &cache_dir,
            purge_cache,
            dry_run,
            &mut removed,
            &mut preserved,
            &mut warnings,
            &mut exit_code,
        );
    }

    // 5. Data dir (findings, models) removed only with --purge-data --yes (refuse symlinks).
    if let Some(data_dir) = xdg.data_dir() {
        remove_dir_if_real(
            "data_dir",
            &data_dir,
            purge_data && yes,
            dry_run,
            &mut removed,
            &mut preserved,
            &mut warnings,
            &mut exit_code,
        );
    }

    if json {
        let rem_j: Vec<String> = removed.iter().map(|s| json_string(s)).collect();
        let pre_j: Vec<String> = preserved.iter().map(|s| json_string(s)).collect();
        let warn_j: Vec<String> = warnings.iter().map(|s| json_string(s)).collect();
        println!(
            "{{\"dry_run\":{},\"purge_cache\":{},\"purge_data\":{},\"removed\":[{}],\"preserved\":[{}],\"warnings\":[{}]}}",
            dry_run,
            purge_cache,
            purge_data,
            rem_j.join(","),
            pre_j.join(","),
            warn_j.join(","),
        );
    } else {
        println!(
            "begira uninstall{}",
            if dry_run { " [dry-run]" } else { "" }
        );
        for r in &removed {
            println!("  removed: {r}");
        }
        for p in &preserved {
            println!("  preserved: {p}");
        }
        for w in &warnings {
            println!("  ! warning: {w}");
        }
    }

    exit_code
}

// ── Capability evaluation (reusing existing probes) ──────────────────────────

fn evaluate_all_capabilities(
    xdg: &XdgDirs,
    manifests: &[ManifestInspection],
    harnesses: &[String],
) -> Vec<CapabilityProfile> {
    let pty_ok = probe_pty_readiness();
    let sock_ok = probe_socket_dir(xdg);

    let core = match (&pty_ok, &sock_ok) {
        (Ok(()), Ok(dir)) => CapabilityProfile {
            name: "core",
            status: CapabilityStatus::Operational,
            reason: format!("PTY ready (/dev/ptmx) and socket dir writable ({})", dir.display()),
            note: None,
        },
        _ => {
            let mut errs = Vec::new();
            if let Err(e) = &pty_ok {
                errs.push(format!("pty: {e}"));
            }
            if let Err(e) = &sock_ok {
                errs.push(format!("socket_dir: {e}"));
            }
            CapabilityProfile {
                name: "core",
                status: CapabilityStatus::NeedsConfig,
                reason: errs.join("; "),
                note: None,
            }
        }
    };

    let cfg_loaded = xdg
        .config_file()
        .map(|p| Config::load_from(&p))
        .transpose();
    let observability = match cfg_loaded {
        Ok(Some((cfg, _))) if core.status == CapabilityStatus::Operational => {
            let target = cfg
                .telemetry
                .obi_service
                .as_deref()
                .unwrap_or("unset");
            CapabilityProfile {
                name: "observability",
                status: CapabilityStatus::Operational,
                reason: format!("OTLP/JSON ingestion built-in; obi_service={target}; external OBI producer NOT_RUN unless deployed"),
                note: Some("OBI/eBPF is strictly read-only external-producer consumption: Begira never installs kernel probes or elevates privileges.".to_string()),
            }
        }
        Ok(_) => CapabilityProfile {
            name: "observability",
            status: CapabilityStatus::NeedsConfig,
            reason: "core session readiness required before ingesting traces".to_string(),
            note: Some("OBI/eBPF is strictly read-only external-producer consumption: Begira never installs kernel probes or elevates privileges.".to_string()),
        },
        Err(err) => CapabilityProfile {
            name: "observability",
            status: CapabilityStatus::NeedsConfig,
            reason: format!("invalid config.toml: {err}"),
            note: Some("OBI/eBPF is strictly read-only external-producer consumption: Begira never installs kernel probes or elevates privileges.".to_string()),
        },
    };

    let wl = wayland::probe_portal();
    let desktop = if wl.coverage == "present" && wl.pipewire_socket_present {
        CapabilityProfile {
            name: "desktop",
            status: CapabilityStatus::ExperimentalPartial,
            reason: "Wayland portal and PipeWire socket present; live capture still requires explicit human gesture".to_string(),
            note: Some(wl.note.to_string()),
        }
    } else if wl.coverage == "present" {
        CapabilityProfile {
            name: "desktop",
            status: CapabilityStatus::NeedsConfig,
            reason: "Wayland portal present but PipeWire socket absent".to_string(),
            note: Some(wl.note.to_string()),
        }
    } else {
        CapabilityProfile {
            name: "desktop",
            status: CapabilityStatus::AbsentNotRun,
            reason: format!(
                "portal absent ({})",
                wl.absent_reason.as_deref().unwrap_or("unavailable")
            ),
            note: Some(wl.note.to_string()),
        }
    };

    let browser = if manifests.iter().any(|m| m.state == "valid") {
        let valid: Vec<&str> = manifests
            .iter()
            .filter(|m| m.state == "valid")
            .map(|m| m.browser)
            .collect();
        CapabilityProfile {
            name: "browser",
            status: CapabilityStatus::Operational,
            reason: format!(
                "Native Messaging host manifest valid for {} (contract v{})",
                valid.join(","),
                tabhost::HOST_CONTRACT_VERSION
            ),
            note: None,
        }
    } else if manifests
        .iter()
        .any(|m| matches!(m.state, "placeholder_origin" | "invalid" | "dangling_symlink"))
    {
        CapabilityProfile {
            name: "browser",
            status: CapabilityStatus::NeedsConfig,
            reason: "browser manifest present but needs valid executable path and real extension ID".to_string(),
            note: None,
        }
    } else {
        CapabilityProfile {
            name: "browser",
            status: CapabilityStatus::AbsentNotRun,
            reason: "no Native Messaging host manifests installed".to_string(),
            note: None,
        }
    };

    let wasm_on = cfg!(feature = "wasm-analyzer");
    let jev_on = cfg!(feature = "jev-real");
    let jev_configured = xdg
        .config_file()
        .and_then(|p| Config::load_from(&p).ok())
        .map(|(c, _)| c.jev.endpoint.is_some())
        .unwrap_or(false);
    let cognitive = if wasm_on && (jev_on && jev_configured) {
        CapabilityProfile {
            name: "cognitive",
            status: CapabilityStatus::ExperimentalPartial,
            reason: format!(
                "wasm-analyzer=true, jev-real=true (endpoint configured), harnesses={}",
                format_list_or_none(harnesses)
            ),
            note: None,
        }
    } else if wasm_on || jev_configured || !harnesses.is_empty() {
        CapabilityProfile {
            name: "cognitive",
            status: CapabilityStatus::NeedsConfig,
            reason: format!(
                "wasm-analyzer={wasm_on}, jev-real={jev_on}, jev_endpoint_set={jev_configured}, harnesses={}",
                format_list_or_none(harnesses)
            ),
            note: None,
        }
    } else {
        CapabilityProfile {
            name: "cognitive",
            status: CapabilityStatus::AbsentNotRun,
            reason: format!(
                "wasm-analyzer={wasm_on}, jev-real={jev_on}, no agent harnesses detected on PATH"
            ),
            note: None,
        }
    };

    let adapters = perception::probe_adapters();
    let real_adapters: Vec<&str> = adapters
        .iter()
        .filter(|a| a.real_present)
        .map(|a| a.adapter.label())
        .collect();
    let missing_adapters: Vec<&str> = adapters
        .iter()
        .filter(|a| matches!(a.mode, AdapterMode::DoubleOnlyNotRun))
        .map(|a| a.adapter.label())
        .collect();
    let perception = if !adapters.is_empty() && missing_adapters.is_empty() {
        CapabilityProfile {
            name: "perception",
            status: CapabilityStatus::Operational,
            reason: format!("real adapters available: {}", real_adapters.join(",")),
            note: None,
        }
    } else if !real_adapters.is_empty() {
        CapabilityProfile {
            name: "perception",
            status: CapabilityStatus::ExperimentalPartial,
            reason: format!(
                "present=[{}] not_run=[{}]",
                real_adapters.join(","),
                missing_adapters.join(",")
            ),
            note: None,
        }
    } else {
        CapabilityProfile {
            name: "perception",
            status: CapabilityStatus::AbsentNotRun,
            reason: "no real perception models detected (double-only fixtures; real inference NOT_RUN)".to_string(),
            note: None,
        }
    };

    let pred = predict::probe_baseline();
    let drift_ok = matches!(pred.drift_outcome, ForecastOutcome::Abstained { .. });
    let stale_ok = matches!(pred.stale_outcome, ForecastOutcome::DiscardedStale);
    let predictive = if pred.stationary_prediction.is_some() && drift_ok && stale_ok {
        CapabilityProfile {
            name: "predictive",
            status: CapabilityStatus::ExperimentalPartial,
            reason: "EWMA/CUSUM baseline operational on synthetic harness; learned/JEPA models NOT_RUN".to_string(),
            note: None,
        }
    } else {
        CapabilityProfile {
            name: "predictive",
            status: CapabilityStatus::NeedsConfig,
            reason: "EWMA/CUSUM baseline probe did not produce expected outcomes".to_string(),
            note: None,
        }
    };

    let engines = voice::probe_engines();
    let ext_real: Vec<&str> = engines
        .iter()
        .filter(|e| e.component != "vad" && e.state == EngineState::Real)
        .map(|e| e.id)
        .collect();
    let ext_missing: Vec<&str> = engines
        .iter()
        .filter(|e| e.component != "vad" && e.state == EngineState::DoubleOnlyNotRun)
        .map(|e| e.id)
        .collect();
    let has_asr = engines
        .iter()
        .any(|e| e.component == "asr" && e.state == EngineState::Real);
    let has_tts = engines
        .iter()
        .any(|e| e.component == "tts" && e.state == EngineState::Real);
    let voice = if has_asr && has_tts {
        CapabilityProfile {
            name: "voice",
            status: CapabilityStatus::Operational,
            reason: format!("in-process VAD + local engines present: {}", ext_real.join(",")),
            note: None,
        }
    } else if !ext_real.is_empty() {
        CapabilityProfile {
            name: "voice",
            status: CapabilityStatus::ExperimentalPartial,
            reason: format!(
                "in-process VAD + present=[{}] not_run=[{}]",
                ext_real.join(","),
                ext_missing.join(",")
            ),
            note: None,
        }
    } else {
        CapabilityProfile {
            name: "voice",
            status: CapabilityStatus::AbsentNotRun,
            reason: "in-process VAD available; external ASR/TTS engines NOT_RUN (whisper, piper, espeak-ng absent)".to_string(),
            note: None,
        }
    };

    vec![
        core,
        observability,
        desktop,
        browser,
        cognitive,
        perception,
        predictive,
        voice,
    ]
}

// ── Probes & filesystem helpers ──────────────────────────────────────────────

fn collect_host_summary() -> HostSummary {
    let session_type = std::env::var("XDG_SESSION_TYPE")
        .ok()
        .filter(|s| !s.trim().is_empty());
    HostSummary {
        os: std::env::consts::OS,
        arch: std::env::consts::ARCH,
        session_type,
        gpu: detect_gpu(),
    }
}

fn detect_gpu() -> GpuSummary {
    let mut summary = GpuSummary::default();

    // Read-only /sys/class/drm enumeration (never fails).
    if let Ok(entries) = fs::read_dir("/sys/class/drm") {
        let mut cards = Vec::new();
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !name.starts_with("card") || name.contains('-') {
                continue;
            }
            let dev = entry.path().join("device");
            let vendor = fs::read_to_string(dev.join("vendor"))
                .ok()
                .map(|s| s.trim().to_string());
            let device = fs::read_to_string(dev.join("device"))
                .ok()
                .map(|s| s.trim().to_string());
            let label = match (vendor, device) {
                (Some(v), Some(d)) => format!("{name} (vendor={v}, device={d})"),
                _ => name,
            };
            cards.push(label);
        }
        cards.sort();
        summary.drm_cards = cards;
    }

    if find_on_path("nvidia-smi").is_some() {
        summary.runtimes.push("nvidia-smi".to_string());
        summary.nvidia_smi = run_probe_cmd(
            "nvidia-smi",
            &["--query-gpu=name,memory.total", "--format=csv,noheader"],
            PROBE_TIMEOUT_MS,
        )
        .and_then(|s| s.lines().next().map(|l| l.trim().to_string()))
        .filter(|s| !s.is_empty());
    }

    if find_on_path("rocminfo").is_some() {
        summary.runtimes.push("rocminfo".to_string());
        summary.rocminfo = run_probe_cmd("rocminfo", &[], PROBE_TIMEOUT_MS)
            .and_then(|s| {
                s.lines()
                    .find(|l| l.contains("Marketing Name:"))
                    .map(|l| l.trim().to_string())
            })
            .or_else(|| Some("present".to_string()));
    }

    if find_on_path("vulkaninfo").is_some() {
        summary.runtimes.push("vulkaninfo".to_string());
        summary.vulkaninfo = run_probe_cmd("vulkaninfo", &["--summary"], PROBE_TIMEOUT_MS)
            .and_then(|s| {
                s.lines()
                    .find(|l| l.contains("deviceName"))
                    .map(|l| l.trim().to_string())
            })
            .or_else(|| Some("present".to_string()));
    }

    summary
}

fn detect_harnesses() -> Vec<String> {
    KNOWN_HARNESSES
        .iter()
        .filter(|name| find_on_path(name).is_some())
        .map(|s| (*s).to_string())
        .collect()
}

fn find_on_path(program: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        if dir.as_os_str().is_empty() {
            continue;
        }
        let candidate = dir.join(program);
        if is_executable(&candidate) {
            return Some(candidate);
        }
    }
    None
}

fn is_executable(path: &Path) -> bool {
    fs::metadata(path)
        .map(|m| m.is_file() && (m.permissions().mode() & 0o111 != 0))
        .unwrap_or(false)
}

fn file_mode(path: &Path) -> Option<u32> {
    fs::metadata(path)
        .ok()
        .map(|m| m.permissions().mode() & 0o777)
}

fn check_dir_perm(checks: &mut Vec<DoctorCheck>, id: &str, dir: &Path, require_0700: bool) {
    match fs::symlink_metadata(dir) {
        Ok(meta) if meta.file_type().is_symlink() => {
            checks.push(DoctorCheck::warn(
                id,
                "xdg",
                format!("{} is a symlink", dir.display()),
                format!("replace '{}' with a real directory owned by you", dir.display()),
            ));
        }
        Ok(meta) if meta.is_dir() => {
            let mode = meta.permissions().mode() & 0o777;
            if require_0700 && (mode & 0o077 != 0) {
                checks.push(DoctorCheck::warn(
                    id,
                    "xdg",
                    format!("{} has mode {mode:04o} (expected 0700)", dir.display()),
                    format!("chmod 0700 '{}'", dir.display()),
                ));
            } else {
                checks.push(DoctorCheck::ok(
                    id,
                    "xdg",
                    format!("{} (mode {mode:04o})", dir.display()),
                ));
            }
        }
        Ok(_) => {
            checks.push(DoctorCheck::err(
                id,
                "xdg",
                format!("{} exists but is not a directory", dir.display()),
                format!("move or remove the non-directory at '{}'", dir.display()),
            ));
        }
        Err(_) => {
            checks.push(DoctorCheck::not_run(
                id,
                "xdg",
                format!("{} does not exist yet", dir.display()),
                Some("run 'begira setup' to initialize XDG directories".to_string()),
            ));
        }
    }
}

fn probe_socket_dir(xdg: &XdgDirs) -> Result<PathBuf, String> {
    let name = format!("begira-probe-{}-{}.sock", std::process::id(), unique_stamp());
    let sock = xdg.socket_path_for(&name);
    let parent = sock
        .parent()
        .ok_or_else(|| "socket path has no parent".to_string())?;
    let listener = UnixListener::bind(&sock)
        .map_err(|e| format!("cannot bind {}: {e}", sock.display()))?;
    drop(listener);
    let _ = fs::remove_file(&sock);
    Ok(parent.to_path_buf())
}

fn probe_pty_readiness() -> Result<(), String> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .open("/dev/ptmx")
        .map(|_| ())
        .map_err(|e| format!("cannot open /dev/ptmx: {e}"))
}

fn inspect_browser_manifests(home: &Path) -> Vec<ManifestInspection> {
    browser_targets(home)
        .into_iter()
        .map(|t| inspect_one_manifest(&t))
        .collect()
}

fn inspect_one_manifest(t: &BrowserTarget) -> ManifestInspection {
    let link_meta = match fs::symlink_metadata(&t.manifest_path) {
        Ok(m) => m,
        Err(_) => {
            return ManifestInspection {
                browser: t.browser,
                path: t.manifest_path.clone(),
                state: "missing",
                host_path: None,
                host_executable: false,
                origins: Vec::new(),
                remediation: None,
            };
        }
    };
    if link_meta.file_type().is_symlink() && !t.manifest_path.exists() {
        return ManifestInspection {
            browser: t.browser,
            path: t.manifest_path.clone(),
            state: "dangling_symlink",
            host_path: None,
            host_executable: false,
            origins: Vec::new(),
            remediation: Some(format!(
                "remove dangling symlink '{}' or run 'begira uninstall && begira setup --capability browser'",
                t.manifest_path.display()
            )),
        };
    }
    let raw = match fs::read_to_string(&t.manifest_path) {
        Ok(s) => s,
        Err(err) => {
            return ManifestInspection {
                browser: t.browser,
                path: t.manifest_path.clone(),
                state: "invalid",
                host_path: None,
                host_executable: false,
                origins: Vec::new(),
                remediation: Some(format!("unreadable manifest ({err}); re-run 'begira setup --capability browser'")),
            };
        }
    };
    let Ok(parsed) = parse_json(&raw) else {
        return ManifestInspection {
            browser: t.browser,
            path: t.manifest_path.clone(),
            state: "invalid",
            host_path: None,
            host_executable: false,
            origins: Vec::new(),
            remediation: Some("invalid JSON; re-run 'begira setup --capability browser'".to_string()),
        };
    };
    let Some(obj) = parsed.as_object() else {
        return ManifestInspection {
            browser: t.browser,
            path: t.manifest_path.clone(),
            state: "invalid",
            host_path: None,
            host_executable: false,
            origins: Vec::new(),
            remediation: Some("manifest root must be a JSON object".to_string()),
        };
    };

    let name_ok = obj_get_str(obj, "name") == Some(NATIVE_HOST_NAME);
    let type_ok = obj_get_str(obj, "type") == Some("stdio");
    let host_path = obj_get_str(obj, "path").map(|s| s.to_string());
    let host_executable = host_path
        .as_deref()
        .map(|p| Path::new(p).is_absolute() && is_executable(Path::new(p)))
        .unwrap_or(false);
    let origins = match obj_get(obj, "allowed_origins") {
        Some(Json::Arr(items)) => items
            .iter()
            .filter_map(|v| match v {
                Json::Str(s) => Some(s.clone()),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    };

    if !name_ok || !type_ok || host_path.is_none() || origins.is_empty() {
        return ManifestInspection {
            browser: t.browser,
            path: t.manifest_path.clone(),
            state: "invalid",
            host_path,
            host_executable,
            origins,
            remediation: Some(
                "manifest must define name=com.begira.tab, type=stdio, path, and allowed_origins"
                    .to_string(),
            ),
        };
    }

    if !host_executable {
        return ManifestInspection {
            browser: t.browser,
            path: t.manifest_path.clone(),
            state: "invalid",
            host_path,
            host_executable: false,
            origins,
            remediation: Some(
                "manifest 'path' is missing or not executable; re-run 'begira setup --capability browser'"
                    .to_string(),
            ),
        };
    }

    let has_placeholder = origins
        .iter()
        .any(|o| o.contains(PLACEHOLDER_EXTENSION_ID));
    let has_real_origin = origins.iter().any(|o| {
        o.starts_with("chrome-extension://")
            && o.ends_with('/')
            && !o.contains(PLACEHOLDER_EXTENSION_ID)
            && o.len() > "chrome-extension:///".len()
    });

    if has_placeholder || !has_real_origin {
        return ManifestInspection {
            browser: t.browser,
            path: t.manifest_path.clone(),
            state: "placeholder_origin",
            host_path,
            host_executable: true,
            origins,
            remediation: Some(
                "replace placeholder origin via 'begira setup --capability browser --extension-id <ID>'"
                    .to_string(),
            ),
        };
    }

    ManifestInspection {
        browser: t.browser,
        path: t.manifest_path.clone(),
        state: "valid",
        host_path,
        host_executable: true,
        origins,
        remediation: None,
    }
}

fn find_install_host_script(exe: &Path) -> Option<PathBuf> {
    let mut cur = exe.parent();
    for _ in 0..4 {
        let dir = cur?;
        let candidate = dir.join("extension/install-host.sh");
        if candidate.is_file() {
            return Some(candidate);
        }
        cur = dir.parent();
    }
    None
}

fn render_native_host_manifest(bin_path: &Path, extension_id: Option<&str>) -> String {
    let id = extension_id.unwrap_or(PLACEHOLDER_EXTENSION_ID);
    let origin = format!("chrome-extension://{id}/");
    format!(
        "{{\n  \"name\": {},\n  \"description\": \"Begira: read-only sharing for the chosen tab (Native Messaging).\",\n  \"path\": {},\n  \"type\": \"stdio\",\n  \"allowed_origins\": [{}]\n}}\n",
        json_string(NATIVE_HOST_NAME),
        json_string(&bin_path.to_string_lossy()),
        json_string(&origin),
    )
}

fn install_browser_manifests(
    home: &Path,
    exe: &Path,
    extension_id: Option<&str>,
    dry_run: bool,
) -> Result<(Vec<String>, bool), String> {
    let targets: Vec<BrowserTarget> = browser_targets(home)
        .into_iter()
        .filter(|t| t.browser == "chrome" || t.config_dir.is_dir())
        .collect();
    let planned_paths: Vec<String> = targets
        .iter()
        .map(|t| t.manifest_path.to_string_lossy().into_owned())
        .collect();

    if let Some(script) = find_install_host_script(exe) {
        let mut cmd = Command::new("bash");
        cmd.arg(&script).arg("--bin").arg(exe);
        if let Some(id) = extension_id {
            cmd.arg("--extension-id").arg(id);
        }
        if dry_run {
            cmd.arg("--dry-run");
        }
        let out = cmd
            .output()
            .map_err(|e| format!("failed to run {}: {e}", script.display()))?;
        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr);
            return Err(format!("install-host.sh failed: {}", err.trim()));
        }
        return Ok((planned_paths, true));
    }

    let manifest_json = render_native_host_manifest(exe, extension_id);
    if !dry_run {
        for t in &targets {
            if let Some(parent) = t.manifest_path.parent() {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("failed to create {}: {e}", parent.display()))?;
            }
            if let Ok(meta) = fs::symlink_metadata(&t.manifest_path) {
                if meta.file_type().is_symlink() {
                    return Err(format!(
                        "refusing to overwrite symlink manifest: {}",
                        t.manifest_path.display()
                    ));
                }
            }
            write_atomic_file(&t.manifest_path, manifest_json.as_bytes(), 0o644)
                .map_err(|e| format!("failed to write {}: {e}", t.manifest_path.display()))?;
        }
    }
    Ok((planned_paths, false))
}

fn mcp_client_instructions(
    client: &str,
    exe: &str,
) -> (String, Option<(&'static str, Vec<String>)>) {
    match client {
        "codex" => {
            let snippet = format!("codex mcp add begira -- {exe} mcp --socket <SOCK>");
            let args = vec![
                "mcp".to_string(),
                "add".to_string(),
                "begira".to_string(),
                "--".to_string(),
                exe.to_string(),
                "mcp".to_string(),
                "--socket".to_string(),
                "<SOCK>".to_string(),
            ];
            (snippet, Some(("codex", args)))
        }
        "claude" => {
            let snippet = format!("claude mcp add begira -- {exe} mcp --socket <SOCK>");
            let args = vec![
                "mcp".to_string(),
                "add".to_string(),
                "begira".to_string(),
                "--".to_string(),
                exe.to_string(),
                "mcp".to_string(),
                "--socket".to_string(),
                "<SOCK>".to_string(),
            ];
            (snippet, Some(("claude", args)))
        }
        _ => {
            let snippet = format!(
                "{{\"mcp\":{{\"begira\":{{\"type\":\"local\",\"command\":[{},\"mcp\",\"--socket\",\"<SOCK>\"]}}}}}}",
                jsonwire::json_string(exe)
            );
            (snippet, None)
        }
    }
}

fn is_valid_extension_id(id: &str) -> bool {
    (8..=64).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

// ── Offline update helpers ───────────────────────────────────────────────────

fn is_valid_sha256_hex(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn remove_dir_if_real(
    label: &str,
    dir: &Path,
    should_remove: bool,
    dry_run: bool,
    removed: &mut Vec<String>,
    preserved: &mut Vec<String>,
    warnings: &mut Vec<String>,
    exit_code: &mut i32,
) {
    let meta = match fs::symlink_metadata(dir) {
        Ok(m) => m,
        Err(_) => return,
    };
    if !should_remove {
        preserved.push(format!("{label}: {}", dir.display()));
        return;
    }
    if meta.file_type().is_symlink() {
        warnings.push(format!(
            "refusing to purge symlink {label}: {}",
            dir.display()
        ));
        preserved.push(format!("{label} (symlink): {}", dir.display()));
        *exit_code = 1;
        return;
    }
    if !meta.is_dir() {
        warnings.push(format!(
            "refusing to purge non-directory {label}: {}",
            dir.display()
        ));
        preserved.push(format!("{label}: {}", dir.display()));
        *exit_code = 1;
        return;
    }
    if dry_run {
        removed.push(format!("would_remove {label}: {}", dir.display()));
    } else {
        match fs::remove_dir_all(dir) {
            Ok(()) => removed.push(format!("{label}: {}", dir.display())),
            Err(err) => {
                warnings.push(format!(
                    "failed to remove {label} {}: {err}",
                    dir.display()
                ));
                *exit_code = 1;
            }
        }
    }
}

fn write_atomic_file(path: &Path, content: &[u8], mode: u32) -> io::Result<()> {
    use std::io::Write;
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let tmp = parent.join(format!(".tmp.{}.{}", NATIVE_HOST_NAME, unique_stamp()));
    let res = (|| -> io::Result<()> {
        let mut f = OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        f.write_all(content)?;
        f.sync_all()?;
        fs::set_permissions(&tmp, fs::Permissions::from_mode(mode))?;
        drop(f);
        fs::rename(&tmp, path)?;
        Ok(())
    })();
    if res.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    res
}

fn validate_tar_listing(listing: &str) -> Result<(), String> {
    let mut saw_entry = false;
    for raw_line in listing.lines() {
        let line = raw_line.trim_end();
        if line.is_empty() {
            continue;
        }
        saw_entry = true;
        let entry_type = line.as_bytes()[0];
        if !matches!(entry_type, b'-' | b'd') {
            return Err(format!(
                "archive contains disallowed entry type '{}': {line}",
                entry_type as char
            ));
        }
        let path = extract_tar_verbose_path(line)
            .ok_or_else(|| format!("could not parse archive entry line: {line}"))?;
        if path.is_empty() || path.starts_with('/') || path.contains('\0') {
            return Err(format!("archive contains unsafe path: {path}"));
        }
        if path.contains(" -> ") {
            return Err(format!("archive contains link entry: {path}"));
        }
        for comp in Path::new(path).components() {
            if matches!(
                comp,
                std::path::Component::ParentDir
                    | std::path::Component::RootDir
                    | std::path::Component::Prefix(_)
            ) {
                return Err(format!("archive contains traversal path: {path}"));
            }
        }
    }
    if !saw_entry {
        return Err("archive is empty".to_string());
    }
    Ok(())
}

fn extract_tar_verbose_path(line: &str) -> Option<&str> {
    // Standard `tar -tvf` columns: perms owner/group size date time path
    let mut in_ws = false;
    let mut col = 0usize;
    for (idx, ch) in line.char_indices() {
        if ch.is_whitespace() {
            in_ws = true;
        } else if in_ws || idx == 0 {
            if col == 5 {
                return Some(&line[idx..]);
            }
            col += 1;
            in_ws = false;
        }
    }
    None
}

fn extract_archive(archive: &Path, dest: &Path) -> Result<(), String> {
    let list_out = Command::new("tar")
        .env("LC_ALL", "C")
        .arg("-tvf")
        .arg(archive)
        .output()
        .map_err(|e| format!("failed to list archive with tar: {e}"))?;
    if !list_out.status.success() {
        let stderr = String::from_utf8_lossy(&list_out.stderr);
        return Err(format!("tar listing failed: {}", stderr.trim()));
    }
    let listing = String::from_utf8_lossy(&list_out.stdout);
    validate_tar_listing(&listing)?;

    let out = Command::new("tar")
        .arg("--no-same-owner")
        .arg("--no-same-permissions")
        .arg("-xf")
        .arg(archive)
        .arg("-C")
        .arg(dest)
        .output()
        .map_err(|e| format!("failed to run tar: {e}"))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(format!("tar extraction failed: {}", stderr.trim()));
    }
    Ok(())
}

fn find_staged_binary(root: &Path) -> Option<PathBuf> {
    let canonical_root = fs::canonicalize(root).ok()?;
    find_staged_binary_rec(&canonical_root, &canonical_root, 0)
}

fn find_staged_binary_rec(root: &Path, dir: &Path, depth: usize) -> Option<PathBuf> {
    if depth > MAX_STAGE_WALK_DEPTH {
        return None;
    }
    let entries = fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        let meta = match fs::symlink_metadata(&path) {
            Ok(m) => m,
            Err(_) => continue,
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_file() && entry.file_name() == "begira" {
            let canon = fs::canonicalize(&path).ok()?;
            if canon.starts_with(root) {
                return Some(canon);
            }
        }
        if meta.is_dir() {
            if let Some(found) = find_staged_binary_rec(root, &path, depth + 1) {
                return Some(found);
            }
        }
    }
    None
}

fn copy_and_sync(src: &Path, dst: &Path, mode: u32) -> io::Result<()> {
    let mut reader = File::open(src)?;
    let mut writer = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(dst)?;
    io::copy(&mut reader, &mut writer)?;
    writer.sync_all()?;
    fs::set_permissions(dst, fs::Permissions::from_mode(mode))?;
    Ok(())
}

fn rollback_from_backup(backup: Option<&Path>, target: &Path, mode: u32) -> bool {
    let Some(bak) = backup else {
        return false;
    };
    if !bak.exists() {
        return false;
    }
    let parent = target.parent().unwrap_or_else(|| Path::new("."));
    let tmp = parent.join(format!(".begira.rollback.tmp.{}", unique_stamp()));
    if copy_and_sync(bak, &tmp, mode).is_err() {
        let _ = fs::remove_file(&tmp);
        return false;
    }
    if fs::rename(&tmp, target).is_err() {
        let _ = fs::remove_file(&tmp);
        return false;
    }
    true
}

fn emit_update_error(
    json: bool,
    code: &str,
    message: &str,
    target: &Path,
    rolled_back: bool,
    backup: Option<&Path>,
) -> i32 {
    if json {
        println!(
            "{{\"status\":\"error\",\"error\":{},\"message\":{},\"target_bin\":{},\"rolled_back\":{},\"backup_path\":{}}}",
            json_string(code),
            json_string(message),
            json_string(&target.to_string_lossy()),
            rolled_back,
            opt_json_str(backup.map(|p| p.to_string_lossy()).as_deref()),
        );
    } else {
        eprintln!(
            "begira update: {code}: {message}{}",
            if rolled_back { " (rolled back to previous binary)" } else { "" }
        );
    }
    1
}

// ── Short-timeout subprocess probe ───────────────────────────────────────────

fn run_probe_cmd(program: &str, args: &[&str], timeout_ms: u64) -> Option<String> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut stdout = child.stdout.take()?;
    let reader = thread::spawn(move || {
        let mut buf = Vec::new();
        let mut chunk = [0u8; 4096];
        loop {
            match stdout.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => {
                    let keep = MAX_PROBE_OUTPUT_BYTES.saturating_sub(buf.len());
                    if keep > 0 {
                        buf.extend_from_slice(&chunk[..n.min(keep)]);
                    }
                    if buf.len() >= MAX_PROBE_OUTPUT_BYTES {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
        buf
    });

    let deadline = Instant::now() + Duration::from_millis(timeout_ms);
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break Some(st),
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(15)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };
    let bytes = reader.join().ok()?;
    let st = status?;
    if !st.success() {
        return None;
    }
    String::from_utf8(bytes).ok()
}

// ── Pure-Rust SHA-256 (FIPS 180-4, zero dependencies) ────────────────────────

const SHA256_K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

struct Sha256 {
    state: [u32; 8],
    buf: [u8; 64],
    buf_len: usize,
    total_len: u64,
}

impl Sha256 {
    fn new() -> Self {
        Self {
            state: [
                0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a,
                0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
            ],
            buf: [0u8; 64],
            buf_len: 0,
            total_len: 0,
        }
    }

    fn update(&mut self, mut data: &[u8]) {
        self.total_len = self.total_len.wrapping_add(data.len() as u64);
        if self.buf_len > 0 {
            let take = (64 - self.buf_len).min(data.len());
            self.buf[self.buf_len..self.buf_len + take].copy_from_slice(&data[..take]);
            self.buf_len += take;
            data = &data[take..];
            if self.buf_len == 64 {
                let block = self.buf;
                self.compress(&block);
                self.buf_len = 0;
            }
        }
        while data.len() >= 64 {
            let block: [u8; 64] = data[..64].try_into().expect("slice len 64");
            self.compress(&block);
            data = &data[64..];
        }
        if !data.is_empty() {
            self.buf[..data.len()].copy_from_slice(data);
            self.buf_len = data.len();
        }
    }

    fn finalize(mut self) -> [u8; 32] {
        let bit_len = self.total_len.wrapping_mul(8);
        self.buf[self.buf_len] = 0x80;
        self.buf_len += 1;
        if self.buf_len > 56 {
            self.buf[self.buf_len..].fill(0);
            let block = self.buf;
            self.compress(&block);
            self.buf_len = 0;
        }
        self.buf[self.buf_len..56].fill(0);
        self.buf[56..64].copy_from_slice(&bit_len.to_be_bytes());
        let block = self.buf;
        self.compress(&block);

        let mut out = [0u8; 32];
        for (i, word) in self.state.iter().enumerate() {
            out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
        }
        out
    }

    fn compress(&mut self, block: &[u8; 64]) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                block[i * 4],
                block[i * 4 + 1],
                block[i * 4 + 2],
                block[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = self.state;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(SHA256_K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);

            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        let vars = [a, b, c, d, e, f, g, h];
        for (dst, v) in self.state.iter_mut().zip(vars) {
            *dst = dst.wrapping_add(v);
        }
    }
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    to_hex(&h.finalize())
}

pub fn sha256_file(path: &Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = [0u8; 65536];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(to_hex(&h.finalize()))
}

fn to_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

// ── Small formatting helpers ─────────────────────────────────────────────────

fn env_home() -> Option<PathBuf> {
    let val = std::env::var_os("HOME")?;
    if val.is_empty() {
        return None;
    }
    let p = PathBuf::from(val);
    p.is_absolute().then_some(p)
}

fn unique_stamp() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("{}-{nanos}", std::process::id())
}

fn opt_json_str(value: Option<&str>) -> String {
    match value {
        Some(s) => json_string(s),
        None => "null".to_string(),
    }
}

fn format_list_or_none(items: &[String]) -> String {
    if items.is_empty() {
        "none".to_string()
    } else {
        items.join(",")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("begira-manage-{tag}-{}", unique_stamp()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn sha256_matches_nist_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
        let dir = temp_dir("sha256");
        let f = dir.join("sample.bin");
        let data = vec![b'x'; 70_000];
        fs::write(&f, &data).unwrap();
        assert_eq!(sha256_file(&f).unwrap(), sha256_hex(&data));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn install_source_heuristics_classify_managed_and_user_paths() {
        let home = Path::new("/home/alice");
        assert_eq!(
            detect_install_source(Path::new("/home/linuxbrew/.linuxbrew/bin/begira"), Some(home)),
            InstallSource::Homebrew
        );
        assert_eq!(
            detect_install_source(Path::new("/home/alice/.linuxbrew/bin/begira"), Some(home)),
            InstallSource::Homebrew
        );
        assert_eq!(
            detect_install_source(Path::new("/opt/homebrew/bin/begira"), Some(home)),
            InstallSource::Homebrew
        );
        assert_eq!(
            detect_install_source(Path::new("/usr/bin/begira"), Some(home)),
            InstallSource::SystemManaged
        );
        assert_eq!(
            detect_install_source(Path::new("/home/alice/.local/bin/begira"), Some(home)),
            InstallSource::User
        );
        assert_eq!(
            detect_install_source(Path::new("/work/repo/target/release/begira"), Some(home)),
            InstallSource::CargoDev
        );
        assert!(InstallSource::Homebrew.is_managed());
        assert!(InstallSource::SystemManaged.is_managed());
        assert!(!InstallSource::User.is_managed());
    }

    #[test]
    fn manifest_inspection_detects_valid_placeholder_invalid_and_dangling() {
        let home = temp_dir("manifests");
        let chrome_dir = home.join(".config/google-chrome/NativeMessagingHosts");
        let chromium_dir = home.join(".config/chromium/NativeMessagingHosts");
        let brave_dir = home.join(".config/BraveSoftware/Brave-Browser/NativeMessagingHosts");
        let edge_dir = home.join(".config/microsoft-edge/NativeMessagingHosts");
        for d in [&chrome_dir, &chromium_dir, &brave_dir, &edge_dir] {
            fs::create_dir_all(d).unwrap();
        }
        let fake_bin = home.join("begira");
        fs::write(&fake_bin, "#!/bin/sh\necho begira 0.1.0\n").unwrap();
        fs::set_permissions(&fake_bin, fs::Permissions::from_mode(0o755)).unwrap();

        fs::write(
            chrome_dir.join(NATIVE_HOST_MANIFEST),
            render_native_host_manifest(&fake_bin, Some("abcdefghijklmnopabcdefghijklmnop")),
        )
        .unwrap();
        fs::write(
            chromium_dir.join(NATIVE_HOST_MANIFEST),
            render_native_host_manifest(&fake_bin, None),
        )
        .unwrap();
        fs::write(brave_dir.join(NATIVE_HOST_MANIFEST), "{not json").unwrap();
        std::os::unix::fs::symlink(
            home.join("missing.json"),
            edge_dir.join(NATIVE_HOST_MANIFEST),
        )
        .unwrap();

        let results = inspect_browser_manifests(&home);
        assert_eq!(results[0].state, "valid");
        assert_eq!(results[1].state, "placeholder_origin");
        assert_eq!(results[2].state, "invalid");
        assert_eq!(results[3].state, "dangling_symlink");

        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn extension_id_validation_rejects_injection_and_short_ids() {
        assert!(is_valid_extension_id("abcdefghijklmnopabcdefghijklmnop"));
        assert!(!is_valid_extension_id("short"));
        assert!(!is_valid_extension_id("../bad-path-1234"));
        assert!(!is_valid_extension_id("bad\"quote-123456"));
    }

    #[test]
    fn capability_list_covers_all_eight_profiles() {
        assert_eq!(CAPABILITY_NAMES.len(), 8);
        assert_eq!(
            CAPABILITY_NAMES,
            &[
                "core",
                "observability",
                "desktop",
                "browser",
                "cognitive",
                "perception",
                "predictive",
                "voice",
            ]
        );
    }

    #[test]
    fn mcp_instructions_reference_per_session_socket() {
        let (codex, codex_cmd) = mcp_client_instructions("codex", "/usr/local/bin/begira");
        assert!(codex.contains("--socket <SOCK>"));
        assert!(codex_cmd.is_some());

        let (claude, claude_cmd) = mcp_client_instructions("claude", "/usr/local/bin/begira");
        assert!(claude.contains("--socket <SOCK>"));
        assert!(claude_cmd.is_some());

        let (opencode, oc_cmd) = mcp_client_instructions("opencode", "/usr/local/bin/begira");
        assert!(opencode.contains("--socket"));
        assert!(oc_cmd.is_none());
    }

    #[test]
    fn tar_listing_validation_rejects_traversal_absolute_and_links() {
        assert!(validate_tar_listing(
            "-rwxr-xr-x root/root 123 2026-12-19 20:30 begira\n"
        )
        .is_ok());
        assert!(validate_tar_listing(
            "drwxr-xr-x root/root 0 2026-12-19 20:30 pkg/\n\
             -rwxr-xr-x root/root 123 2026-12-19 20:30 pkg/begira\n"
        )
        .is_ok());
        assert!(validate_tar_listing(
            "-rwxr-xr-x root/root 123 2026-12-19 20:30 ../escape/begira\n"
        )
        .is_err());
        assert!(validate_tar_listing(
            "-rwxr-xr-x root/root 123 2026-12-19 20:30 /etc/passwd\n"
        )
        .is_err());
        assert!(validate_tar_listing(
            "lrwxrwxrwx root/root 0 2026-12-19 20:30 begira -> /bin/sh\n"
        )
        .is_err());
        assert!(validate_tar_listing(
            "hrwxr-xr-x root/root 0 2026-12-19 20:30 begira link to other\n"
        )
        .is_err());
        assert!(validate_tar_listing(
            "crw-r--r-- root/root 1,3 2026-12-19 20:30 null\n"
        )
        .is_err());
        assert!(validate_tar_listing("").is_err());
    }
}
