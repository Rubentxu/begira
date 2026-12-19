//! Centralized XDG directory resolution and TOML configuration management (BEG-157).
//!
//! All code in this module is `std`-only so the `--no-default-features` profile
//! remains free of external crates.
//!
//! # XDG Base Directory rules
//!
//! Every `XDG_*` variable and `HOME` is accepted only when set, non-empty, and
//! an absolute path (per the XDG Base Directory Specification). Empty or
//! relative values are ignored and fall back to `$HOME/.<subdir>` (except
//! `XDG_RUNTIME_DIR`, which has no `$HOME` fallback).
//!
//! Resolved layout:
//! - `config_dir()`     → `$XDG_CONFIG_HOME/begira` or `$HOME/.config/begira`
//! - `config_file()`    → `<config_dir>/config.toml`
//! - `data_dir()`       → `$XDG_DATA_HOME/begira` or `$HOME/.local/share/begira`
//!   - `findings_dir()`   → `<data_dir>/findings` (fallback: `<temp_dir>/begira/findings`)
//!   - `models_dir()`     → `<data_dir>/models`
//!   - `extensions_dir()` → `<data_dir>/extensions`
//! - `state_dir()`      → `$XDG_STATE_HOME/begira` or `$HOME/.local/state/begira`
//! - `cache_dir()`      → `$XDG_CACHE_HOME/begira` or `$HOME/.cache/begira`
//! - `runtime_dir()`    → `$XDG_RUNTIME_DIR` (or `None`; `runtime_dir_or_tmp()` falls back to `/tmp`)
//!
//! # `config.toml` schema (`schema_version = 1`)
//!
//! ```toml
//! schema_version = 1
//! default_profile = "light"            # optional ASCII id: [a-z0-9][a-z0-9_-]{0,31}
//! findings_dir = "/abs/path/findings"  # optional absolute path override
//! models_dir = "/abs/path/models"      # optional absolute path override
//!
//! [jev]
//! endpoint = "https://jev.example.invalid"  # optional http:// or https:// URL
//! api_key_ref = "env:BEGIRA_JEV_API_KEY"    # optional env:<VAR> or asv://<path>
//!
//! [remote]
//! token_ref = "asv://begira/remote-token"   # optional env:<VAR> or asv://<path>
//!
//! [telemetry]
//! obi_service = "my-service"                # optional non-empty label (<=128 chars)
//! obi_producer = "my-producer"              # optional non-empty label (<=128 chars)
//! ```
//!
//! Dotted keys (`jev.endpoint`, `jev.api_key_ref`, `remote.token_ref`,
//! `telemetry.obi_service`, `telemetry.obi_producer`) are also accepted at the
//! top level. Unknown sections, unknown keys, duplicate keys, invalid TOML,
//! unsupported `schema_version`, and malformed values fail with typed errors.
//!
//! # Credentials boundary
//!
//! Raw secret keys (`api_key`, `token`, `secret`, `password`, `jev.api_key`,
//! `remote.token`, etc.) are unconditionally rejected during parsing and via
//! `begira config set`. Credential reference keys (`jev.api_key_ref`,
//! `remote.token_ref`) accept only `env:<VAR_NAME>` or `asv://<path>`
//! (Agent Secretless Vault) references — never plaintext secret values.
//! Error messages never echo credential values.
//!
//! # File permissions
//!
//! Creating or writing `config.toml` sets mode `0700` on the `begira` config
//! directory and mode `0600` on the file, using an atomic sibling rename.

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fmt;
use std::fs::{self, DirBuilder, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::jsonwire::json_string;

/// Application subdirectory name under XDG base directories.
pub const APP_DIR_NAME: &str = "begira";
/// Default configuration file name inside [`XdgDirs::config_dir`].
pub const CONFIG_FILE_NAME: &str = "config.toml";
/// Current supported `config.toml` schema version.
pub const SCHEMA_VERSION: u32 = 1;
/// Maximum byte length allowed for a Unix domain socket path (`sun_path` guard).
pub const MAX_SOCKET_PATH_BYTES: usize = 100;
/// Replacement string used when defensively redacting credential-like values.
pub const REDACTED: &str = "<redacted>";

const MAX_TELEMETRY_LABEL_LEN: usize = 128;
const MAX_PROFILE_LEN: usize = 32;
const MAX_ENV_VAR_LEN: usize = 128;
const MAX_ASV_PATH_LEN: usize = 256;
const MAX_CONFIG_FILE_BYTES: u64 = 64 * 1024;

/// Canonical list of all supported configuration keys (in schema order).
pub const KNOWN_KEYS: &[&str] = &[
    "schema_version",
    "default_profile",
    "findings_dir",
    "models_dir",
    "jev.endpoint",
    "jev.api_key_ref",
    "remote.token_ref",
    "telemetry.obi_service",
    "telemetry.obi_producer",
];

/// Resolved XDG base directories for Begira.
///
/// Pure value type: construct via [`XdgDirs::from_env`] for the real process
/// environment or [`XdgDirs::from_lookup`] in deterministic tests.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct XdgDirs {
    config_home: Option<PathBuf>,
    data_home: Option<PathBuf>,
    state_home: Option<PathBuf>,
    cache_home: Option<PathBuf>,
    runtime_dir: Option<PathBuf>,
    home: Option<PathBuf>,
}

impl XdgDirs {
    /// Resolve directories from the current process environment.
    pub fn from_env() -> Self {
        Self::from_lookup(|name| std::env::var_os(name))
    }

    /// Resolve directories using a caller-supplied environment lookup function.
    ///
    /// Per the XDG Base Directory Specification, empty or relative values are
    /// ignored.
    pub fn from_lookup<F>(lookup: F) -> Self
    where
        F: Fn(&str) -> Option<OsString>,
    {
        let abs_dir = |name: &str| -> Option<PathBuf> {
            let val = lookup(name)?;
            if val.is_empty() {
                return None;
            }
            let p = PathBuf::from(val);
            p.is_absolute().then_some(p)
        };
        Self {
            config_home: abs_dir("XDG_CONFIG_HOME"),
            data_home: abs_dir("XDG_DATA_HOME"),
            state_home: abs_dir("XDG_STATE_HOME"),
            cache_home: abs_dir("XDG_CACHE_HOME"),
            runtime_dir: abs_dir("XDG_RUNTIME_DIR"),
            home: abs_dir("HOME"),
        }
    }

