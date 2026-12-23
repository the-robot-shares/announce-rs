//! `announce doctor` — credential / endpoint / library health check.
//!
//! USAGE
//!   announce doctor
//!
//! Runs six checks and prints PASS or MISS plus a one-line note for each.
//! Secret values are never printed; env vars are reported by presence only.
//!
//!   1. Speech key     QWEN_API_KEY or DASHSCOPE_API_KEY is set (presence only).
//!   2. Speech model   DASHSCOPE_TTS_MODEL, default `qwen-audio-3.1-tts-flash`, is named
//!      (the model name is printed; it is not secret).
//!   3. Speech endpoint  HTTP GET {base}/compatible-mode/v1/models with bearer
//!      auth, base = DASHSCOPE_BASE_URL or
//!      https://dashscope-intl.aliyuncs.com. Only the status code
//!      is reported (10s timeout). The key is handed to curl via
//!      a `--config` temp file so it never appears in argv or logs.
//!   4. Music key      SUNO_API_KEY is set (presence only). The Suno endpoint is
//!      not probed (no default base is known).
//!   5. Config file    the config file loads (`announce config path` prints
//!      the location); a broken file is a MISS with the parse error.
//!   6. Song library   the configured song library (config `song_library`,
//!      default `~/Music/announce-songs`) exists; counts
//!      non-hidden .mp3 files.
//!
//! For every MISS the exact setup step is printed. Exit code 0 when every
//! required check (1, 2, 3, 5) passes, 1 otherwise.

use std::fs;
use std::path::Path;
use std::process::Command;

const DEFAULT_SPEECH_BASE: &str = "https://dashscope-intl.aliyuncs.com";

/// Strip one trailing slash so `{base}/path` never doubles up.
fn trim_base(s: &str) -> String {
    let t = s.trim();
    t.strip_suffix('/').unwrap_or(t).to_string()
}

/// Effective TTS model for this check — the SAME resolution speak uses:
/// explicit override, then `DASHSCOPE_TTS_MODEL`, then the config `model`,
/// then the default.
fn effective_model(override_val: Option<&str>) -> String {
    let cfg = crate::config::Config::load().ok();
    crate::config::effective_tts_model(
        override_val,
        cfg.as_ref().and_then(|c| c.model.as_deref()),
        std::env::var("DASHSCOPE_TTS_MODEL").ok().as_deref(),
    )
}

/// 2xx counts as "endpoint reachable and accepted the key".
fn is_pass_status(code: u16) -> bool {
    (200..300).contains(&code)
}

/// Recursive count of non-hidden `.mp3` files under `dir` (top level included).
/// Hidden entries (leading `.`) are skipped at every level.
fn count_mp3s(dir: &Path) -> usize {
    let mut n = 0;
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with('.') {
            continue;
        }
        let path = entry.path();
        if path.is_dir() {
            n += count_mp3s(&path);
        } else if path.extension().map(|e| e.eq_ignore_ascii_case("mp3")) == Some(true) {
            n += 1;
        }
    }
    n
}

/// Probe `{base}/compatible-mode/v1/models` with bearer auth via curl.
/// The key is written into a curl `--config` temp file (never argv/env) and the
/// file is deleted before returning. Returns the HTTP status code, or an error
/// note that names the curl exit code (no key material ever in the error).
fn probe_speech_endpoint(base: &str, key: &str) -> Result<u16, String> {
    let url = format!("{}/compatible-mode/v1/models", trim_base(base));
    let cfg = format!(
        "silent\nshow-error\nmax-time = 10\noutput = \"/dev/null\"\nwrite-out = \"%{{http_code}}\"\nheader = \"Authorization: Bearer {}\"\nurl = \"{}\"\n",
        key, url
    );
    let cfg_path = std::env::temp_dir().join(format!("announce-doctor-{}.cfg", std::process::id()));
    fs::write(&cfg_path, cfg).map_err(|e| {
        format!(
            "could not write curl config file ({}), endpoint not probed",
            e
        )
    })?;
    let out = Command::new("curl").arg("--config").arg(&cfg_path).output();
    let _ = fs::remove_file(&cfg_path);
    let out = out.map_err(|e| format!("curl not runnable ({}) — endpoint not probed", e))?;
    let code_text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if let Ok(code) = code_text.parse::<u16>() {
        return Ok(code);
    }
    Err(format!(
        "network error (curl exit code {}), endpoint not probed",
        out.status.code().unwrap_or(-1)
    ))
}

