//! Integration tests for BEG-159 onboarding & lifecycle CLI:
//! `capabilities`, `doctor`, `setup`, `update`, and `uninstall`.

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
            "begira-cli-manage-{}-{tag}-{nanos}",
            std::process::id()
        ));
        let home = root.join("home");
        let xdg_config = root.join("xdg-config");
        let xdg_data = root.join("xdg-data");
        let xdg_state = root.join("xdg-state");
        let xdg_cache = root.join("xdg-cache");
        let xdg_runtime = root.join("xdg-runtime");
        fs::create_dir_all(&home).unwrap();
        fs::create_dir_all(&xdg_runtime).unwrap();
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
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", &self.home)
            .env("XDG_CONFIG_HOME", &self.xdg_config)
            .env("XDG_DATA_HOME", &self.xdg_data)
            .env("XDG_STATE_HOME", &self.xdg_state)
            .env("XDG_CACHE_HOME", &self.xdg_cache)
            .env("XDG_RUNTIME_DIR", &self.xdg_runtime);
        c
    }

    fn run(&self, args: &[&str]) -> Output {
        self.cmd().args(args).output().expect("spawn begira")
    }

    fn config_dir(&self) -> PathBuf {
        self.xdg_config.join("begira")
    }

    fn config_file(&self) -> PathBuf {
        self.config_dir().join("config.toml")
    }

    fn data_dir(&self) -> PathBuf {
        self.xdg_data.join("begira")
    }

    fn cache_dir(&self) -> PathBuf {
        self.xdg_cache.join("begira")
    }

    fn state_dir(&self) -> PathBuf {
        self.xdg_state.join("begira")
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

fn sha256_via_tool(path: &Path) -> String {
    let out = Command::new("sha256sum")
        .arg(path)
        .output()
        .expect("run sha256sum");
    assert!(out.status.success(), "{}", stderr(&out));
    stdout(&out)
        .split_whitespace()
        .next()
        .expect("digest token")
        .to_string()
}

#[test]
fn capabilities_lists_all_eight_profiles_and_obi_read_only_note() {
    let env = TempEnv::new("capabilities");
    let out = env.run(&["capabilities", "--json"]);
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
    let body = stdout(&out);

    for name in [
        "core",
        "observability",
        "desktop",
        "browser",
        "cognitive",
        "perception",
        "predictive",
        "voice",
    ] {
        assert!(
            body.contains(&format!("\"name\":\"{name}\"")),
            "missing capability {name} in: {body}"
        );
    }
    assert!(body.contains("\"host_contract_version\":1"), "{body}");
    assert!(
        body.contains("read-only external-producer consumption"),
        "missing OBI read-only note: {body}"
    );
    assert!(
        body.contains("never installs kernel probes"),
        "missing OBI no-kernel-probes note: {body}"
    );

    let text = env.run(&["capabilities"]);
    assert_eq!(text.status.code(), Some(0), "{}", stderr(&text));
    assert!(stdout(&text).contains("observability"));
}

#[test]
fn doctor_detects_invalid_config_loose_perms_and_browser_manifests() {
    let env = TempEnv::new("doctor");

    // Unknown capability fails with exit code 2.
    let bad_cap = env.run(&["doctor", "--capability", "nope"]);
    assert_eq!(bad_cap.status.code(), Some(2));

    // Clean environment passes (warnings/not_run are non-fatal).
    let clean = env.run(&["doctor", "--json"]);
    assert_eq!(clean.status.code(), Some(0), "{}\n{}", stdout(&clean), stderr(&clean));
    assert!(stdout(&clean).contains("\"core.socket_dir\""));
    assert!(stdout(&clean).contains("\"core.pty\""));

    // Create config dir/file with overly permissive modes -> doctor warns with chmod fix.
    let init = env.run(&["config", "init"]);
    assert_eq!(init.status.code(), Some(0));
    fs::set_permissions(env.config_dir(), fs::Permissions::from_mode(0o755)).unwrap();
    fs::set_permissions(env.config_file(), fs::Permissions::from_mode(0o644)).unwrap();

    let perm_warn = env.run(&["doctor", "--capability", "browser", "--json"]);
    assert_eq!(perm_warn.status.code(), Some(0), "{}", stderr(&perm_warn));
    let perm_body = stdout(&perm_warn);
    assert!(perm_body.contains("\"config.file_mode\""), "{perm_body}");
    assert!(perm_body.contains("chmod 0600"), "{perm_body}");
    assert!(perm_body.contains("chmod 0700"), "{perm_body}");

    // Dangling symlink manifest -> doctor reports error and exits 1.
    let nm_dir = env.home.join(".config/google-chrome/NativeMessagingHosts");
    fs::create_dir_all(&nm_dir).unwrap();
    std::os::unix::fs::symlink(
        env.root.join("does-not-exist.json"),
        nm_dir.join("com.begira.tab.json"),
    )
    .unwrap();
    let dangling = env.run(&["doctor", "--capability", "browser", "--json"]);
    assert_eq!(dangling.status.code(), Some(1), "{}", stdout(&dangling));
    assert!(stdout(&dangling).contains("dangling_symlink"));

    // Invalid config.toml -> doctor reports error and exits 1.
    fs::write(env.config_file(), "schema_version = 999\n").unwrap();
    let bad_cfg = env.run(&["doctor", "--json"]);
    assert_eq!(bad_cfg.status.code(), Some(1), "{}", stdout(&bad_cfg));
    assert!(stdout(&bad_cfg).contains("invalid config"));
}

#[test]
fn setup_is_idempotent_respects_dry_run_and_preserves_existing_config() {
    let env = TempEnv::new("setup");

    // Unknown capability fails cleanly.
    let bad = env.run(&["setup", "--capability", "magic"]);
    assert_eq!(bad.status.code(), Some(2));

    // Invalid extension ID rejected.
    let bad_id = env.run(&["setup", "--capability", "browser", "--extension-id", "../evil"]);
    assert_eq!(bad_id.status.code(), Some(2));

    // Dry-run touches nothing on disk.
    let dry = env.run(&[
        "setup",
        "--capability",
        "core,browser",
        "--extension-id",
        "abcdefghijklmnopabcdefghijklmnop",
        "--mcp-client",
        "codex",
        "--dry-run",
        "--json",
    ]);
    assert_eq!(dry.status.code(), Some(0), "{}", stderr(&dry));
    assert!(!env.config_file().exists());
    assert!(!env.home.join(".config/google-chrome/NativeMessagingHosts/com.begira.tab.json").exists());
    let dry_body = stdout(&dry);
    assert!(dry_body.contains("\"dry_run\":true"), "{dry_body}");
    assert!(dry_body.contains("codex mcp add begira"), "{dry_body}");
    assert!(dry_body.contains("--socket <SOCK>"), "{dry_body}");

    // Real setup creates XDG layout (0700/0600) and manifest with real extension ID.
    let real = env.run(&[
        "setup",
        "--capability",
        "core,browser",
        "--non-interactive",
        "--extension-id",
        "abcdefghijklmnopabcdefghijklmnop",
        "--mcp-client",
        "claude",
        "--json",
    ]);
    assert_eq!(real.status.code(), Some(0), "{}\n{}", stdout(&real), stderr(&real));
    assert_eq!(mode(&env.config_dir()), 0o700);
    assert_eq!(mode(&env.config_file()), 0o600);
    assert!(env.data_dir().join("findings").is_dir());
    assert!(env.data_dir().join("models").is_dir());
    assert!(env.cache_dir().is_dir());
    assert!(env.state_dir().is_dir());
    let manifest_path = env
        .home
        .join(".config/google-chrome/NativeMessagingHosts/com.begira.tab.json");
    let manifest = fs::read_to_string(&manifest_path).unwrap();
    assert!(manifest.contains("\"name\": \"com.begira.tab\""), "{manifest}");
    assert!(
        manifest.contains("chrome-extension://abcdefghijklmnopabcdefghijklmnop/"),
        "{manifest}"
    );
    assert!(stdout(&real).contains("claude mcp add begira"), "{}", stdout(&real));
    assert!(stdout(&real).contains("\"mcp_applied\":false"));

    // Existing config must NEVER be clobbered on repeated setup.
    let custom_cfg = "schema_version = 1\ndefault_profile = \"light\"\n";
    fs::write(env.config_file(), custom_cfg).unwrap();
    let again = env.run(&["setup", "--capability", "core", "--non-interactive", "--json"]);
    assert_eq!(again.status.code(), Some(0), "{}", stderr(&again));
    assert_eq!(fs::read_to_string(env.config_file()).unwrap(), custom_cfg);
    assert!(stdout(&again).contains("preserved existing"));

    // Doctor now sees the browser manifest as valid.
    let doc = env.run(&["doctor", "--capability", "browser", "--json"]);
    assert_eq!(doc.status.code(), Some(0), "{}", stdout(&doc));
    assert!(stdout(&doc).contains("\"state\":\"valid\""), "{}", stdout(&doc));
}

#[test]
fn update_verifies_checksum_replaces_atomically_and_refuses_managed_installs() {
    let env = TempEnv::new("update");

    // Without --from-archive: honestly reports NOT_RUN (no fake success or hidden network call).
    let check = env.run(&["update", "--check", "--json"]);
    assert_eq!(check.status.code(), Some(0), "{}", stderr(&check));
    assert!(stdout(&check).contains("\"status\":\"not_run\""), "{}", stdout(&check));

    // Managed Homebrew path is refused with brew upgrade guidance.
    let brew_target = "/home/linuxbrew/.linuxbrew/bin/begira";
    let brew = env.run(&["update", "--target-bin", brew_target, "--json"]);
    assert_eq!(brew.status.code(), Some(1), "{}", stdout(&brew));
    assert!(stdout(&brew).contains("brew upgrade begira"), "{}", stdout(&brew));

    // Prepare isolated target binary and valid offline tarball archive.
    let install_dir = env.root.join("install");
    fs::create_dir_all(&install_dir).unwrap();
    let target_bin = install_dir.join("begira");
    fs::write(&target_bin, "#!/bin/sh\necho 'begira 0.0.1-old'\n").unwrap();
    fs::set_permissions(&target_bin, fs::Permissions::from_mode(0o755)).unwrap();

    let pkg_dir = env.root.join("pkg");
    fs::create_dir_all(&pkg_dir).unwrap();
    let new_bin = pkg_dir.join("begira");
    fs::write(&new_bin, "#!/bin/sh\necho 'begira 0.1.0-new'\n").unwrap();
    fs::set_permissions(&new_bin, fs::Permissions::from_mode(0o755)).unwrap();

    let archive = env.root.join("begira-new.tar.gz");
    let tar_status = Command::new("tar")
        .args(["-czf", archive.to_str().unwrap(), "-C", pkg_dir.to_str().unwrap(), "begira"])
        .status()
        .expect("create tarball");
    assert!(tar_status.success());
    let good_sha = sha256_via_tool(&archive);

    // Missing --checksum fails closed with exit code 2.
    let no_sha = env.run(&[
        "update",
        "--from-archive",
        archive.to_str().unwrap(),
        "--target-bin",
        target_bin.to_str().unwrap(),
    ]);
    assert_eq!(no_sha.status.code(), Some(2));
    assert!(fs::read_to_string(&target_bin).unwrap().contains("0.0.1-old"));

    // Wrong checksum fails and leaves target binary untouched.
    let bad_sha = "0".repeat(64);
    let mismatch = env.run(&[
        "update",
        "--from-archive",
        archive.to_str().unwrap(),
        "--checksum",
        &bad_sha,
        "--target-bin",
        target_bin.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(mismatch.status.code(), Some(1));
    assert!(stdout(&mismatch).contains("checksum_mismatch"), "{}", stdout(&mismatch));
    assert!(fs::read_to_string(&target_bin).unwrap().contains("0.0.1-old"));

    // Dry-run verifies archive but leaves target binary untouched.
    let dry = env.run(&[
        "update",
        "--from-archive",
        archive.to_str().unwrap(),
        "--checksum",
        &good_sha,
        "--target-bin",
        target_bin.to_str().unwrap(),
        "--dry-run",
        "--json",
    ]);
    assert_eq!(dry.status.code(), Some(0), "{}", stderr(&dry));
    assert!(stdout(&dry).contains("verified_dry_run"), "{}", stdout(&dry));
    assert!(fs::read_to_string(&target_bin).unwrap().contains("0.0.1-old"));

    // Real offline update backs up old binary and atomically installs new binary.
    let updated = env.run(&[
        "update",
        "--from-archive",
        archive.to_str().unwrap(),
        "--checksum",
        &good_sha,
        "--target-bin",
        target_bin.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(updated.status.code(), Some(0), "{}\n{}", stdout(&updated), stderr(&updated));
    assert!(stdout(&updated).contains("\"status\":\"updated\""), "{}", stdout(&updated));
    assert!(fs::read_to_string(&target_bin).unwrap().contains("0.1.0-new"));

    // Backup & rollback metadata JSON exist under XDG_STATE_HOME/begira/update-backup/.
    let backup_root = env.state_dir().join("update-backup");
    let entries: Vec<_> = fs::read_dir(&backup_root)
        .unwrap()
        .flatten()
        .collect();
    assert_eq!(entries.len(), 1);
    assert!(entries[0].path().join("begira.bak").is_file());
    assert!(entries[0].path().join("rollback.json").is_file());
}

#[test]
fn update_rejects_broken_staged_binary_without_modifying_target() {
    let env = TempEnv::new("update-broken");
    let install_dir = env.root.join("install");
    fs::create_dir_all(&install_dir).unwrap();
    let target_bin = install_dir.join("begira");
    fs::write(&target_bin, "#!/bin/sh\necho 'begira 0.0.1-good'\n").unwrap();
    fs::set_permissions(&target_bin, fs::Permissions::from_mode(0o755)).unwrap();

    let pkg_dir = env.root.join("pkg");
    fs::create_dir_all(&pkg_dir).unwrap();
    let broken_bin = pkg_dir.join("begira");
    fs::write(&broken_bin, "#!/bin/sh\nexit 1\n").unwrap();
    fs::set_permissions(&broken_bin, fs::Permissions::from_mode(0o755)).unwrap();

    let archive = env.root.join("begira-broken.tar.gz");
    let tar_status = Command::new("tar")
        .args(["-czf", archive.to_str().unwrap(), "-C", pkg_dir.to_str().unwrap(), "begira"])
        .status()
        .expect("create tarball");
    assert!(tar_status.success());
    let sha = sha256_via_tool(&archive);

    let out = env.run(&[
        "update",
        "--from-archive",
        archive.to_str().unwrap(),
        "--checksum",
        &sha,
        "--target-bin",
        target_bin.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(out.status.code(), Some(1));
    assert!(stdout(&out).contains("staged_verify_failed"), "{}", stdout(&out));
    assert!(fs::read_to_string(&target_bin).unwrap().contains("0.0.1-good"));
}

#[test]
fn uninstall_preserves_config_and_data_by_default_and_gates_purge_data() {
    let env = TempEnv::new("uninstall");

    // Set up config, data, cache, manifests (including a dangling symlink), and a user binary.
    fs::create_dir_all(env.config_dir()).unwrap();
    fs::write(env.config_file(), "schema_version = 1\n").unwrap();
    fs::create_dir_all(env.data_dir().join("findings")).unwrap();
    fs::write(env.data_dir().join("findings/f1.json"), "{}").unwrap();
    fs::create_dir_all(env.cache_dir()).unwrap();
    fs::write(env.cache_dir().join("tmp"), "x").unwrap();

    let chrome_nm = env.home.join(".config/google-chrome/NativeMessagingHosts");
    let edge_nm = env.home.join(".config/microsoft-edge/NativeMessagingHosts");
    fs::create_dir_all(&chrome_nm).unwrap();
    fs::create_dir_all(&edge_nm).unwrap();
    let chrome_manifest = chrome_nm.join("com.begira.tab.json");
    let edge_manifest = edge_nm.join("com.begira.tab.json");
    fs::write(&chrome_manifest, "{}").unwrap();
    std::os::unix::fs::symlink(env.root.join("missing.json"), &edge_manifest).unwrap();

    let fake_bin = env.home.join(".local/bin/begira");
    fs::create_dir_all(fake_bin.parent().unwrap()).unwrap();
    fs::write(&fake_bin, "#!/bin/sh\necho begira 0.1.0\n").unwrap();
    fs::set_permissions(&fake_bin, fs::Permissions::from_mode(0o755)).unwrap();

    // --purge-data without --yes MUST fail closed without touching anything.
    let refused = env.run(&[
        "uninstall",
        "--purge-data",
        "--target-bin",
        fake_bin.to_str().unwrap(),
    ]);
    assert_eq!(refused.status.code(), Some(2));
    assert!(fake_bin.exists());
    assert!(chrome_manifest.exists());
    assert!(env.data_dir().exists());

    // Default uninstall removes manifests (incl. dangling) and user binary, preserves config/data/cache.
    let default_un = env.run(&[
        "uninstall",
        "--target-bin",
        fake_bin.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(default_un.status.code(), Some(0), "{}", stderr(&default_un));
    assert!(!fake_bin.exists());
    assert!(!chrome_manifest.exists());
    assert!(fs::symlink_metadata(&edge_manifest).is_err());
    assert!(env.config_file().exists());
    assert!(env.data_dir().join("findings/f1.json").exists());
    assert!(env.cache_dir().exists());

    // Managed Homebrew target binary is refused.
    let brew = env.run(&[
        "uninstall",
        "--target-bin",
        "/home/linuxbrew/.linuxbrew/bin/begira",
        "--json",
    ]);
    assert_eq!(brew.status.code(), Some(1), "{}", stdout(&brew));
    assert!(stdout(&brew).contains("brew uninstall begira"), "{}", stdout(&brew));

    // --purge-cache and --purge-data --yes remove cache and data while still preserving config.
    let purge = env.run(&["uninstall", "--purge-cache", "--purge-data", "--yes", "--json"]);
    assert_eq!(purge.status.code(), Some(0), "{}", stderr(&purge));
    assert!(!env.cache_dir().exists());
    assert!(!env.data_dir().exists());
    assert!(env.config_file().exists());
}

#[test]
fn update_rejects_malicious_tarball_entries_even_with_matching_checksum() {
    let env = TempEnv::new("update-malicious-tar");
    let install_dir = env.root.join("install");
    fs::create_dir_all(&install_dir).unwrap();
    let target_bin = install_dir.join("begira");
    fs::write(&target_bin, "#!/bin/sh\necho 'begira 0.0.1-safe'\n").unwrap();
    fs::set_permissions(&target_bin, fs::Permissions::from_mode(0o755)).unwrap();

    // (a) Tarball containing a symlink entry.
    let sym_pkg = env.root.join("sym-pkg");
    fs::create_dir_all(&sym_pkg).unwrap();
    std::os::unix::fs::symlink("/bin/sh", sym_pkg.join("begira")).unwrap();
    let sym_archive = env.root.join("sym.tar.gz");
    assert!(Command::new("tar")
        .args([
            "-czf",
            sym_archive.to_str().unwrap(),
            "-C",
            sym_pkg.to_str().unwrap(),
            "begira",
        ])
        .status()
        .unwrap()
        .success());
    let sym_sha = sha256_via_tool(&sym_archive);

    let sym_out = env.run(&[
        "update",
        "--from-archive",
        sym_archive.to_str().unwrap(),
        "--checksum",
        &sym_sha,
        "--target-bin",
        target_bin.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(sym_out.status.code(), Some(1), "{}", stdout(&sym_out));
    assert!(stdout(&sym_out).contains("extract_failed"), "{}", stdout(&sym_out));
    assert!(fs::read_to_string(&target_bin).unwrap().contains("0.0.1-safe"));

    // (b) Tarball genuinely containing a `..` traversal path entry (-P prevents tar -c from stripping it).
    let trav_pkg = env.root.join("trav-pkg/sub");
    fs::create_dir_all(&trav_pkg).unwrap();
    fs::write(trav_pkg.join("evil"), "boom").unwrap();
    let trav_archive = env.root.join("trav.tar.gz");
    assert!(Command::new("tar")
        .args([
            "-cPzf",
            trav_archive.to_str().unwrap(),
            "-C",
            trav_pkg.to_str().unwrap(),
            "../sub/evil",
        ])
        .status()
        .unwrap()
        .success());
    let trav_sha = sha256_via_tool(&trav_archive);

    let trav_out = env.run(&[
        "update",
        "--from-archive",
        trav_archive.to_str().unwrap(),
        "--checksum",
        &trav_sha,
        "--target-bin",
        target_bin.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(trav_out.status.code(), Some(1), "{}", stdout(&trav_out));
    assert!(stdout(&trav_out).contains("extract_failed"), "{}", stdout(&trav_out));
    assert!(fs::read_to_string(&target_bin).unwrap().contains("0.0.1-safe"));
}

#[test]
fn update_refuses_symlink_target_bin_and_preserves_target_mode() {
    let env = TempEnv::new("update-symlink-target");
    let real_bin = env.root.join("real-begira");
    fs::write(&real_bin, "#!/bin/sh\necho 'begira 0.0.1-real'\n").unwrap();
    fs::set_permissions(&real_bin, fs::Permissions::from_mode(0o755)).unwrap();

    let link_bin = env.root.join("link-begira");
    std::os::unix::fs::symlink(&real_bin, &link_bin).unwrap();

    let out = env.run(&[
        "update",
        "--target-bin",
        link_bin.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(out.status.code(), Some(1), "{}", stdout(&out));
    assert!(stdout(&out).contains("invalid_target"), "{}", stdout(&out));
    assert!(fs::symlink_metadata(&link_bin)
        .unwrap()
        .file_type()
        .is_symlink());
    assert!(fs::read_to_string(&real_bin).unwrap().contains("0.0.1-real"));

    // Regular target with custom mode 0750 preserves mode after update.
    let target_bin = env.root.join("begira-0750");
    fs::write(&target_bin, "#!/bin/sh\necho 'begira 0.0.1-old'\n").unwrap();
    fs::set_permissions(&target_bin, fs::Permissions::from_mode(0o750)).unwrap();

    let pkg_dir = env.root.join("pkg-mode");
    fs::create_dir_all(&pkg_dir).unwrap();
    let new_bin = pkg_dir.join("begira");
    fs::write(&new_bin, "#!/bin/sh\necho 'begira 0.1.0-new'\n").unwrap();
    fs::set_permissions(&new_bin, fs::Permissions::from_mode(0o755)).unwrap();

    let archive = env.root.join("mode.tar.gz");
    assert!(Command::new("tar")
        .args(["-czf", archive.to_str().unwrap(), "-C", pkg_dir.to_str().unwrap(), "begira"])
        .status()
        .unwrap()
        .success());
    let sha = sha256_via_tool(&archive);

    let upd = env.run(&[
        "update",
        "--from-archive",
        archive.to_str().unwrap(),
        "--checksum",
        &sha,
        "--target-bin",
        target_bin.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(upd.status.code(), Some(0), "{}\n{}", stdout(&upd), stderr(&upd));
    assert_eq!(mode(&target_bin), 0o750);
    assert!(fs::read_to_string(&target_bin).unwrap().contains("0.1.0-new"));
}

#[test]
fn uninstall_refuses_symlink_data_dir_on_purge() {
    let env = TempEnv::new("uninstall-symlink-data");
    let foreign_dir = env.root.join("foreign-data");
    fs::create_dir_all(&foreign_dir).unwrap();
    fs::write(foreign_dir.join("keep.txt"), "precious").unwrap();

    fs::create_dir_all(&env.xdg_data).unwrap();
    std::os::unix::fs::symlink(&foreign_dir, env.data_dir()).unwrap();

    let out = env.run(&["uninstall", "--purge-data", "--yes", "--json"]);
    assert_eq!(out.status.code(), Some(1), "{}", stdout(&out));
    assert!(
        stdout(&out).contains("refusing to purge symlink data_dir"),
        "{}",
        stdout(&out)
    );
    assert!(fs::symlink_metadata(env.data_dir())
        .unwrap()
        .file_type()
        .is_symlink());
    assert!(foreign_dir.join("keep.txt").is_file());
    assert_eq!(
        fs::read_to_string(foreign_dir.join("keep.txt")).unwrap(),
        "precious"
    );
}
