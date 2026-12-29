use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

struct TestDir(PathBuf);

impl TestDir {
    fn new() -> Self {
        let sequence = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("koga-cli-test-{}-{sequence}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("create test directory");
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn koga(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_koga"))
        .args(args)
        .output()
        .expect("run koga")
}

#[test]
fn config_flag_is_order_independent_for_diagnostics() {
    let dir = TestDir::new();
    let config = dir.path().join("custom.toml");
    std::fs::write(&config, "[font]\nsize = 13.0\n").expect("write config");
    let config = config.to_str().expect("UTF-8 test path");

    let first = koga(&["--diagnostics", "--config", config]);
    let second = koga(&["--config", config, "--diagnostics"]);
    assert!(first.status.success(), "{:?}", first);
    assert!(second.status.success(), "{:?}", second);
    assert_eq!(first.stdout, second.stdout);
    assert_eq!(first.stderr, second.stderr);
    let stdout = String::from_utf8_lossy(&first.stdout);
    assert!(stdout.contains(config), "stdout: {stdout}");
    assert!(
        stdout.contains("config source:     file"),
        "stdout: {stdout}"
    );
}

#[test]
fn explicit_missing_config_fails_but_implicit_missing_uses_defaults() {
    let dir = TestDir::new();
    let missing = dir.path().join("missing.toml");
    let output = koga(&["--check-config", "--config", missing.to_str().unwrap()]);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("cannot read"));

    let xdg = dir.path().join("xdg");
    let output = Command::new(env!("CARGO_BIN_EXE_koga"))
        .arg("--check-config")
        .env("XDG_CONFIG_HOME", &xdg)
        .env_remove("HOME")
        .output()
        .expect("run koga");
    assert!(output.status.success(), "{:?}", output);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("defaults (file missing)"),
        "stdout: {stdout}"
    );
    assert!(stdout.contains("koga/koga.toml"), "stdout: {stdout}");
}

#[cfg(unix)]
#[test]
fn explicit_special_file_is_not_reported_as_missing_defaults() {
    let output = koga(&["--diagnostics", "--config", "/dev/null"]);
    assert!(output.status.success(), "{:?}", output);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("config source:     file"),
        "stdout: {stdout}"
    );
    assert!(
        !stdout.contains("defaults (file missing)"),
        "stdout: {stdout}"
    );
}

#[test]
fn diagnostics_reports_invalid_explicit_config_and_its_path() {
    let dir = TestDir::new();
    let config = dir.path().join("invalid.toml");
    std::fs::write(&config, "[font]\nsize = nan\n").expect("write config");
    let output = koga(&["--diagnostics", "--config", config.to_str().unwrap()]);
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("font.size"), "stderr: {stderr}");
    assert!(
        stderr.contains(config.to_str().unwrap()),
        "stderr: {stderr}"
    );
}