/// Present-and-non-empty check for one env var. Never reads the value into
/// output — only a boolean escapes.
fn key_present(var: &str) -> bool {
    std::env::var(var)
        .map(|v| !v.trim().is_empty())
        .unwrap_or(false)
}

struct Check {
    name: &'static str,
    pass: bool,
    note: String,
    fix: Option<String>,
}

/// Run all doctor checks, print the report, return the process exit code.
pub fn run() -> i32 {
    println!("announce doctor — credential / endpoint / library check\n");

    let mut checks: Vec<Check> = Vec::new();

    // 1. Speech key
    let qwen = key_present("QWEN_API_KEY");
    let dash = key_present("DASHSCOPE_API_KEY");
    checks.push(Check {
        name: "speech key",
        pass: qwen || dash,
        note: if qwen || dash {
            format!(
                "set via {} (presence only, value not shown)",
                if qwen && dash {
                    "QWEN_API_KEY and DASHSCOPE_API_KEY"
                } else if qwen {
                    "QWEN_API_KEY"
                } else {
                    "DASHSCOPE_API_KEY"
                }
            )
        } else {
            "neither QWEN_API_KEY nor DASHSCOPE_API_KEY is set".to_string()
        },
        fix: if qwen || dash {
            None
        } else {
            Some(
                "export QWEN_API_KEY=<value from your secrets store>, and keep it out of logs"
                    .to_string(),
            )
        },
    });

    // 2. Speech model (a broken config file fails this check)
    let cfg_loaded = crate::config::Config::load();
    let model = effective_model(std::env::var("DASHSCOPE_TTS_MODEL").ok().as_deref());
    let from_env = std::env::var("DASHSCOPE_TTS_MODEL")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .is_some();
    let (pass, source) = match &cfg_loaded {
        Err(e) => (false, format!("config error: {e}")),
        Ok(c) => {
            let pass = true;
            let source = if from_env {
                "(from DASHSCOPE_TTS_MODEL)".to_string()
            } else if c.model.is_some() {
                "(from config)".to_string()
            } else {
                "(default; set DASHSCOPE_TTS_MODEL or the config model key to override)".to_string()
            };
            (pass, source)
        }
    };
    checks.push(Check {
        name: "speech model",
        pass,
        note: format!("{model} {source}"),
        fix: cfg_loaded
            .err()
            .map(|e| format!("fix the config file: {e}")),
    });

    // 3. Speech endpoint
    let base = std::env::var("DASHSCOPE_BASE_URL")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .map(|v| trim_base(&v))
        .unwrap_or_else(|| DEFAULT_SPEECH_BASE.to_string());
    let endpoint: Check = match (qwen || dash, std::env::var("QWEN_API_KEY").ok().filter(|v| !v.trim().is_empty()).or_else(|| std::env::var("DASHSCOPE_API_KEY").ok().filter(|v| !v.trim().is_empty()))) {
        (false, _) => Check {
            name: "speech endpoint",
            pass: false,
            note: "skipped — no speech key to authenticate with".to_string(),
            fix: Some("set QWEN_API_KEY first (see speech key step), then re-run doctor to probe the endpoint".to_string()),
        },
        (true, Some(key)) => match probe_speech_endpoint(&base, &key) {
            Ok(code) => {
                let pass = is_pass_status(code);
                Check {
                    name: "speech endpoint",
                    pass,
                    note: format!("{} returned HTTP {} ({})", base, code, if pass { "reachable" } else { "rejected the key or request" }),
                    fix: if pass { None } else { Some(format!("HTTP {} from {}/compatible-mode/v1/models — check that the key is valid for this endpoint and not expired; override the base with export DASHSCOPE_BASE_URL=<url> if you meant a different region", code, base)) },
                }
            }
            Err(e) => Check {
                name: "speech endpoint",
                pass: false,
                note: e,
                fix: Some(format!("verify network/DNS, or override the base with export DASHSCOPE_BASE_URL=<url> (default {})", DEFAULT_SPEECH_BASE)),
            },
        },
        (true, None) => unreachable!("key_present true implies at least one non-empty key"),
    };
    checks.push(endpoint);

    // 4. Music key (advisory — Suno endpoint is not probed)
    let suno = key_present("SUNO_API_KEY");
    checks.push(Check {
        name: "music key",
        pass: suno,
        note: if suno {
            "SUNO_API_KEY set (presence only); Suno endpoint not probed — no default base is known"
                .to_string()
        } else {
            "SUNO_API_KEY is not set".to_string()
        },
        fix: if suno {
            None
        } else {
            Some(
                "export SUNO_API_KEY=<value from your secrets store>, and keep it out of logs"
                    .to_string(),
            )
        },
    });

    // 5. Config file (malformed or missing HOME must be reported, not
    // silently swallowed — the config drives every other check below)
    let cfg = match crate::config::Config::load() {
        Ok(c) => {
            checks.push(Check {
                name: "config file",
                pass: true,
                note: format!(
                    "loaded {}",
                    crate::config::config_path()
                        .map(|p| p.display().to_string())
                        .unwrap_or_else(|e| e)
                ),
                fix: None,
            });
            Some(c)
        }
        Err(e) => {
            checks.push(Check {
                name: "config file",
                pass: false,
                note: e.clone(),
                fix: Some(format!(
                    "{e}; fix the file or delete it to fall back to defaults (announce config path prints the location when ANNOUNCE_CONFIG or HOME is set)"
                )),
            });
            None
        }
    };

    // 6. Song library (config `song_library`, default ~/Music/announce-songs)
    let home = std::env::var("HOME").unwrap_or_default();
    let lib = crate::config::effective_song_library(
        cfg.as_ref().and_then(|c| c.song_library.as_deref()),
        Path::new(&home),
    );
    let lib_ok = lib.is_dir();
    let song_note = if lib_ok {
        format!(
            "{} ({} non-hidden .mp3 files found)",
            lib.display(),
            count_mp3s(&lib)
        )
    } else {
        format!("{} not found", lib.display())
    };
    checks.push(Check {
        name: "song library",
        pass: lib_ok,
        note: song_note,
        fix: if lib_ok {
            None
        } else {
            Some(format!(
                "create {dir} (or point at your songs with: announce config set song_library '~/path/to/songs')",
                dir = lib.display()
            ))
        },
    });

    // Report + walkthrough
    let mut all_required = true;
    for c in &checks {
        println!(
            "[{}] {:<16} {}",
            if c.pass { "PASS" } else { "MISS" },
            c.name,
            c.note
        );
        if !c.pass
            && let Some(fix) = &c.fix
        {
            println!("     fix: {}", fix);
        }
    }
    for (i, c) in checks.iter().enumerate() {
        let required = matches!(i, 0 | 1 | 2 | 4);
        if required && !c.pass {
            all_required = false;
        }
    }

    println!();
    if all_required {
        println!("All required checks pass. (Music key is advisory.)");
        0
    } else {
        println!(
            "One or more required checks (speech key, speech model, speech endpoint, config file) failed — apply the fix lines above."
        );
        1
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn trims_trailing_slash() {
        assert_eq!(trim_base("https://x.example/"), "https://x.example");
        assert_eq!(trim_base("https://x.example"), "https://x.example");
        assert_eq!(trim_base("  https://x.example//  "), "https://x.example/");
    }

    #[test]
    // The default/env/config resolution of effective_model is covered hermetically
    // by config.rs's model_resolution_precedence_cli_env_config_default (this test
    // only pins the explicit-override branch, which wins over any env/config value).
    fn model_explicit_override_wins() {
        assert_eq!(
            effective_model(Some(" qwen3-tts-flash ")),
            "qwen3-tts-flash"
        );
    }

    #[test]
    fn status_window() {
        assert!(is_pass_status(200));
        assert!(is_pass_status(204));
        assert!(!is_pass_status(199));
        assert!(!is_pass_status(300));
        assert!(!is_pass_status(401));
    }

    #[test]
    fn counts_non_hidden_mp3s_only() {
        let root =
            std::env::temp_dir().join(format!("announce-doctor-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("sub")).unwrap();
        fs::create_dir_all(root.join(".hidden-dir")).unwrap();
        fs::write(root.join("a.mp3"), "x").unwrap();
        fs::write(root.join(".secret.mp3"), "x").unwrap();
        fs::write(root.join("b.txt"), "x").unwrap();
        fs::write(root.join("sub/c.MP3"), "x").unwrap();
        fs::write(root.join("sub/.hid.mp3"), "x").unwrap();
        fs::write(root.join(".hidden-dir/d.mp3"), "x").unwrap();
        assert_eq!(count_mp3s(&root), 2); // a.mp3 + sub/c.MP3
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn missing_dir_counts_zero() {
        assert_eq!(
            count_mp3s(Path::new("/nonexistent/announce-doctor-probe")),
            0
        );
    }
}
