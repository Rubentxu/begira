//! Integration tests for `begira config` (BEG-157).

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{SystemTime, UNIX_EPOCH};

fn bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_begira"))
}

struct TempEnv {
    root: PathBuf,
    home: PathBuf,
    xdg_config: PathBuf,
    xdg_data: PathBuf,
    xdg_state: PathBuf,
    xdg_cache: PathBuf,
    xdg_runtime: PathBuf,
}

impl TempEnv {
    fn new(tag: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let root = std::env::temp_dir().join(format!(
            "begira-cli-config-{}-{tag}-{nanos}",
            std::process::id()
        ));
        let home = root.join("home");
        let xdg_config = root.join("xdg-config");
        let xdg_data = root.join("xdg-data");
        let xdg_state = root.join("xdg-state");
        let xdg_cache = root.join("xdg-cache");
        let xdg_runtime = root.join("xdg-runtime");
        fs::create_dir_all(&home).unwrap();
        Self {
            root,
            home,
            xdg_config,
            xdg_data,
            xdg_state,
            xdg_cache,
            xdg_runtime,
        }
    }

    fn cmd(&self) -> Command {
        let mut c = Command::new(bin());
        c.env_clear()
            .env("HOME", &self.home)
            .env("XDG_CONFIG_HOME", &self.xdg_config)
            .env("XDG_DATA_HOME", &self.xdg_data)
            .env("XDG_STATE_HOME", &self.xdg_state)
            .env("XDG_CACHE_HOME", &self.xdg_cache)
            .env("XDG_RUNTIME_DIR", &self.xdg_runtime);
        c
    }

    fn run(&self, args: &[&str]) -> Output {
        self.cmd().args(args).output().expect("spawn begira config")
    }

    fn config_dir(&self) -> PathBuf {
        self.xdg_config.join("begira")
    }

    fn config_file(&self) -> PathBuf {
        self.config_dir().join("config.toml")
    }
}