    /// `$XDG_CONFIG_HOME/begira` or `$HOME/.config/begira`.
    pub fn config_dir(&self) -> Option<PathBuf> {
        self.config_home
            .clone()
            .or_else(|| self.home.as_ref().map(|h| h.join(".config")))
            .map(|b| b.join(APP_DIR_NAME))
    }

    /// `$XDG_CONFIG_HOME/begira/config.toml` or `$HOME/.config/begira/config.toml`.
    pub fn config_file(&self) -> Option<PathBuf> {
        self.config_dir().map(|d| d.join(CONFIG_FILE_NAME))
    }

    /// `$XDG_DATA_HOME/begira` or `$HOME/.local/share/begira`.
    pub fn data_dir(&self) -> Option<PathBuf> {
        self.data_home
            .clone()
            .or_else(|| self.home.as_ref().map(|h| h.join(".local").join("share")))
            .map(|b| b.join(APP_DIR_NAME))
    }

    /// `<data_dir>/findings`, falling back to `<temp_dir>/begira/findings`.
    pub fn findings_dir(&self) -> PathBuf {
        self.data_dir()
            .map(|d| d.join("findings"))
            .unwrap_or_else(|| std::env::temp_dir().join(APP_DIR_NAME).join("findings"))
    }

    /// `<data_dir>/models`.
    pub fn models_dir(&self) -> Option<PathBuf> {
        self.data_dir().map(|d| d.join("models"))
    }

    /// `<data_dir>/extensions`.
    pub fn extensions_dir(&self) -> Option<PathBuf> {
        self.data_dir().map(|d| d.join("extensions"))
    }

    /// `$XDG_STATE_HOME/begira` or `$HOME/.local/state/begira`.
    pub fn state_dir(&self) -> Option<PathBuf> {
        self.state_home
            .clone()
            .or_else(|| self.home.as_ref().map(|h| h.join(".local").join("state")))
            .map(|b| b.join(APP_DIR_NAME))
    }

    /// `<state_dir>`, falling back to `/tmp/begira`.
    pub fn state_dir_or_tmp(&self) -> PathBuf {
        self.state_dir()
            .unwrap_or_else(|| PathBuf::from("/tmp").join(APP_DIR_NAME))
    }

    /// `$XDG_CACHE_HOME/begira` or `$HOME/.cache/begira`.
    pub fn cache_dir(&self) -> Option<PathBuf> {
        self.cache_home
            .clone()
            .or_else(|| self.home.as_ref().map(|h| h.join(".cache")))
            .map(|b| b.join(APP_DIR_NAME))
    }

    /// `$XDG_RUNTIME_DIR` (no `$HOME` fallback per XDG spec).
    pub fn runtime_dir(&self) -> Option<PathBuf> {
        self.runtime_dir.clone()
    }

    /// `$XDG_RUNTIME_DIR` falling back to `/tmp`.
    pub fn runtime_dir_or_tmp(&self) -> PathBuf {
        self.runtime_dir
            .clone()
            .unwrap_or_else(|| PathBuf::from("/tmp"))
    }

    /// Build a Unix socket path `<runtime_dir_or_tmp>/<name>`, falling back to
    /// `/tmp/<name>` if the candidate exceeds [`MAX_SOCKET_PATH_BYTES`] to keep
    /// `sun_path` safe.
    pub fn socket_path_for(&self, name: &str) -> PathBuf {
        let candidate = self.runtime_dir_or_tmp().join(name);
        if candidate.as_os_str().len() > MAX_SOCKET_PATH_BYTES {
            PathBuf::from(format!("/tmp/{name}"))
        } else {
            candidate
        }
    }

    /// Render all resolved XDG paths as JSON.
    pub fn to_json(&self) -> String {
        let opt_path = |p: Option<PathBuf>| -> String {
            match p {
                Some(path) => json_string(&path.to_string_lossy()),
                None => "null".to_string(),
            }
        };
        format!(
            "{{\"config_dir\":{},\"config_file\":{},\"data_dir\":{},\"findings_dir\":{},\"models_dir\":{},\"extensions_dir\":{},\"state_dir\":{},\"cache_dir\":{},\"runtime_dir\":{}}}",
            opt_path(self.config_dir()),
            opt_path(self.config_file()),
            opt_path(self.data_dir()),
            json_string(&self.findings_dir().to_string_lossy()),
            opt_path(self.models_dir()),
            opt_path(self.extensions_dir()),
            opt_path(self.state_dir()),
            opt_path(self.cache_dir()),
            opt_path(self.runtime_dir()),
        )
    }

    /// Render all resolved XDG paths as `key=value` lines.
    pub fn to_lines(&self) -> String {
        let show = |p: Option<PathBuf>| -> String {
            p.map(|path| path.to_string_lossy().into_owned())
                .unwrap_or_default()
        };
        format!(
            "config_dir={}\nconfig_file={}\ndata_dir={}\nfindings_dir={}\nmodels_dir={}\nextensions_dir={}\nstate_dir={}\ncache_dir={}\nruntime_dir={}\n",
            show(self.config_dir()),
            show(self.config_file()),
            show(self.data_dir()),
            self.findings_dir().to_string_lossy(),
            show(self.models_dir()),
            show(self.extensions_dir()),
            show(self.state_dir()),
            show(self.cache_dir()),
            show(self.runtime_dir()),
        )
    }
}

/// Resolve XDG directories from the current process environment.
pub fn xdg_dirs() -> XdgDirs {
    XdgDirs::from_env()
}

/// Resolved path to `config.toml` (`$XDG_CONFIG_HOME/begira/config.toml` or `$HOME/.config/begira/config.toml`).
pub fn config_path() -> Option<PathBuf> {
    XdgDirs::from_env().config_file()
}

/// Resolved default directory for saved findings (`<data_dir>/findings`).
pub fn findings_dir() -> PathBuf {
    XdgDirs::from_env().findings_dir()
}

/// Resolved default directory for perception model weights (`<data_dir>/models`).
pub fn models_dir() -> Option<PathBuf> {
    XdgDirs::from_env().models_dir()
}

/// Resolved default directory for extensions (`<data_dir>/extensions`).
pub fn extensions_dir() -> Option<PathBuf> {
    XdgDirs::from_env().extensions_dir()
}

