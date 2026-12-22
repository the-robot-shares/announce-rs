//! Integration tests for the `announce config` subcommands: they must work
//! (or fail clearly) when the config file is malformed — never lock the user
//! out, never destroy the file. Run the real binary via `env!("CARGO_BIN_EXE_announce")`
//! with per-process env (`Command::env`), never mutating this test process's
//! environment.

use std::fs;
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

#[test]
fn config_path_works_with_a_malformed_config() {
    let cfg = malformed_config("path");
    let out = Command::new(announce_bin())
        .args(["config", "path"])
        .env("ANNOUNCE_CONFIG", &cfg)
        .output()
        .expect("run announce config path");
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(stdout.trim(), cfg, "config path must print the ANNOUNCE_CONFIG location");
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
fn config_path_fails_clearly_without_home_or_announce_config() {
    let out = Command::new(announce_bin())        .args(["config", "path"])
        .env_remove("ANNOUNCE_CONFIG")
        .env_remove("HOME")
        .output()
        .expect("run announce config path without HOME");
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
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(stdout.trim(), cfg);
    fs::remove_file(&cfg).ok();
}
