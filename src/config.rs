//! `~/.config/announce/config.json` — voice/audio settings for announce.
//!
//! Parsed with plain `serde_json::Value` (no derive): unknown keys are
//! preserved verbatim on save and the file is written atomically. A missing
//! file is the defaults; a
//! malformed file or an out-of-range value is a clear error naming the file
//! and the offending key. (Written via a temp file and an atomic rename in
//! the same directory.)

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

pub const DEFAULT_TTS_MODEL: &str = "qwen-audio-3.1-tts-flash";
pub const DEFAULT_TTS_VOICE: &str = "Ava";

/// Default voice for models outside the Qwen-Audio-TTS family (the previous
/// default model, `qwen3-omni-flash`, does not have `Ava`).
const LEGACY_TTS_VOICE: &str = "Cherry";

/// English voices of the default model, each confirmed by a live request on
/// 2026-12-23. The API wants a `_v3.1` suffix; `wire_voice` adds it, so
/// people can write plain names. Unlisted ids are still accepted, with a
/// stderr warning.
pub const KNOWN_VOICES: [&str; 15] = [
    "Ava", "Abby", "Annie", "Beth", "Betty", "Cally", "Cindy", "Donna", "Andy", "Brian", "David",
    "Emily", "Luna", "Eric", "Luca",
];
const VOICE_SUFFIX: &str = "_v3.1";

/// True for the Qwen-Audio-TTS models, which use the SpeechSynthesizer
/// endpoint. Every other model uses the chat-completions endpoint.
pub fn is_speech_synthesizer_model(model: &str) -> bool {
    model.starts_with("qwen-audio-")
        && (model.contains("-tts-flash") || model.contains("-tts-plus"))
}

/// The voice to use when none is chosen. Each model family has its own voices.
fn default_voice(model: &str) -> &'static str {
    if model.starts_with("qwen-audio-3.1-tts-plus") {
        "longanhuan_v3.1"
    } else if is_speech_synthesizer_model(model) {
        DEFAULT_TTS_VOICE
    } else {
        LEGACY_TTS_VOICE
    }
}

/// The voice id to send: for the default model a known name, in any case and
/// with or without the suffix, becomes the exact API id. Anything else passes
/// through unchanged.
pub fn wire_voice(model: &str, id: &str) -> String {
    match known_voice(id) {
        Some(v) if model == DEFAULT_TTS_MODEL => format!("{v}{VOICE_SUFFIX}"),
        _ => id.to_string(),
    }
}

/// Parsed config file. Missing keys (or a missing file) fall back to today's
/// defaults; only `ding` has a non-None default (`true`).
#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    pub voice: Option<String>,
    pub model: Option<String>,
    /// Default song for text announcements (never `stop`, `doctor`, `config`,
    /// or text-less page opens).
    pub song: Option<String>,
    /// Directory `--song`/`song` names resolve against. `~` is expanded to
    /// the home directory. Default: `~/Music/announce-songs`.
    pub song_library: Option<String>,
    pub ding: bool,
    /// 0-100 percent, mapped to afplay `-v` (pct/100) and ffplay `-volume`.
    pub speech_volume: u64,
    pub song_volume: u64,
    pub ding_volume: u64,
    /// Request timeout for the TTS call (seconds, >= 1).
    pub speech_timeout_secs: u64,
    /// Unknown keys from the file, preserved verbatim on save.
    pub extra: Map<String, Value>,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            voice: None,
            model: None,
            song: None,
            song_library: None,
            ding: true,
            speech_volume: 100,
            song_volume: 100,
            ding_volume: 100,
            speech_timeout_secs: 120,
            extra: Map::new(),
        }
    }
}