/// Resolved default state directory (`$XDG_STATE_HOME/begira` or `$HOME/.local/state/begira`).
pub fn state_dir() -> Option<PathBuf> {
    XdgDirs::from_env().state_dir()
}

/// Resolved default cache directory (`$XDG_CACHE_HOME/begira` or `$HOME/.cache/begira`).
pub fn cache_dir() -> Option<PathBuf> {
    XdgDirs::from_env().cache_dir()
}

/// Resolved runtime directory (`$XDG_RUNTIME_DIR`, or `None` if unset/relative).
pub fn runtime_dir() -> Option<PathBuf> {
    XdgDirs::from_env().runtime_dir()
}

/// Build a safe Unix socket path under `$XDG_RUNTIME_DIR` (or `/tmp` when unset
/// or longer than [`MAX_SOCKET_PATH_BYTES`]).
pub fn socket_path_for(name: &str) -> PathBuf {
    XdgDirs::from_env().socket_path_for(name)
}

/// Reference to an external secret; raw secret values are never stored in `config.toml`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SecretRef {
    /// Environment variable reference: `env:<VAR_NAME>`.
    Env(String),
    /// Agent Secretless Vault reference: `asv://<path>`.
    Asv(String),
}

impl SecretRef {
    /// Parse and validate a secret reference string (`env:<VAR>` or `asv://<path>`).
    pub fn parse(raw: &str) -> Result<Self, &'static str> {
        if let Some(var) = raw.strip_prefix("env:") {
            if is_valid_env_var_name(var) {
                return Ok(Self::Env(var.to_string()));
            }
            return Err("env: reference must use a valid [A-Za-z_][A-Za-z0-9_]* variable name");
        }
        if let Some(path) = raw.strip_prefix("asv://") {
            if is_valid_asv_path(path) {
                return Ok(Self::Asv(path.to_string()));
            }
            return Err("asv:// reference must have a safe non-empty path without '..' or whitespace");
        }
        Err("secret reference must start with 'env:' or 'asv://'; plaintext secrets are forbidden")
    }

    /// Canonical serialized form (`env:<VAR>` or `asv://<path>`).
    pub fn as_string(&self) -> String {
        match self {
            Self::Env(v) => format!("env:{v}"),
            Self::Asv(p) => format!("asv://{p}"),
        }
    }
}

impl fmt::Display for SecretRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.as_string())
    }
}

/// Jev provider configuration (`[jev]`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct JevConfig {
    pub endpoint: Option<String>,
    pub api_key_ref: Option<SecretRef>,
}

/// Remote sharing configuration (`[remote]`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RemoteConfig {
    pub token_ref: Option<SecretRef>,
}

/// Telemetry defaults (`[telemetry]`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TelemetryConfig {
    pub obi_service: Option<String>,
    pub obi_producer: Option<String>,
}

/// Parsed Begira configuration (`config.toml`, schema v1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    pub schema_version: u32,
    pub default_profile: Option<String>,
    pub findings_dir: Option<PathBuf>,
    pub models_dir: Option<PathBuf>,
    pub jev: JevConfig,
    pub remote: RemoteConfig,
    pub telemetry: TelemetryConfig,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            default_profile: None,
            findings_dir: None,
            models_dir: None,
            jev: JevConfig::default(),
            remote: RemoteConfig::default(),
            telemetry: TelemetryConfig::default(),
        }
    }
}

/// Typed errors produced while resolving, parsing, validating, or persisting config.
///
/// Display messages never include secret or credential-reference values.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConfigError {
    NoConfigPath,
    TooLarge { max_bytes: u64 },
    Syntax { line: usize, message: String },
    UnknownSection { line: usize, section: String },
    UnknownKey { line: Option<usize>, key: String },
    DuplicateKey { line: usize, key: String },
    InvalidValue { key: String, reason: &'static str },
    UnsupportedSchemaVersion { found: u32 },
    RawSecretForbidden { key: String },
    InvalidSecretRef { key: String, reason: &'static str },
    AlreadyExists { path: PathBuf },
    Io { message: String },
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoConfigPath => {
                write!(f, "no config path resolved (neither XDG_CONFIG_HOME nor HOME is set to an absolute path)")
            }
            Self::TooLarge { max_bytes } => {
                write!(f, "config file exceeds maximum size of {max_bytes} bytes")
            }
            Self::Syntax { line, message } => {
                write!(f, "invalid TOML at line {line}: {message}")
            }
            Self::UnknownSection { line, section } => {
                write!(f, "unknown section [{section}] at line {line}")
            }
            Self::UnknownKey { line: Some(l), key } => {
                write!(f, "unknown config key '{key}' at line {l}")
            }
            Self::UnknownKey { line: None, key } => {
                write!(f, "unknown config key '{key}'")
            }
            Self::DuplicateKey { line, key } => {
                write!(f, "duplicate config key '{key}' at line {line}")
            }
            Self::InvalidValue { key, reason } => {
                write!(f, "invalid value for '{key}': {reason}")
            }
            Self::UnsupportedSchemaVersion { found } => {
                write!(
                    f,
                    "unsupported schema_version {found} (expected {SCHEMA_VERSION})"
                )
            }
            Self::RawSecretForbidden { key } => {
                write!(
                    f,
                    "raw secret key '{key}' is forbidden in config.toml; use a *_ref key with 'env:<VAR>' or 'asv://<path>'"
                )
            }
            Self::InvalidSecretRef { key, reason } => {
                write!(f, "invalid secret reference for '{key}': {reason}")
            }
            Self::AlreadyExists { path } => {
                write!(f, "config file already exists at {} (pass --force to overwrite)", path.display())
            }
            Self::Io { message } => write!(f, "config I/O error: {message}"),
        }
    }
}

impl std::error::Error for ConfigError {}

impl From<io::Error> for ConfigError {
    fn from(err: io::Error) -> Self {
        Self::Io {
            message: err.to_string(),
        }
    }
}

/// Result of loading `config.toml` from disk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoadOutcome {
    /// File did not exist; deterministic defaults were returned.
    Default,
    /// File existed and parsed cleanly.
    FromFile { path: PathBuf },
}

impl Config {
    /// Effective findings directory (config override if set, else XDG default).
    pub fn effective_findings_dir(&self, xdg: &XdgDirs) -> PathBuf {
        self.findings_dir
            .clone()
            .unwrap_or_else(|| xdg.findings_dir())
    }