impl Drop for TempEnv {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn mode(path: &Path) -> u32 {
    fs::metadata(path).unwrap().permissions().mode() & 0o777
}

fn stdout(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

#[test]
fn path_reports_xdg_overrides_and_ignores_relative_values() {
    let env = TempEnv::new("paths");
    let out = env.run(&["config", "path"]);
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
    assert_eq!(stdout(&out).trim(), env.config_file().to_string_lossy());

    let all = env.run(&["config", "path", "--all", "--json"]);
    assert_eq!(all.status.code(), Some(0), "{}", stderr(&all));
    let body = stdout(&all);
    assert!(body.contains(&format!(
        "\"config_file\":\"{}\"",
        env.config_file().display()
    )));
    assert!(body.contains(&format!(
        "\"findings_dir\":\"{}\"",
        env.xdg_data.join("begira/findings").display()
    )));
    assert!(body.contains(&format!(
        "\"models_dir\":\"{}\"",
        env.xdg_data.join("begira/models").display()
    )));
    assert!(body.contains(&format!(
        "\"extensions_dir\":\"{}\"",
        env.xdg_data.join("begira/extensions").display()
    )));
    assert!(body.contains(&format!(
        "\"state_dir\":\"{}\"",
        env.xdg_state.join("begira").display()
    )));
    assert!(body.contains(&format!(
        "\"cache_dir\":\"{}\"",
        env.xdg_cache.join("begira").display()
    )));
    assert!(body.contains(&format!(
        "\"runtime_dir\":\"{}\"",
        env.xdg_runtime.display()
    )));

    // Relative/empty XDG_* values must fall back to HOME (and null for runtime_dir).
    let rel = Command::new(bin())
        .env_clear()
        .env("HOME", &env.home)
        .env("XDG_CONFIG_HOME", "relative/cfg")
        .env("XDG_DATA_HOME", "")
        .env("XDG_STATE_HOME", "./state")
        .env("XDG_CACHE_HOME", "")
        .env("XDG_RUNTIME_DIR", "relative/run")
        .args(["config", "path", "--all", "--json"])
        .output()
        .unwrap();
    assert_eq!(rel.status.code(), Some(0), "{}", stderr(&rel));
    let rel_body = stdout(&rel);
    assert!(rel_body.contains(&format!(
        "\"config_file\":\"{}\"",
        env.home.join(".config/begira/config.toml").display()
    )));
    assert!(rel_body.contains(&format!(
        "\"data_dir\":\"{}\"",
        env.home.join(".local/share/begira").display()
    )));
    assert!(rel_body.contains(&format!(
        "\"state_dir\":\"{}\"",
        env.home.join(".local/state/begira").display()
    )));
    assert!(rel_body.contains(&format!(
        "\"cache_dir\":\"{}\"",
        env.home.join(".cache/begira").display()
    )));
    assert!(rel_body.contains("\"runtime_dir\":null"));
}

#[test]
fn defaults_work_with_no_config_file() {
    let env = TempEnv::new("defaults");
    let show = env.run(&["config", "show", "--json"]);
    assert_eq!(show.status.code(), Some(0), "{}", stderr(&show));
    let body = stdout(&show);
    assert!(body.contains("\"source\":\"default\""), "{body}");
    assert!(body.contains("\"schema_version\":1"), "{body}");
    assert!(!env.config_file().exists());

    let ver = env.run(&["config", "get", "schema_version"]);
    assert_eq!(ver.status.code(), Some(0), "{}", stderr(&ver));
    assert_eq!(stdout(&ver).trim(), "1");

    let unset = env.run(&["config", "get", "jev.endpoint", "--json"]);
    assert_eq!(unset.status.code(), Some(0), "{}", stderr(&unset));
    assert!(stdout(&unset).contains("\"set\":false"), "{}", stdout(&unset));
}

#[test]
fn init_sets_secure_permissions_and_requires_force_to_overwrite() {
    let env = TempEnv::new("init");
    let init = env.run(&["config", "init"]);
    assert_eq!(init.status.code(), Some(0), "{}", stderr(&init));
    assert_eq!(mode(&env.config_dir()), 0o700);
    assert_eq!(mode(&env.config_file()), 0o600);

    let again = env.run(&["config", "init"]);
    assert_ne!(again.status.code(), Some(0));

    let forced = env.run(&["config", "init", "--force", "--json"]);
    assert_eq!(forced.status.code(), Some(0), "{}", stderr(&forced));
    assert!(stdout(&forced).contains("\"initialized\":true"));
    assert_eq!(mode(&env.config_file()), 0o600);
}

#[test]
fn set_get_show_round_trip_and_tightens_permissions() {
    let env = TempEnv::new("roundtrip");
    let init = env.run(&["config", "init"]);
    assert_eq!(init.status.code(), Some(0));

    // Simulate loosened permissions; next write must tighten back to 0700/0600.
    fs::set_permissions(env.config_dir(), fs::Permissions::from_mode(0o755)).unwrap();
    fs::set_permissions(env.config_file(), fs::Permissions::from_mode(0o644)).unwrap();

    for (key, val) in [
        ("default_profile", "light"),
        ("findings_dir", "/srv/begira/findings"),
        ("models_dir", "/srv/begira/models"),
        ("jev.endpoint", "https://jev.example.invalid/v1"),
        ("jev.api_key_ref", "env:BEGIRA_JEV_API_KEY"),
        ("remote.token_ref", "asv://begira/remote-token"),
        ("telemetry.obi_service", "checkout"),
        ("telemetry.obi_producer", "otel-local"),
    ] {
        let out = env.run(&["config", "set", key, val]);
        assert_eq!(out.status.code(), Some(0), "{key}: {}", stderr(&out));
        let got = env.run(&["config", "get", key]);
        assert_eq!(got.status.code(), Some(0), "{key}: {}", stderr(&got));
        assert_eq!(stdout(&got).trim(), val, "{key}");
    }

    assert_eq!(mode(&env.config_dir()), 0o700);
    assert_eq!(mode(&env.config_file()), 0o600);

    let show = env.run(&["config", "show", "--json"]);
    assert_eq!(show.status.code(), Some(0), "{}", stderr(&show));
    let body = stdout(&show);
    assert!(body.contains("\"source\":\"file\""), "{body}");
    assert!(body.contains("\"api_key_ref\":\"env:BEGIRA_JEV_API_KEY\""), "{body}");
    assert!(body.contains("\"token_ref\":\"asv://begira/remote-token\""), "{body}");
}

#[test]
fn rejects_raw_secrets_and_never_leaks_values() {
    let env = TempEnv::new("secrets");
    for (key, secret) in [
        ("jev.api_key", "sk-live-secret-111"),
        ("remote.token", "tok-live-secret-222"),
        ("password", "hunter2-secret-333"),
        ("jev.api_key_ref", "sk-plaintext-ref-444"),
        ("remote.token_ref", "asv://../escape-555"),
    ] {
        let out = env.run(&["config", "set", key, secret]);
        assert_ne!(out.status.code(), Some(0), "{key} should fail");
        assert!(!stdout(&out).contains(secret), "{key} leaked to stdout");
        assert!(!stderr(&out).contains(secret), "{key} leaked to stderr");
    }
    // Failed `set` calls must not create config dir/file.
    assert!(!env.config_file().exists());

    // Manually edited file with a raw secret must also fail without leaking.
    fs::create_dir_all(env.config_dir()).unwrap();
    fs::write(
        env.config_file(),
        "schema_version = 1\n[jev]\napi_key = \"sk-manual-leak-test-666\"\n",
    )
    .unwrap();
    let show = env.run(&["config", "show"]);
    assert_ne!(show.status.code(), Some(0));
    assert!(!stdout(&show).contains("sk-manual-leak-test-666"));
    assert!(!stderr(&show).contains("sk-manual-leak-test-666"));
}

#[test]
fn rejects_invalid_toml_unknown_keys_and_malformed_values() {
    let env = TempEnv::new("invalid");

    for (key, val) in [
        ("unknown.key", "foo"),
        ("schema_version", "99"),
        ("findings_dir", "relative/findings"),
        ("jev.endpoint", "ftp://invalid.example"),
        ("jev.endpoint", "https://?foo=bar"),
        ("default_profile", "Bad Profile!"),
    ] {
        let out = env.run(&["config", "set", key, val]);
        assert_ne!(out.status.code(), Some(0), "{key}={val} should fail");
    }

    let userinfo = env.run(&["config", "set", "jev.endpoint", "https://user:pass@example.com/"]);
    assert_ne!(userinfo.status.code(), Some(0), "userinfo URL should fail");
    assert!(!stdout(&userinfo).contains("pass"));
    assert!(!stderr(&userinfo).contains("pass"));

    fs::create_dir_all(env.config_dir()).unwrap();
    fs::write(env.config_file(), "this is not valid toml\n").unwrap();
    let show = env.run(&["config", "show"]);
    assert_ne!(show.status.code(), Some(0));
    assert!(!stderr(&show).is_empty());

    let get_unknown = env.run(&["config", "get", "nonexistent"]);
    assert_ne!(get_unknown.status.code(), Some(0));
}
