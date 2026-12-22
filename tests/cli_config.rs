//! Integration tests for the `announce config` subcommands (`path`, `show`,
//! `set`) and config-path resolution: they must work (or fail clearly) when
//! the config file is malformed — never lock the user out, never destroy the
//! file — and `ANNOUNCE_CONFIG` must win over a valid HOME-derived config.
//! Run the real binary via `env!("CARGO_BIN_EXE_announce")` with per-process
//! env (`Command::env`), never mutating this test process's environment.

use std::fs;
use std::path::Path;
use std::process::Command;

fn announce_bin() -> &'static str {
    env!("CARGO_BIN_EXE_announce")
}

/// A temp config path holding malformed JSON (unique per test).
fn malformed_config(tag: &str) -> String {
    let path = std::env::temp_dir().join(format!(
        "announce-cli-test-broken-{tag}-{}.json",
        std::process::id()
    ));
    fs::write(&path, "{{{ this is not json").unwrap();
    path.to_string_lossy().into_owned()
}

/// Write a minimal VALID config at `path` (unique per test).
fn valid_config(tag: &str, song_volume: u64) -> String {
    let path = std::env::temp_dir().join(format!(
        "announce-cli-test-valid-{tag}-{}.json",
        std::process::id()
    ));
    fs::write(&path, format!("{{\"song_volume\": {song_volume}}}")).unwrap();
    path.to_string_lossy().into_owned()
}

/// A throwaway HOME directory (unique per test, empty).
fn temp_home(tag: &str) -> String {
    let dir = std::env::temp_dir().join(format!(
        "announce-cli-test-home-{tag}-{}",
        std::process::id()
    ));
    fs::create_dir_all(dir.join(".config").join("announce")).unwrap();
    dir.to_string_lossy().into_owned()
}

/// Config-path discovery honors only ANNOUNCE_CONFIG and HOME today; drop
/// the common platform alternatives too, so a differently provisioned CI
/// machine cannot leak a config location into these tests.
fn clear_all_config_env(cmd: &mut Command) {
    for var in ["ANNOUNCE_CONFIG", "HOME", "USERPROFILE", "XDG_CONFIG_HOME"] {
        cmd.env_remove(var);
    }
}

#[test]
fn config_path_works_with_a_malformed_config() {
    let cfg = malformed_config("path");
    let out = Command::new(announce_bin())
        .args(["config", "path"])
        .env("ANNOUNCE_CONFIG", &cfg)
        .output()
        .expect("run announce config path");
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(
        stdout.trim(),
        cfg,
        "config path must print the ANNOUNCE_CONFIG location"
    );
    fs::remove_file(&cfg).ok();
}

#[test]
fn config_show_explains_malformed_config_without_destroying_it() {
    let cfg = malformed_config("show");
    let before = fs::read_to_string(&cfg).unwrap();
    let out = Command::new(announce_bin())
        .args(["config", "show"])
        .env("ANNOUNCE_CONFIG", &cfg)
        .output()
        .expect("run announce config show");
    assert!(
        !out.status.success(),
        "config show must report the malformed file, not fake success"
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains(&cfg), "error must name the file: {stderr}");
    let after = fs::read_to_string(&cfg).unwrap();
    assert_eq!(before, after, "config show must NEVER rewrite the file");
    fs::remove_file(&cfg).ok();
}

#[test]
fn config_set_reports_malformed_config_without_destroying_it() {
    let cfg = malformed_config("set");
    let before = fs::read_to_string(&cfg).unwrap();
    let out = Command::new(announce_bin())
        .args(["config", "set", "song_volume", "40"])
        .env("ANNOUNCE_CONFIG", &cfg)
        .output()
        .expect("run announce config set on a malformed file");
    assert!(
        !out.status.success(),
        "config set must fail on a malformed file, not fake success"
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains(&cfg), "error must name the file: {stderr}");
    let after = fs::read_to_string(&cfg).unwrap();
    assert_eq!(
        before, after,
        "config set must NEVER rewrite the malformed file"
    );
    fs::remove_file(&cfg).ok();
}

#[test]
fn config_path_fails_clearly_without_home_or_announce_config() {
    let mut cmd = Command::new(announce_bin());
    cmd.args(["config", "path"]);
    clear_all_config_env(&mut cmd);
    let out = cmd.output().expect("run announce config path without HOME");
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("ANNOUNCE_CONFIG") && stderr.contains("HOME"),
        "error must say what to set: {stderr}"
    );
}

#[test]
fn config_path_reports_announce_config_over_home() {
    let cfg = malformed_config("override");
    // ANNOUNCE_CONFIG wins over HOME; with HOME present the path must still
    // be the explicit override.
    let out = Command::new(announce_bin())
        .args(["config", "path"])
        .env("ANNOUNCE_CONFIG", &cfg)
        .env("HOME", "/nonexistent-home-for-test")
        .output()
        .expect("run announce config path");
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(stdout.trim(), cfg);
    fs::remove_file(&cfg).ok();
}

#[test]
fn announce_config_wins_over_a_valid_home_config() {
    // Both sources hold a VALID config with different song_volume values:
    // the effective config must come from ANNOUNCE_CONFIG (55), not from
    // the HOME-derived file (20).
    let home = temp_home("precedence");
    let home_cfg = Path::new(&home)
        .join(".config")
        .join("announce")
        .join("config.json");
    fs::write(&home_cfg, "{\"song_volume\": 20}").unwrap();
    let override_cfg = valid_config("precedence", 55);
    let out = Command::new(announce_bin())
        .args(["config", "show"])
        .env("ANNOUNCE_CONFIG", &override_cfg)
        .env("HOME", &home)
        .output()
        .expect("run announce config show with both configs present");
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("\"song_volume\": 55"),
        "ANNOUNCE_CONFIG (song_volume 55) must win over HOME's 20: {stdout}"
    );
    assert!(
        !stdout.contains("\"song_volume\": 20"),
        "HOME config value must not leak into the effective config: {stdout}"
    );
    let _ = fs::remove_file(&override_cfg);
    let _ = fs::remove_dir_all(&home);
}