    /// Effective models directory (config override if set, else XDG default).
    pub fn effective_models_dir(&self, xdg: &XdgDirs) -> Option<PathBuf> {
        self.models_dir.clone().or_else(|| xdg.models_dir())
    }

    /// Parse and validate a `config.toml` document.
    pub fn parse_toml(input: &str) -> Result<Self, ConfigError> {
        let mut cfg = Self::default();
        let mut section: Option<String> = None;
        let mut seen: BTreeSet<String> = BTreeSet::new();

        for (idx, raw_line) in input.lines().enumerate() {
            let line_no = idx + 1;
            let stripped = strip_comment(raw_line).trim();
            if stripped.is_empty() {
                continue;
            }
            if stripped.starts_with('[') {
                let Some(inner) = stripped.strip_prefix('[').and_then(|s| s.strip_suffix(']'))
                else {
                    return Err(ConfigError::Syntax {
                        line: line_no,
                        message: "malformed section header".to_string(),
                    });
                };
                let name = inner.trim();
                if !matches!(name, "jev" | "remote" | "telemetry") {
                    return Err(ConfigError::UnknownSection {
                        line: line_no,
                        section: name.to_string(),
                    });
                }
                section = Some(name.to_string());
                continue;
            }

            let Some((raw_key, raw_val)) = stripped.split_once('=') else {
                return Err(ConfigError::Syntax {
                    line: line_no,
                    message: "expected 'key = value'".to_string(),
                });
            };
            let local_key = raw_key.trim();
            if local_key.is_empty()
                || !local_key
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b == b'.')
            {
                return Err(ConfigError::Syntax {
                    line: line_no,
                    message: format!("invalid key name '{local_key}'"),
                });
            }

            let full_key = match &section {
                Some(sec) => {
                    if local_key.contains('.') {
                        return Err(ConfigError::Syntax {
                            line: line_no,
                            message: "dotted keys are not allowed inside a section header"
                                .to_string(),
                        });
                    }
                    format!("{sec}.{local_key}")
                }
                None => local_key.to_string(),
            };

            // Reject raw secret keys before even parsing the value so no secret
            // value can leak through a syntax error message.
            if is_forbidden_raw_secret_key(&full_key) {
                return Err(ConfigError::RawSecretForbidden { key: full_key });
            }

            if !seen.insert(full_key.clone()) {
                return Err(ConfigError::DuplicateKey {
                    line: line_no,
                    key: full_key,
                });
            }

            let val_trimmed = raw_val.trim();
            if full_key == "schema_version" {
                let parsed = parse_toml_u32(val_trimmed).map_err(|msg| ConfigError::Syntax {
                    line: line_no,
                    message: msg.to_string(),
                })?;
                if parsed != SCHEMA_VERSION {
                    return Err(ConfigError::UnsupportedSchemaVersion { found: parsed });
                }
                cfg.schema_version = parsed;
                continue;
            }

            if !KNOWN_KEYS.contains(&full_key.as_str()) {
                return Err(ConfigError::UnknownKey {
                    line: Some(line_no),
                    key: full_key,
                });
            }

            let str_val = parse_toml_string(val_trimmed).map_err(|msg| {
                if is_secret_ref_key(&full_key) {
                    ConfigError::InvalidSecretRef {
                        key: full_key.clone(),
                        reason: "expected quoted 'env:<VAR>' or 'asv://<path>' string",
                    }
                } else {
                    ConfigError::Syntax {
                        line: line_no,
                        message: msg.to_string(),
                    }
                }
            })?;
            cfg.set_key(&full_key, &str_val)?;
        }