/// Path of the config file. Honors `ANNOUNCE_CONFIG` (tests inject a temp
/// path here so unit tests never touch the real `~/.config`).
/// Errors (instead of falling back to a relative path) when neither
/// `ANNOUNCE_CONFIG` nor `HOME` is set — writing `.config/announce/…` into
/// the current working directory would be a surprise.
pub fn config_path() -> Result<PathBuf, String> {
    if let Ok(p) = std::env::var("ANNOUNCE_CONFIG")
        && !p.is_empty()
    {
        return Ok(PathBuf::from(p));
    }
    let home = std::env::var("HOME").unwrap_or_default();
    if home.is_empty() {
        return Err(
            "config: cannot locate the config file: set ANNOUNCE_CONFIG or HOME".to_string(),
        );
    }
    Ok(Path::new(&home)
        .join(".config")
        .join("announce")
        .join("config.json"))
}

impl Config {
    /// Load the config file (missing file = defaults).
    pub fn load() -> Result<Config, String> {
        Config::load_from(&config_path()?)
    }

    /// Load + validate the config at `path`. Missing file = defaults;
    /// parse/validation errors name the file and the offending key.
    pub fn load_from(path: &Path) -> Result<Config, String> {
        let text = match fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Config::default()),
            Err(e) => return Err(format!("config: cannot read {}: {e}", path.display())),
        };
        let v: Value = serde_json::from_str(&text)
            .map_err(|e| format!("config: {} is not valid JSON: {e}", path.display()))?;
        let Some(obj) = v.as_object() else {
            return Err(format!(
                "config: {} must contain a JSON object",
                path.display()
            ));
        };
        let mut c = Config::default();
        for (k, val) in obj {
            match k.as_str() {
                "voice" | "model" | "song" | "song_library" => {
                    c.set_opt_string(k, val)
                        .map_err(|e| config_err(path, k, &e))?;
                }
                "ding" => {
                    c.ding = val
                        .as_bool()
                        .ok_or_else(|| "must be true or false".to_string())
                        .map_err(|e| config_err(path, k, &e))?;
                }
                "speech_volume" | "song_volume" | "ding_volume" => {
                    c.set_volume(k, val).map_err(|e| config_err(path, k, &e))?;
                }
                "speech_timeout_secs" => {
                    c.speech_timeout_secs = val
                        .as_u64()
                        .filter(|n| *n >= 1)
                        .ok_or_else(|| "must be a whole number of seconds >= 1".to_string())
                        .map_err(|e| config_err(path, k, &e))?;
                }
                _ => {
                    c.extra.insert(k.clone(), val.clone());
                }
            }
        }
        Ok(c)
    }

    fn set_opt_string(&mut self, key: &str, val: &Value) -> Result<(), String> {
        let v = match val {
            Value::Null => None,
            Value::String(s) => Some(s.clone()),
            _ => return Err("must be a string or null".into()),
        };
        match key {
            "voice" => self.voice = v,
            "model" => self.model = v,
            "song" => self.song = v,
            "song_library" => self.song_library = v,
            _ => unreachable!(),
        }
        Ok(())
    }

    fn set_volume(&mut self, key: &str, val: &Value) -> Result<(), String> {
        let n = val
            .as_u64()
            .filter(|n| *n <= 100)
            .ok_or_else(|| "must be a whole number from 0 to 100".to_string())?;
        match key {
            "speech_volume" => self.speech_volume = n,
            "song_volume" => self.song_volume = n,
            "ding_volume" => self.ding_volume = n,
            _ => unreachable!(),
        }
        Ok(())
    }

    /// Apply a `key value` pair (CLI `config set` and the interactive menu).
    /// Empty string (or `null`/`none`) clears the string keys.
    pub fn apply(&mut self, key: &str, value: &str) -> Result<(), String> {
        match key {
            "voice" | "model" | "song" | "song_library" => {
                let clear = matches!(value, "" | "null" | "none");
                let v = if clear { None } else { Some(value.to_string()) };
                match key {
                    "voice" => self.voice = v,
                    "model" => self.model = v,
                    "song" => self.song = v,
                    _ => self.song_library = v,
                }
                Ok(())
            }
            "ding" => match value.trim().to_ascii_lowercase().as_str() {
                "true" | "1" | "yes" | "on" => {
                    self.ding = true;
                    Ok(())
                }
                "false" | "0" | "no" | "off" => {
                    self.ding = false;
                    Ok(())
                }
                _ => Err(format!(
                    "invalid value '{value}' for ding; use true or false"
                )),
            },
            "speech_volume" | "song_volume" | "ding_volume" => {
                let n: u64 = value.trim().parse().map_err(|_| {
                    format!("invalid value '{value}' for {key}; use a number 0-100")
                })?;
                if n > 100 {
                    return Err(format!(
                        "invalid value '{value}' for {key}; use a number 0-100"
                    ));
                }
                match key {
                    "speech_volume" => self.speech_volume = n,
                    "song_volume" => self.song_volume = n,
                    _ => self.ding_volume = n,
                }
                Ok(())
            }
            "speech_timeout_secs" => {
                let n: u64 = value.trim().parse().map_err(|_| {
                    format!("invalid value '{value}' for speech_timeout_secs; use seconds >= 1")
                })?;
                if n < 1 {
                    return Err(format!(
                        "invalid value '{value}' for speech_timeout_secs; use seconds >= 1"
                    ));
                }
                self.speech_timeout_secs = n;
                Ok(())
            }
            _ => Err(format!(
                "unknown config key '{key}'; known keys: voice, model, song, song_library, ding, \
                 speech_volume, song_volume, ding_volume, speech_timeout_secs"
            )),
        }
    }

    /// The full config as a JSON object: known keys + preserved unknown keys.
    pub fn to_value(&self) -> Value {
        let mut obj = Map::new();
        obj.insert("voice".into(), opt_str(&self.voice));
        obj.insert("model".into(), opt_str(&self.model));
        obj.insert("song".into(), opt_str(&self.song));
        obj.insert("song_library".into(), opt_str(&self.song_library));
        obj.insert("ding".into(), Value::Bool(self.ding));
        obj.insert("speech_volume".into(), Value::from(self.speech_volume));
        obj.insert("song_volume".into(), Value::from(self.song_volume));
        obj.insert("ding_volume".into(), Value::from(self.ding_volume));
        obj.insert(
            "speech_timeout_secs".into(),
            Value::from(self.speech_timeout_secs),
        );
        for (k, v) in &self.extra {
            obj.insert(k.clone(), v.clone());
        }
        Value::Object(obj)
    }

    /// Save to the config path (atomic: temp file + rename).
    pub fn save(&self) -> Result<(), String> {
        self.save_to(&config_path()?)
    }

    /// Save to `path` atomically: write `path.json.tmp-<pid>` in the same
    /// directory, then rename over `path`.
    pub fn save_to(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)
                .map_err(|e| format!("config: cannot create {}: {e}", parent.display()))?;
        }
        // Never overwrite the file with empty content: a serialization
        // failure is an error, not an empty save.
        let mut text = serde_json::to_string_pretty(&self.to_value())
            .map_err(|e| format!("config: cannot serialize config: {e}"))?;
        text.push('\n');
        let tmp = path.with_extension(format!("json.tmp-{}", std::process::id()));
        fs::write(&tmp, text)
            .map_err(|e| format!("config: cannot write {}: {e}", tmp.display()))?;
        fs::rename(&tmp, path)
            .map_err(|e| format!("config: cannot replace {}: {e}", path.display()))?;
        Ok(())
    }
}