        Ok(cfg)
    }

    /// Read a configuration value by canonical dotted key.
    ///
    /// Returns `Ok(None)` when the key is valid but unset.
    pub fn get_key(&self, key: &str) -> Result<Option<String>, ConfigError> {
        if is_forbidden_raw_secret_key(key) {
            return Err(ConfigError::RawSecretForbidden {
                key: key.to_string(),
            });
        }
        match key {
            "schema_version" => Ok(Some(self.schema_version.to_string())),
            "default_profile" => Ok(self.default_profile.clone()),
            "findings_dir" => Ok(self
                .findings_dir
                .as_ref()
                .map(|p| p.to_string_lossy().into_owned())),
            "models_dir" => Ok(self
                .models_dir
                .as_ref()
                .map(|p| p.to_string_lossy().into_owned())),
            "jev.endpoint" => Ok(self.jev.endpoint.clone()),
            "jev.api_key_ref" => Ok(self.jev.api_key_ref.as_ref().map(SecretRef::as_string)),
            "remote.token_ref" => Ok(self.remote.token_ref.as_ref().map(SecretRef::as_string)),
            "telemetry.obi_service" => Ok(self.telemetry.obi_service.clone()),
            "telemetry.obi_producer" => Ok(self.telemetry.obi_producer.clone()),
            other => Err(ConfigError::UnknownKey {
                line: None,
                key: other.to_string(),
            }),
        }
    }

    /// Validate and assign a configuration value by canonical dotted key.
    pub fn set_key(&mut self, key: &str, value: &str) -> Result<(), ConfigError> {
        if is_forbidden_raw_secret_key(key) {
            return Err(ConfigError::RawSecretForbidden {
                key: key.to_string(),
            });
        }
        match key {
            "schema_version" => {
                let parsed = value.parse::<u32>().map_err(|_| ConfigError::InvalidValue {
                    key: key.to_string(),
                    reason: "expected positive integer 1",
                })?;
                if parsed != SCHEMA_VERSION {
                    return Err(ConfigError::UnsupportedSchemaVersion { found: parsed });
                }
                self.schema_version = parsed;
            }
            "default_profile" => {
                if !is_valid_profile(value) {
                    return Err(ConfigError::InvalidValue {
                        key: key.to_string(),
                        reason: "expected lowercase ASCII identifier [a-z0-9][a-z0-9_-]{0,31}",
                    });
                }
                self.default_profile = Some(value.to_string());
            }
            "findings_dir" => {
                let path = validate_abs_path(key, value)?;
                self.findings_dir = Some(path);
            }
            "models_dir" => {
                let path = validate_abs_path(key, value)?;
                self.models_dir = Some(path);
            }
            "jev.endpoint" => {
                if !is_valid_http_url(value) {
                    return Err(ConfigError::InvalidValue {
                        key: key.to_string(),
                        reason: "expected http:// or https:// URL with non-empty host and no whitespace",
                    });
                }
                self.jev.endpoint = Some(value.to_string());
            }
            "jev.api_key_ref" => {
                let secret_ref =
                    SecretRef::parse(value).map_err(|reason| ConfigError::InvalidSecretRef {
                        key: key.to_string(),
                        reason,
                    })?;
                self.jev.api_key_ref = Some(secret_ref);
            }
            "remote.token_ref" => {
                let secret_ref =
                    SecretRef::parse(value).map_err(|reason| ConfigError::InvalidSecretRef {
                        key: key.to_string(),
                        reason,
                    })?;
                self.remote.token_ref = Some(secret_ref);
            }
            "telemetry.obi_service" => {
                validate_telemetry_label(key, value)?;
                self.telemetry.obi_service = Some(value.to_string());
            }
            "telemetry.obi_producer" => {
                validate_telemetry_label(key, value)?;
                self.telemetry.obi_producer = Some(value.to_string());
            }
            other => {
                return Err(ConfigError::UnknownKey {
                    line: None,
                    key: other.to_string(),
                });
            }
        }
        Ok(())
    }

    /// Serialize to canonical TOML (round-trips through [`Config::parse_toml`]).
    pub fn to_toml(&self) -> String {
        let mut out = String::new();
        out.push_str(&format!("schema_version = {}\n", self.schema_version));
        if let Some(profile) = &self.default_profile {
            out.push_str(&format!("default_profile = {}\n", toml_string(profile)));
        }
        if let Some(dir) = &self.findings_dir {
            out.push_str(&format!(
                "findings_dir = {}\n",
                toml_string(&dir.to_string_lossy())
            ));
        }
        if let Some(dir) = &self.models_dir {
            out.push_str(&format!(
                "models_dir = {}\n",
                toml_string(&dir.to_string_lossy())
            ));
        }

        if self.jev.endpoint.is_some() || self.jev.api_key_ref.is_some() {
            out.push_str("\n[jev]\n");
            if let Some(endpoint) = &self.jev.endpoint {
                out.push_str(&format!("endpoint = {}\n", toml_string(endpoint)));
            }
            if let Some(api_key_ref) = &self.jev.api_key_ref {
                out.push_str(&format!(
                    "api_key_ref = {}\n",
                    toml_string(&api_key_ref.as_string())
                ));
            }
        }

        if self.remote.token_ref.is_some() {
            out.push_str("\n[remote]\n");
            if let Some(token_ref) = &self.remote.token_ref {
                out.push_str(&format!(
                    "token_ref = {}\n",
                    toml_string(&token_ref.as_string())
                ));
            }
        }

        if self.telemetry.obi_service.is_some() || self.telemetry.obi_producer.is_some() {
            out.push_str("\n[telemetry]\n");
            if let Some(service) = &self.telemetry.obi_service {
                out.push_str(&format!("obi_service = {}\n", toml_string(service)));
            }
            if let Some(producer) = &self.telemetry.obi_producer {
                out.push_str(&format!("obi_producer = {}\n", toml_string(producer)));
            }
        }

        out
    }

    /// Default template written by `begira config init`.
    pub fn default_template() -> String {
        format!(
            "# Begira user configuration (schema v{SCHEMA_VERSION}).\n\
             # Never store plaintext secrets here; use env:<VAR> or asv://<path> references.\n\
             schema_version = {SCHEMA_VERSION}\n\
             \n\
             # default_profile = \"light\"\n\
             # findings_dir = \"/absolute/path/to/findings\"\n\
             # models_dir = \"/absolute/path/to/models\"\n\
             \n\
             # [jev]\n\
             # endpoint = \"https://jev.example.invalid\"\n\
             # api_key_ref = \"env:BEGIRA_JEV_API_KEY\"\n\
             \n\
             # [remote]\n\
             # token_ref = \"asv://begira/remote-token\"\n\
             \n\
             # [telemetry]\n\
             # obi_service = \"service-name\"\n\
             # obi_producer = \"producer-name\"\n"
        )
    }

    /// Render the config as a JSON object (secret refs remain safe references).
    pub fn to_json(&self) -> String {
        let opt_str = |s: Option<&str>| -> String {
            match s {
                Some(v) => json_string(v),
                None => "null".to_string(),
            }
        };
        let findings = self.findings_dir.as_ref().map(|p| p.to_string_lossy());
        let models = self.models_dir.as_ref().map(|p| p.to_string_lossy());
        let jev_ref = self.jev.api_key_ref.as_ref().map(SecretRef::as_string);
        let remote_ref = self.remote.token_ref.as_ref().map(SecretRef::as_string);
        format!(
            "{{\"schema_version\":{},\"default_profile\":{},\"findings_dir\":{},\"models_dir\":{},\"jev\":{{\"endpoint\":{},\"api_key_ref\":{}}},\"remote\":{{\"token_ref\":{}}},\"telemetry\":{{\"obi_service\":{},\"obi_producer\":{}}}}}",
            self.schema_version,
            opt_str(self.default_profile.as_deref()),
            opt_str(findings.as_deref()),
            opt_str(models.as_deref()),
            opt_str(self.jev.endpoint.as_deref()),
            opt_str(jev_ref.as_deref()),
            opt_str(remote_ref.as_deref()),
            opt_str(self.telemetry.obi_service.as_deref()),
            opt_str(self.telemetry.obi_producer.as_deref()),
        )
    }

    /// Load config from `path`, returning defaults if the file does not exist.
    pub fn load_from(path: &Path) -> Result<(Self, LoadOutcome), ConfigError> {
        let meta = match fs::metadata(path) {
            Ok(m) => m,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                return Ok((Self::default(), LoadOutcome::Default));
            }
            Err(e) => return Err(e.into()),
        };
        if meta.len() > MAX_CONFIG_FILE_BYTES {
            return Err(ConfigError::TooLarge {
                max_bytes: MAX_CONFIG_FILE_BYTES,
            });
        }
        let raw = fs::read_to_string(path)?;
        let cfg = Self::parse_toml(&raw)?;
        Ok((
            cfg,
            LoadOutcome::FromFile {
                path: path.to_path_buf(),
            },
        ))
    }

    /// Save config atomically to `path` with `0700` directory and `0600` file permissions.
    pub fn save_to(&self, path: &Path) -> Result<(), ConfigError> {
        write_secure_file(path, &self.to_toml())?;
        Ok(())
    }
}

/// Initialize a new `config.toml` with secure permissions (`0700` dir, `0600` file).
pub fn init_config_file(path: &Path, force: bool) -> Result<(), ConfigError> {
    if fs::symlink_metadata(path).is_ok() && !force {
        return Err(ConfigError::AlreadyExists {
            path: path.to_path_buf(),
        });
    }
    write_secure_file(path, &Config::default_template())?;
    Ok(())
}

/// Ensure a directory exists with `0700` permissions (explicitly tightening
/// permissions even if the directory already existed or umask masked creation).
/// Refuses symlinks so a foreign target is never `chmod`'d.
pub fn ensure_secure_dir(dir: &Path) -> io::Result<()> {
    match fs::symlink_metadata(dir) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!(
                        "refusing to use symlink as config directory: {}",
                        dir.display()
                    ),
                ));
            }
            if !meta.is_dir() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!("config directory path is not a directory: {}", dir.display()),
                ));
            }
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
        }
        Err(e) => return Err(e),
    }
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700))
}

/// Atomically write `content` to `path` with `0700` parent directory and `0600` file mode.
pub fn write_secure_file(path: &Path, content: &str) -> io::Result<()> {
    let parent = path.parent().ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidInput, "config path has no parent directory")
    })?;
    ensure_secure_dir(parent)?;

    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp = parent.join(format!(".{CONFIG_FILE_NAME}.tmp.{}.{nanos}", std::process::id()));

    let write_res = (|| -> io::Result<()> {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&tmp)?;
        file.write_all(content.as_bytes())?;
        file.sync_all()?;
        fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600))?;
        drop(file);
        fs::rename(&tmp, path)?;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
        Ok(())
    })();

    if write_res.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    write_res
}

/// True if `key` is one of the supported secret-reference keys (`*_ref`).
pub fn is_secret_ref_key(key: &str) -> bool {
    matches!(key, "jev.api_key_ref" | "remote.token_ref")
}

/// True if `key` names a credential directly rather than a `*_ref` reference.
pub fn is_forbidden_raw_secret_key(key: &str) -> bool {
    let lower = key.to_ascii_lowercase();
    let leaf = lower.rsplit('.').next().unwrap_or(lower.as_str());
    if leaf.ends_with("_ref") {
        return false;
    }
    has_secret_token(leaf)
}

/// True if `key` looks credential-like (either a raw secret key or a `*_ref` key).
pub fn is_credential_like_key(key: &str) -> bool {
    let lower = key.to_ascii_lowercase();
    let leaf = lower.rsplit('.').next().unwrap_or(lower.as_str());
    has_secret_token(leaf)
}

fn has_secret_token(leaf: &str) -> bool {
    const TOKENS: &[&str] = &[
        "api_key",
        "apikey",
        "token",
        "secret",
        "password",
        "passwd",
        "credential",
        "private_key",
        "bearer",
    ];
    TOKENS.iter().any(|tok| leaf.contains(tok))
}

/// Defensively redact credential values in raw TOML text.
///
/// Valid `env:`/`asv://` references on `*_ref` keys are preserved; all other
/// values assigned to credential-like keys are replaced with `"<redacted>"`.
pub fn redact_raw_toml(raw: &str) -> String {
    let mut section: Option<String> = None;
    let mut lines = Vec::new();

    for line in raw.lines() {
        let stripped = strip_comment(line).trim();
        if let Some(inner) = stripped.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            section = Some(inner.trim().to_string());
            lines.push(line.to_string());
            continue;
        }
        if let Some((lhs, rhs)) = line.split_once('=') {
            let local_key = lhs.trim();
            let full_key = match &section {
                Some(sec) if !local_key.contains('.') => format!("{sec}.{local_key}"),
                _ => local_key.to_string(),
            };
            if is_credential_like_key(&full_key) {
                let raw_val = strip_comment(rhs).trim();
                let keep_ref = !is_forbidden_raw_secret_key(&full_key)
                    && parse_toml_string(raw_val)
                        .ok()
                        .and_then(|v| SecretRef::parse(&v).ok())
                        .is_some();
                if keep_ref {
                    lines.push(line.to_string());
                } else {
                    lines.push(format!("{lhs}= \"{REDACTED}\""));
                }
                continue;
            }
        }
        lines.push(line.to_string());
    }

    let mut out = lines.join("\n");
    if raw.ends_with('\n') {
        out.push('\n');
    }
    out
}

fn validate_abs_path(key: &str, value: &str) -> Result<PathBuf, ConfigError> {
    if value.is_empty() || value.chars().any(|c| c.is_control()) {
        return Err(ConfigError::InvalidValue {
            key: key.to_string(),
            reason: "path must be non-empty without control characters",
        });
    }
    let p = PathBuf::from(value);
    if !p.is_absolute() {
        return Err(ConfigError::InvalidValue {
            key: key.to_string(),
            reason: "path must be absolute",
        });
    }
    Ok(p)
}

fn validate_telemetry_label(key: &str, value: &str) -> Result<(), ConfigError> {
    if value.is_empty() || value.len() > MAX_TELEMETRY_LABEL_LEN {
        return Err(ConfigError::InvalidValue {
            key: key.to_string(),
            reason: "label must be 1..=128 bytes",
        });
    }
    if value.chars().any(|c| c.is_control()) {
        return Err(ConfigError::InvalidValue {
            key: key.to_string(),
            reason: "label must not contain control characters",
        });
    }
    Ok(())
}

fn is_valid_profile(s: &str) -> bool {
    let bytes = s.as_bytes();
    if bytes.is_empty() || bytes.len() > MAX_PROFILE_LEN {
        return false;
    }
    let first_ok = bytes[0].is_ascii_lowercase() || bytes[0].is_ascii_digit();
    first_ok
        && bytes[1..]
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'_' || *b == b'-')
}

fn is_valid_http_url(s: &str) -> bool {
    if s.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return false;
    }
    let rest = s
        .strip_prefix("https://")
        .or_else(|| s.strip_prefix("http://"));
    let Some(after_scheme) = rest else {
        return false;
    };
    let authority = after_scheme
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("");
    !authority.is_empty() && !authority.contains('@') && !authority.starts_with(':')
}

fn is_valid_env_var_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    if bytes.is_empty() || bytes.len() > MAX_ENV_VAR_LEN {
        return false;
    }
    let first_ok = bytes[0].is_ascii_alphabetic() || bytes[0] == b'_';
    first_ok
        && bytes[1..]
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || *b == b'_')
}