fn config_err(path: &Path, key: &str, msg: &str) -> String {
    format!("config: {}: key '{key}' {msg}", path.display())
}

fn opt_str(v: &Option<String>) -> Value {
    match v {
        Some(s) => Value::String(s.clone()),
        None => Value::Null,
    }
}

/// Expand a leading `~` (or `~/rest`) to `home`; anything else passes
/// through unchanged. A bare `~` (no path separator) is the home itself.
pub fn expand_tilde(spec: &str, home: &Path) -> PathBuf {
    match spec.strip_prefix("~/").or_else(|| spec.strip_prefix("~\\")) {
        Some(rest) => home.join(rest),
        None if spec == "~" => home.to_path_buf(),
        None => PathBuf::from(spec),
    }
}

/// Directory `--song`/`song` names are resolved against: the config
/// `song_library` (`~` expanded) when set, else `~/Music/announce-songs`.
pub fn effective_song_library(cfg: Option<&str>, home: &Path) -> PathBuf {
    match cfg.map(str::trim).filter(|s| !s.is_empty()) {
        Some(spec) => expand_tilde(spec, home),
        None => home.join("Music").join("announce-songs"),
    }
}

/// Effective TTS model: CLI/param override, then `DASHSCOPE_TTS_MODEL`, then
/// the config `model`, then the default. Pure (env is passed in) so doctor
/// and speak share one resolution and tests stay hermetic.
pub fn effective_tts_model(
    cli: Option<&str>,
    cfg_model: Option<&str>,
    env: Option<&str>,
) -> String {
    for candidate in [cli, env] {
        if let Some(v) = candidate.map(str::trim)
            && !v.is_empty()
        {
            return v.to_string();
        }
    }
    cfg_model
        .map(str::to_string)
        .unwrap_or_else(|| DEFAULT_TTS_MODEL.to_string())
}