fn is_valid_asv_path(path: &str) -> bool {
    if path.is_empty() || path.len() > MAX_ASV_PATH_LEN {
        return false;
    }
    if path.starts_with('/') || path.ends_with('/') {
        return false;
    }
    if path.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return false;
    }
    path.split('/')
        .all(|seg| !seg.is_empty() && seg != "." && seg != "..")
}

fn strip_comment(line: &str) -> &str {
    let mut in_double = false;
    let mut in_single = false;
    let mut escaped = false;
    for (idx, ch) in line.char_indices() {
        if in_double {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_double = false;
            }
        } else if in_single {
            if ch == '\'' {
                in_single = false;
            }
        } else {
            match ch {
                '"' => in_double = true,
                '\'' => in_single = true,
                '#' => return &line[..idx],
                _ => {}
            }
        }
    }
    line
}

fn parse_toml_u32(raw: &str) -> Result<u32, &'static str> {
    if raw.is_empty() || !raw.bytes().all(|b| b.is_ascii_digit()) {
        return Err("expected unsigned integer");
    }
    raw.parse::<u32>().map_err(|_| "integer out of range")
}

fn parse_toml_string(raw: &str) -> Result<String, &'static str> {
    if let Some(rest) = raw.strip_prefix('\'') {
        let Some(content) = rest.strip_suffix('\'') else {
            return Err("unterminated single-quoted string");
        };
        if content.contains('\'') {
            return Err("unexpected quote in literal string");
        }
        return Ok(content.to_string());
    }
    let Some(rest) = raw.strip_prefix('"') else {
        return Err("expected quoted string");
    };
    let mut out = String::new();
    let mut chars = rest.chars();
    let mut closed = false;
    while let Some(ch) = chars.next() {
        if ch == '"' {
            closed = true;
            break;
        }
        if ch == '\\' {
            match chars.next() {
                Some('\\') => out.push('\\'),
                Some('"') => out.push('"'),
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('t') => out.push('\t'),
                _ => return Err("unsupported escape sequence in string"),
            }
        } else {
            out.push(ch);
        }
    }
    if !closed || !chars.as_str().is_empty() {
        return Err("unterminated or trailing characters after quoted string");
    }
    Ok(out)
}

fn toml_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn lookup_from<'a>(
        pairs: &'a [(&'a str, &'a str)],
    ) -> impl Fn(&str) -> Option<OsString> + 'a {
        let map: HashMap<&str, &str> = pairs.iter().copied().collect();
        move |k| map.get(k).map(|v| OsString::from(v))
    }

    #[test]
    fn xdg_dirs_respect_overrides_and_fallbacks() {
        let custom = XdgDirs::from_lookup(lookup_from(&[
            ("HOME", "/home/alice"),
            ("XDG_CONFIG_HOME", "/custom/cfg"),
            ("XDG_DATA_HOME", "/custom/data"),
            ("XDG_STATE_HOME", "/custom/state"),
            ("XDG_CACHE_HOME", "/custom/cache"),
            ("XDG_RUNTIME_DIR", "/run/user/1000"),
        ]));
        assert_eq!(custom.config_dir(), Some(PathBuf::from("/custom/cfg/begira")));
        assert_eq!(
            custom.config_file(),
            Some(PathBuf::from("/custom/cfg/begira/config.toml"))
        );
        assert_eq!(custom.data_dir(), Some(PathBuf::from("/custom/data/begira")));
        assert_eq!(custom.findings_dir(), PathBuf::from("/custom/data/begira/findings"));
        assert_eq!(
            custom.models_dir(),
            Some(PathBuf::from("/custom/data/begira/models"))
        );
        assert_eq!(
            custom.extensions_dir(),
            Some(PathBuf::from("/custom/data/begira/extensions"))
        );
        assert_eq!(custom.state_dir(), Some(PathBuf::from("/custom/state/begira")));
        assert_eq!(custom.cache_dir(), Some(PathBuf::from("/custom/cache/begira")));
        assert_eq!(custom.runtime_dir(), Some(PathBuf::from("/run/user/1000")));

        // Relative or empty XDG_* values are ignored per XDG spec.
        let fallback = XdgDirs::from_lookup(lookup_from(&[
            ("HOME", "/home/bob"),
            ("XDG_CONFIG_HOME", "relative/cfg"),
            ("XDG_DATA_HOME", ""),
            ("XDG_STATE_HOME", "./state"),
            ("XDG_CACHE_HOME", ""),
            ("XDG_RUNTIME_DIR", "relative/run"),
        ]));
        assert_eq!(
            fallback.config_dir(),
            Some(PathBuf::from("/home/bob/.config/begira"))
        );
        assert_eq!(
            fallback.data_dir(),
            Some(PathBuf::from("/home/bob/.local/share/begira"))
        );
        assert_eq!(
            fallback.state_dir(),
            Some(PathBuf::from("/home/bob/.local/state/begira"))
        );
        assert_eq!(
            fallback.cache_dir(),
            Some(PathBuf::from("/home/bob/.cache/begira"))
        );
        assert_eq!(fallback.runtime_dir(), None);
        assert_eq!(fallback.runtime_dir_or_tmp(), PathBuf::from("/tmp"));
    }

    #[test]
    fn socket_path_enforces_sun_path_guard() {
        let short = XdgDirs::from_lookup(lookup_from(&[("XDG_RUNTIME_DIR", "/run/user/1000")]));
        let s = short.socket_path_for("begira-1-2.sock");
        assert_eq!(s, PathBuf::from("/run/user/1000/begira-1-2.sock"));
        assert!(s.as_os_str().len() <= MAX_SOCKET_PATH_BYTES);

        let long_dir = format!("/{}", "a".repeat(120));
        let long = XdgDirs::from_lookup(lookup_from(&[("XDG_RUNTIME_DIR", &long_dir)]));
        let fallback = long.socket_path_for("begira-1-2.sock");
        assert_eq!(fallback, PathBuf::from("/tmp/begira-1-2.sock"));
    }

    #[test]
    fn config_round_trips_sections_and_dotted_keys() {
        let raw = r#"
schema_version = 1
default_profile = "light"
findings_dir = "/srv/begira/findings"
models_dir = "/srv/begira/models"
jev.endpoint = "https://jev.example.invalid/v1"
jev.api_key_ref = "env:BEGIRA_JEV_API_KEY"

[remote]
token_ref = "asv://begira/remote-token"

[telemetry]
obi_service = "checkout-api" # inline comment
obi_producer = "otel-collector"
"#;
        let parsed = Config::parse_toml(raw).expect("valid config");
        assert_eq!(parsed.default_profile.as_deref(), Some("light"));
        assert_eq!(
            parsed.jev.api_key_ref,
            Some(SecretRef::Env("BEGIRA_JEV_API_KEY".to_string()))
        );
        assert_eq!(
            parsed.remote.token_ref,
            Some(SecretRef::Asv("begira/remote-token".to_string()))
        );
        let serialized = parsed.to_toml();
        let reparsed = Config::parse_toml(&serialized).expect("round-trip");
        assert_eq!(parsed, reparsed);
    }

    #[test]
    fn rejects_raw_secrets_and_never_echoes_values() {
        for bad in [
            "jev.api_key = \"sk-live-secret-999\"\n",
            "remote.token = \"tok-live-secret-999\"\n",
            "password = \"hunter2\"\n",
            "secret = \"top-secret\"\n",
            "[jev]\napi_key = \"sk-live-secret-999\"\n",
            "jev.api_key_ref = \"sk-live-secret-999\"\n",
            "remote.token_ref = \"plain-token-value\"\n",
            "jev.api_key_ref = \"env:123INVALID\"\n",
            "remote.token_ref = \"asv://../escape\"\n",
        ] {
            let err = Config::parse_toml(bad).expect_err(bad);
            let msg = err.to_string();
            assert!(!msg.contains("sk-live-secret-999"), "leaked secret: {msg}");
            assert!(!msg.contains("tok-live-secret-999"), "leaked secret: {msg}");
            assert!(!msg.contains("hunter2"), "leaked secret: {msg}");
            assert!(!msg.contains("top-secret"), "leaked secret: {msg}");
            assert!(!msg.contains("plain-token-value"), "leaked secret: {msg}");
        }
    }

    #[test]
    fn rejects_invalid_toml_unknown_keys_and_malformed_values() {
        assert!(matches!(
            Config::parse_toml("schema_version = 2\n"),
            Err(ConfigError::UnsupportedSchemaVersion { found: 2 })
        ));
        assert!(matches!(
            Config::parse_toml("bogus_key = \"x\"\n"),
            Err(ConfigError::UnknownKey { .. })
        ));
        assert!(matches!(
            Config::parse_toml("[unknown]\nfoo = \"bar\"\n"),
            Err(ConfigError::UnknownSection { .. })
        ));
        assert!(matches!(
            Config::parse_toml("default_profile = \"light\"\ndefault_profile = \"full\"\n"),
            Err(ConfigError::DuplicateKey { .. })
        ));
        assert!(matches!(
            Config::parse_toml("findings_dir = \"relative/dir\"\n"),
            Err(ConfigError::InvalidValue { .. })
        ));
        assert!(matches!(
            Config::parse_toml("jev.endpoint = \"ftp://example.com\"\n"),
            Err(ConfigError::InvalidValue { .. })
        ));
        assert!(matches!(
            Config::parse_toml("jev.endpoint = \"https://?foo=bar\"\n"),
            Err(ConfigError::InvalidValue { .. })
        ));
        assert!(matches!(
            Config::parse_toml("jev.endpoint = \"https://#frag\"\n"),
            Err(ConfigError::InvalidValue { .. })
        ));
        let userinfo_err =
            Config::parse_toml("jev.endpoint = \"https://alice:s3cret-pass@example.com/\"\n")
                .expect_err("userinfo must be rejected");
        assert!(matches!(userinfo_err, ConfigError::InvalidValue { .. }));
        assert!(!userinfo_err.to_string().contains("s3cret-pass"));
        assert!(matches!(
            Config::parse_toml("not valid toml\n"),
            Err(ConfigError::Syntax { .. })
        ));
    }

    #[test]
    fn redacts_raw_toml_credential_values_defensively() {
        let raw = "schema_version = 1\n[jev]\napi_key = \"sk-super-secret\"\napi_key_ref = \"env:GOOD_VAR\"\n[remote]\ntoken_ref = \"not-a-ref-secret\"\n";
        let redacted = redact_raw_toml(raw);
        assert!(!redacted.contains("sk-super-secret"));
        assert!(!redacted.contains("not-a-ref-secret"));
        assert!(redacted.contains("env:GOOD_VAR"));
        assert!(redacted.contains(REDACTED));
    }

    #[test]
    fn writes_config_with_0700_dir_and_0600_file_permissions() {
        let base = std::env::temp_dir().join(format!(
            "begira-cfg-perm-test-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let cfg_dir = base.join("begira");
        let cfg_file = cfg_dir.join(CONFIG_FILE_NAME);
        let cfg = Config::default();
        cfg.save_to(&cfg_file).expect("save");

        let dir_mode = fs::metadata(&cfg_dir).unwrap().permissions().mode() & 0o777;
        let file_mode = fs::metadata(&cfg_file).unwrap().permissions().mode() & 0o777;
        assert_eq!(dir_mode, 0o700, "dir mode was {dir_mode:o}");
        assert_eq!(file_mode, 0o600, "file mode was {file_mode:o}");

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn refuses_symlink_config_dir_and_dangling_symlink_init() {
        let base = std::env::temp_dir().join(format!(
            "begira-cfg-symlink-test-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let real_dir = base.join("real");
        fs::create_dir_all(&real_dir).unwrap();
        fs::set_permissions(&real_dir, fs::Permissions::from_mode(0o755)).unwrap();

        let link_dir = base.join("link-dir");
        std::os::unix::fs::symlink(&real_dir, &link_dir).unwrap();
        let err = ensure_secure_dir(&link_dir).expect_err("symlink dir must be rejected");
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
        // Foreign target permissions must remain unchanged.
        assert_eq!(fs::metadata(&real_dir).unwrap().permissions().mode() & 0o777, 0o755);

        let dangling = real_dir.join("dangling-config.toml");
        std::os::unix::fs::symlink(base.join("missing-target.toml"), &dangling).unwrap();
        assert!(matches!(
            init_config_file(&dangling, false),
            Err(ConfigError::AlreadyExists { .. })
        ));

        let _ = fs::remove_dir_all(&base);
    }
}