/// Effective voice id: CLI/MCP param, then config `voice`, then the default
/// for `model`.
/// Values are trimmed; empty/whitespace values count as unset and fall
/// through (an empty voice id would produce an invalid TTS request).
pub fn effective_voice_id(cli: Option<&str>, cfg_voice: Option<&str>, model: &str) -> String {
    for candidate in [cli, cfg_voice] {
        if let Some(v) = candidate.map(str::trim)
            && !v.is_empty()
        {
            return v.to_string();
        }
    }
    default_voice(model).to_string()
}

/// True when `id` is in the verified voice list for the default model.
pub fn is_known_voice(id: &str) -> bool {
    known_voice(id).is_some()
}

fn known_voice(id: &str) -> Option<&'static str> {
    let name = id.strip_suffix(VOICE_SUFFIX).unwrap_or(id);
    KNOWN_VOICES
        .iter()
        .find(|v| v.eq_ignore_ascii_case(name))
        .copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "announce-cfg-test-{}-{tag}.json",
            std::process::id()
        ))
    }

    #[test]
    fn missing_file_is_defaults() {
        let p = tmp("missing");
        let _ = fs::remove_file(&p);
        let c = Config::load_from(&p).unwrap();
        assert_eq!(c, Config::default());
        assert!(c.voice.is_none());
        assert!(c.ding);
        assert_eq!(c.speech_volume, 100);
        assert_eq!(c.speech_timeout_secs, 120);
    }

    #[test]
    fn parses_known_and_preserves_unknown_keys() {
        let p = tmp("unknown");
        fs::write(
            &p,
            r#"{"voice":"Ethan","ding":false,"song_volume":30,"my_custom":"keep me","nested":{"a":1}}"#,
        )
        .unwrap();
        let c = Config::load_from(&p).unwrap();
        assert_eq!(c.voice.as_deref(), Some("Ethan"));
        assert!(!c.ding);
        assert_eq!(c.song_volume, 30);
        assert_eq!(
            c.extra.get("my_custom"),
            Some(&Value::String("keep me".into()))
        );
        assert_eq!(c.extra.get("nested"), Some(&serde_json::json!({"a":1})));

        // roundtrip: unknown keys survive a save
        c.save_to(&p).unwrap();
        let text = fs::read_to_string(&p).unwrap();
        assert!(text.contains("keep me"), "{text}");
        assert!(text.contains("\"nested\""), "{text}");
        assert!(text.contains("\"ding\": false"), "{text}");
        fs::remove_file(&p).unwrap();
    }

    #[test]
    fn malformed_json_error_names_the_file() {
        let p = tmp("bad-json");
        fs::write(&p, "{not json").unwrap();
        let err = Config::load_from(&p).unwrap_err();
        assert!(err.contains(&p.display().to_string()), "{err}");
        assert!(err.contains("not valid JSON"), "{err}");
        fs::remove_file(&p).unwrap();
    }

    #[test]
    fn out_of_range_value_error_names_file_and_key() {
        for (body, key) in [
            (r#"{"speech_volume": 101}"#, "speech_volume"),
            (r#"{"ding_volume": -1}"#, "ding_volume"),
            (r#"{"speech_timeout_secs": 0}"#, "speech_timeout_secs"),
            (r#"{"ding": "yes"}"#, "ding"),
            (r#"{"voice": 5}"#, "voice"),
        ] {
            let p = tmp("range");
            fs::write(&p, body).unwrap();
            let err = Config::load_from(&p).unwrap_err();
            assert!(err.contains(&p.display().to_string()), "{err}");
            assert!(err.contains(&format!("'{key}'")), "{err}");
            fs::remove_file(&p).unwrap();
        }
    }

    #[test]
    fn atomic_save_replaces_file_and_creates_dirs() {
        let dir = std::env::temp_dir().join(format!("announce-cfg-dir-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let p = dir.join("sub").join("config.json");
        let mut c = Config::default();
        c.apply("voice", "Cherry").unwrap();
        c.save_to(&p).unwrap();
        assert!(p.is_file());
        assert_eq!(
            Config::load_from(&p).unwrap().voice.as_deref(),
            Some("Cherry")
        );
        // no temp leftovers
        let leftovers: Vec<_> = fs::read_dir(p.parent().unwrap())
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().contains(".tmp-"))
            .collect();
        assert!(leftovers.is_empty());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn apply_validates_and_clears() {
        let mut c = Config::default();
        assert!(c.apply("speech_volume", "101").is_err());
        assert!(c.apply("ding", "maybe").is_err());
        assert!(c.apply("speech_timeout_secs", "0").is_err());
        assert!(c.apply("nope", "1").is_err());
        c.apply("song_volume", "42").unwrap();
        assert_eq!(c.song_volume, 42);
        c.apply("ding", "false").unwrap();
        assert!(!c.ding);
        c.apply("voice", "Ethan").unwrap();
        c.apply("voice", "").unwrap();
        assert!(c.voice.is_none());
    }

    #[test]
    fn song_library_key_parses_clears_and_defaults() {
        let p = tmp("songlib");
        fs::write(&p, r#"{"song_library":"~/my-songs"}"#).unwrap();
        let c = Config::load_from(&p).unwrap();
        assert_eq!(c.song_library.as_deref(), Some("~/my-songs"));
        // null clears, like the other string keys
        fs::write(&p, r#"{"song_library":null}"#).unwrap();
        assert!(Config::load_from(&p).unwrap().song_library.is_none());
        // non-string is rejected with the file + key named
        fs::write(&p, r#"{"song_library":7}"#).unwrap();
        let err = Config::load_from(&p).unwrap_err();
        assert!(err.contains("'song_library'"), "{err}");
        // config set / clear round trip
        let mut c = Config::default();
        c.apply("song_library", "~/songs").unwrap();
        assert_eq!(c.song_library.as_deref(), Some("~/songs"));
        c.apply("song_library", "").unwrap();
        assert!(c.song_library.is_none());
        fs::remove_file(&p).ok();
    }

    #[test]
    fn expand_tilde_and_default_library() {
        let home = Path::new("/home/tester");
        assert_eq!(
            expand_tilde("~/songs", home),
            PathBuf::from("/home/tester/songs")
        );
        assert_eq!(expand_tilde("~", home), PathBuf::from("/home/tester"));
        assert_eq!(expand_tilde("/abs/path", home), PathBuf::from("/abs/path"));
        assert_eq!(expand_tilde("relative", home), PathBuf::from("relative"));
        // mid-string ~ is literal (not a home reference)
        assert_eq!(expand_tilde("a~b", home), PathBuf::from("a~b"));

        // config value wins, ~ expanded
        assert_eq!(
            effective_song_library(Some("~/lib"), home),
            PathBuf::from("/home/tester/lib")
        );
        // blank/whitespace falls back to the default
        assert_eq!(
            effective_song_library(Some("  "), home),
            PathBuf::from("/home/tester/Music/announce-songs")
        );
        // default under $HOME
        assert_eq!(
            effective_song_library(None, home),
            PathBuf::from("/home/tester/Music/announce-songs")
        );
    }

    #[test]
    fn model_resolution_precedence_cli_env_config_default() {
        assert_eq!(effective_tts_model(None, None, None), DEFAULT_TTS_MODEL);
        assert_eq!(
            effective_tts_model(Some("m-cli"), Some("m-cfg"), Some("m-env")),
            "m-cli"
        );
        assert_eq!(
            effective_tts_model(None, Some("m-cfg"), Some("m-env")),
            "m-env"
        );
        assert_eq!(effective_tts_model(None, Some("m-cfg"), None), "m-cfg");
        // empty/blank values fall through to the next layer
        assert_eq!(
            effective_tts_model(Some("  "), Some("m-cfg"), Some(" ")),
            "m-cfg"
        );
    }

    #[test]
    fn voice_resolution_and_known_list() {
        let voice = |cli, cfg| effective_voice_id(cli, cfg, DEFAULT_TTS_MODEL);
        assert_eq!(voice(None, None), "Ava");
        assert_eq!(voice(Some("Emily"), Some("Ava")), "Emily");
        assert_eq!(voice(None, Some("Emily")), "Emily");
        assert!(is_known_voice("ava"));
        assert!(is_known_voice("Ava_v3.1"));
        assert!(!is_known_voice("Cherry"));
        // whitespace voice ids are trimmed, not passed through verbatim
        assert_eq!(voice(Some("  Emily  "), None), "Emily");
        // Regression (PR #1): an empty/blank voice id must count as unset and
        // fall through — it used to override the default with an invalid
        // empty TTS voice.
        assert_eq!(voice(Some("   "), Some("Emily")), "Emily");
        assert_eq!(voice(Some(""), None), "Ava");
        assert_eq!(voice(None, Some(" ")), "Ava");
        // A config that pins the previous model keeps that model's voice.
        assert_eq!(effective_voice_id(None, None, "qwen3-omni-flash"), "Cherry");
        // The plus model has no Ava, so it gets one of its own voices.
        assert_eq!(
            effective_voice_id(None, None, "qwen-audio-3.1-tts-plus"),
            "longanhuan_v3.1"
        );
    }

    #[test]
    fn wire_voice_adds_the_suffix_only_for_known_default_model_voices() {
        for id in ["Ava", "ava", "Ava_v3.1"] {
            assert_eq!(wire_voice(DEFAULT_TTS_MODEL, id), "Ava_v3.1");
        }
        assert_eq!(wire_voice(DEFAULT_TTS_MODEL, "longanhuan_v3.1"), "longanhuan_v3.1");
        assert_eq!(wire_voice("qwen3-omni-flash", "Cherry"), "Cherry");
        assert_eq!(wire_voice("qwen-audio-3.1-tts-plus", "Ava"), "Ava");
    }

    #[test]
    fn speech_synthesizer_models_are_recognised() {
        assert!(is_speech_synthesizer_model(DEFAULT_TTS_MODEL));
        assert!(is_speech_synthesizer_model("qwen-audio-3.1-tts-plus"));
        for other in ["qwen3-omni-flash", "qwen3-tts-flash", "qwen-audio-3.1-tts-next"] {
            assert!(!is_speech_synthesizer_model(other), "{other}");
        }
    }

    #[test]
    fn save_to_never_writes_an_empty_or_unparseable_file() {
        // Defensive invariant for PR #1 finding: save_to must fail (not
        // truncate the config to empty) if serialization ever fails. In
        // practice serde_json::Value serialization is total, so the test
        // pins the observable invariant: a saved file is always non-empty,
        // newline-terminated valid JSON that loads back equal.
        let p = tmp("save-invariant");
        let mut c = Config::default();
        c.apply("voice", "Cherry").unwrap();
        c.apply("ding", "false").unwrap();
        c.extra.insert("weird".into(), serde_json::json!({"a": [1, 2]}));
        c.save_to(&p).unwrap();
        let text = fs::read_to_string(&p).unwrap();
        assert!(!text.trim().is_empty(), "save wrote an empty file");
        assert!(text.ends_with('\n'), "save did not terminate with a newline");
        let reloaded = Config::load_from(&p).unwrap();
        assert_eq!(reloaded, c);
        fs::remove_file(&p).unwrap();
    }
}
