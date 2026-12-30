//! `announce mcp` — MCP stdio server mode.
//!
//! Newline-delimited JSON-RPC 2.0 on stdin/stdout. Diagnostics go to stderr
//! only; stdout carries nothing but JSON-RPC replies. Supported methods:
//! initialize, notifications/initialized (no reply), ping, tools/list,
//! tools/call. Unknown methods → -32601; unparseable lines → -32700.

use std::io::{BufRead, Write};

use serde_json::{Map, Value, json};

use crate::{AnnounceOpts, PageTarget, RealEffects, run_announcement, stop_playback, themes};

const PROTOCOL_VERSION: &str = "2024-11-05";
const SERVER_NAME: &str = "announce";
const TOOL_NAME: &str = "announce";
const STOP_TOOL_NAME: &str = "stop";
const THEMES_TOOL_NAME: &str = "list_themes";

/// One announce tool definition (name, description, JSON-schema input).
fn tool_definition() -> Value {
    let theme_names: Vec<&str> = themes::THEMES.iter().map(|(name, _)| *name).collect();
    json!({
        "name": TOOL_NAME,
        "description": "Show a message on a freshly opened announcement page in the browser: give the text and, if you like, a theme. Optionally speak it with Alibaba TTS.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "text": {
                    "type": "string",
                    "description": "Message to show on the page"
                },
                "theme": {
                    "type": "string",
                    "enum": theme_names,
                    "description": "Look of the page. Call list_themes for a description of each. Default: celebration."
                },
                "voice": {
                    "type": "boolean",
                    "default": false,
                    "description": "Also speak it with Alibaba TTS"
                },
                "voice_id": {
                    "type": "string",
                    "description": "TTS voice id for this call (overrides the config voice). Verified voices, American: Ava (default), Abby, Annie, Beth, Betty, Cally, Cindy, Donna, Andy, Brian, David; British: Emily, Luna, Eric, Luca. Unlisted ids are accepted with a warning. Does not turn speech on by itself — pair with voice=true."
                },
                "song": {
                    "type": "string",
                    "description": "Background song: name (substring match in the configured song library) or absolute .mp3 path (must live under the library when it is configured; always accepted when it is missing). Overrides the config song. An invalid song fails the call before any page opens."
                },
                "background": {
                    "type": "string",
                    "description": "Older alternative to theme. Animated CSS background: one of aurora, starfield, bubbles, crt, confetti, pulse-grid, plasma, sunburst, waves, embers, milady (or 1-11). Not used with theme or profile."
                },
                "profile": {
                    "type": "string",
                    "enum": ["danger", "celebration", "bubbles", "hourglass", "clock", "split-flap", "melt", "milady"],
                    "description": "Older alternative to theme. Show a built-in profile page instead of the generated announcement page: danger (flames, alarm), celebration (fireworks), bubbles (iridescent floating bubbles), hourglass (sand hourglass), clock (ticking clock), split-flap (split-flap display), melt (melting clock), milady (pixel portrait, speech bubble). Omit for the generated page."
                }
            },
            "required": ["text"]
        }
    })
}

/// The no-argument `stop` tool definition: end any playback started by
/// announce (song via afplay, streamed voice via ffplay).
fn stop_tool_definition() -> Value {
    json!({
        "name": STOP_TOOL_NAME,
        "description": "Stop announce playback (background song or streamed voice) by terminating its player processes.",
        "inputSchema": {
            "type": "object",
            "properties": {},
            "required": []
        }
    })
}

/// The no-argument `list_themes` tool definition.
fn themes_tool_definition() -> Value {
    json!({
        "name": THEMES_TOOL_NAME,
        "description": "List the themes the announce tool can show, with a short description of each. Opens nothing.",
        "inputSchema": {
            "type": "object",
            "properties": {},
            "required": []
        }
    })
}

fn initialize_result() -> Value {
    json!({
        "protocolVersion": PROTOCOL_VERSION,
        "capabilities": { "tools": {} },
        "serverInfo": {
            "name": SERVER_NAME,
            "version": env!("CARGO_PKG_VERSION")
        }
    })
}

fn error_reply(id: Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

fn result_reply(id: Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

/// Handle one parsed JSON-RPC message.
///
/// * `Err(reply)` — a reply must be written (result or error).
/// * `Ok(None)` — a notification (no `id`): consumed silently.
/// * `Ok(Some(_))` — malformed request that cannot be answered meaningfully
///   (e.g. an array batch or a non-object): also consumed silently.
pub fn handle_message(msg: &Value) -> Result<Option<Value>, Value> {
    let Some(obj) = msg.as_object() else {
        return Ok(None);
    };
    let Some(method) = obj.get("method").and_then(Value::as_str) else {
        return Ok(None);
    };
    let id = obj.get("id").cloned().unwrap_or(Value::Null);
    let is_notification = !obj.contains_key("id");

    if is_notification {
        // notifications/initialized and any other notification: no reply ever.
        return Ok(None);
    }

    match method {
        "initialize" => Err(result_reply(id, initialize_result())),
        "ping" => Err(result_reply(id, json!({}))),
        "tools/list" => Err(result_reply(
            id,
            json!({ "tools": [
                tool_definition(),
                stop_tool_definition(),
                themes_tool_definition()
            ] }),
        )),
        "tools/call" => match handle_tools_call(obj.get("params")) {
            Ok(result) => Err(result_reply(id, result)),
            Err((code, message)) => Err(error_reply(id, code, &message)),
        },
        _ => Err(error_reply(
            id,
            -32601,
            &format!("Method not found: {method}"),
        )),
    }
}

/// Handle one line of stdin: parse → dispatch → Some(reply) or None (silent).
pub fn handle_line(line: &str) -> Option<Value> {
    if line.trim().is_empty() {
        return None;
    }
    let msg: Value = match serde_json::from_str(line) {
        Ok(v) => v,
        Err(_) => return Some(error_reply(Value::Null, -32700, "Parse error")),
    };
    handle_message(&msg).err()
}

/// tools/call for the `announce`, `stop` and `list_themes` tools.
///
/// Ok(result) → successful or tool-level-failed call result;
/// Err((code, message)) → JSON-RPC protocol error (invalid params).
fn handle_tools_call(params: Option<&Value>) -> Result<Value, (i64, String)> {
    let name = params
        .and_then(|p| p.get("name"))
        .and_then(Value::as_str)
        .unwrap_or("");

    match name {
        TOOL_NAME => handle_announce_call(params),
        STOP_TOOL_NAME => {
            let msg = stop_playback();
            Ok(json!({
                "content": [{ "type": "text", "text": msg }],
                "isError": false
            }))
        }
        THEMES_TOOL_NAME => Ok(json!({
            "content": [{ "type": "text", "text": themes::listing() }],
            "isError": false
        })),
        _ => Ok(json!({
            "content": [{ "type": "text", "text": format!("unknown tool: {name}") }],
            "isError": true
        })),
    }
}

/// The existing `announce` tool: run the audio-first announcement (prepare
/// speech + resolve song first, then ding + open + play; `danger` opens at
/// once and streams).
fn handle_announce_call(params: Option<&Value>) -> Result<Value, (i64, String)> {
    let Some(args) = params
        .and_then(|p| p.get("arguments"))
        .and_then(Value::as_object)
        .map(Map::to_owned)
    else {
        return Err((-32602, "Invalid params: arguments object required".into()));
    };

    let Some(text) = args.get("text").and_then(Value::as_str) else {
        return Err((-32602, "Invalid params: text (string) is required".into()));
    };
    let _ = text;
    // Type validation only — values are re-extracted in announce_with_config.
    let _voice = match args.get("voice") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(_) => {
            return Err((-32602, "Invalid params: voice must be a boolean".into()));
        }
    };
    let _background = match args.get("background") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s.as_str()),
        Some(_) => {
            return Err((-32602, "Invalid params: background must be a string".into()));
        }
    };

    let _profile = match args.get("profile") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s.as_str()),
        Some(_) => {
            return Err((-32602, "Invalid params: profile must be a string".into()));
        }
    };

    let theme = match args.get("theme") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s.as_str()),
        Some(_) => {
            return Err((-32602, "Invalid params: theme must be a string".into()));
        }
    };

    let _voice_id = match args.get("voice_id") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s.as_str()),
        Some(_) => {
            return Err((-32602, "Invalid params: voice_id must be a string".into()));
        }
    };

    let _song_param = match args.get("song") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s.as_str()),
        Some(_) => {
            return Err((-32602, "Invalid params: song must be a string".into()));
        }
    };

    let profile = args.get("profile").and_then(Value::as_str);
    let background = args.get("background").and_then(Value::as_str);
    if profile.is_some() && background.is_some() {
        return Err((
            -32602,
            "Invalid params: background cannot be combined with profile".into(),
        ));
    }
    if theme.is_some() && (profile.is_some() || background.is_some()) {
        return Err((
            -32602,
            "Invalid params: theme cannot be combined with profile or background".into(),
        ));
    }

    // Tool-level failures from here on (config, song) are reported as
    // isError results — they are call failures, not protocol errors.
    // Config load happens BEFORE any side effect: a broken config file
    // fails the call without opening anything. Song resolution + the run
    // itself live in `announce_with_config` (split out so tests can pass a
    // `Config` directly instead of mutating process env, which is racy and
    // `unsafe` across threads).
    let cfg = match crate::config::Config::load() {
        Ok(c) => c,
        Err(e) => return Ok(tool_error(e)),
    };
    Ok(announce_with_config(&args, &cfg, &mut RealEffects))
}

fn tool_error(msg: String) -> Value {
    json!({ "content": [{ "type": "text", "text": msg }], "isError": true })
}

/// Song resolution + announcement run for an already-validated argument
/// object and an already-loaded config. Returns the tool result Value.
fn announce_with_config(
    args: &Map<String, Value>,
    cfg: &crate::config::Config,
    effects: &mut dyn crate::Effects,
) -> Value {
    let text = args.get("text").and_then(Value::as_str).unwrap_or_default();
    let voice = args.get("voice").and_then(Value::as_bool).unwrap_or(false);
    // The page needs the background's CSS, not its name. A bad name fails the
    // call before anything opens.
    let background = match args.get("background").and_then(Value::as_str) {
        Some(spec) => match crate::backgrounds::resolve(spec) {
            Ok(css) => Some(css),
            Err(e) => return tool_error(e),
        },
        None => None,
    };
    let profile = args.get("profile").and_then(Value::as_str);
    let (profile, background) = match args.get("theme").and_then(Value::as_str) {
        Some(spec) => match themes::resolve(spec) {
            Ok(themes::Theme::Profile(name)) => (Some(name), None),
            Ok(themes::Theme::Background(css)) => (None, Some(css)),
            Err(e) => return tool_error(e),
        },
        None => (profile, background),
    };
    let voice_id = args.get("voice_id").and_then(Value::as_str);
    let song_param = args.get("song").and_then(Value::as_str);

    let song_spec = song_param.map(str::to_string).or_else(|| cfg.song.clone());
    let song_path = match song_spec.as_deref() {
        Some(s) => {
            match crate::song_library_dir(cfg).and_then(|lib| crate::resolve_song(s, &lib)) {
                Ok(p) => Some(p),
                Err(e) => return tool_error(e),
            }
        }
        None => None,
    };
    let opts = AnnounceOpts::resolve(voice, voice_id, cfg);
    let target = match profile {
        Some(name) => PageTarget::Profile { name },
        None => PageTarget::Celebrate { background },
    };

    match run_announcement(effects, text, target, song_path.as_deref(), &opts) {
        Ok(url) => json!({
            "content": [{ "type": "text", "text": url }],
            "isError": false
        }),
        Err(e) => tool_error(e),
    }
}

/// Serve MCP over stdin/stdout until stdin closes. Always exit 0 (a clean
/// EOF shutdown is success; per-line errors were already reported inline).
pub fn run() -> i32 {
    let stdin = std::io::stdin();
    let mut out = std::io::stdout();
    eprintln!("announce mcp: serving on stdio");
    for line in stdin.lock().lines() {
        let line = match line {
            Ok(l) => l,
            Err(e) => {
                eprintln!("announce mcp: stdin read error: {e}");
                break;
            }
        };
        if let Some(reply) = handle_line(&line) {
            let mut rendered = reply.to_string();
            rendered.push('\n');
            if out.write_all(rendered.as_bytes()).is_err() {
                break;
            }
            let _ = out.flush();
        }
    }
    0
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::*;

    fn req(id: Value, method: &str, params: Value) -> Value {
        json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })
    }

    #[test]
    fn initialize_replies_with_protocol_capabilities_and_version() {
        let reply =
            handle_line(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#).unwrap();
        assert_eq!(reply["jsonrpc"], "2.0");
        assert_eq!(reply["id"], 1);
        let result = &reply["result"];
        assert_eq!(result["protocolVersion"], "2024-11-05");
        assert_eq!(result["capabilities"]["tools"], json!({}));
        assert_eq!(result["serverInfo"]["name"], "announce");
        assert_eq!(result["serverInfo"]["version"], env!("CARGO_PKG_VERSION"));
    }

    #[test]
    fn initialized_notification_gets_no_reply() {
        assert!(handle_line(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#).is_none());
    }

    #[test]
    fn ping_replies_empty_result() {
        let reply = handle_line(r#"{"jsonrpc":"2.0","id":"p","method":"ping"}"#).unwrap();
        assert_eq!(reply["id"], "p");
        assert_eq!(reply["result"], json!({}));
    }

    #[test]
    fn tools_list_lists_announce_and_stop_tools() {
        let reply = handle_line(r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#).unwrap();
        let tools = reply["result"]["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 3);
        assert_eq!(tools[2]["name"], "list_themes");
        assert_eq!(tools[0]["name"], "announce");
        let schema = &tools[0]["inputSchema"];
        assert_eq!(schema["type"], "object");
        assert_eq!(schema["properties"]["text"]["type"], "string");
        assert_eq!(schema["properties"]["voice"]["type"], "boolean");
        assert_eq!(schema["properties"]["voice"]["default"], false);
        assert_eq!(schema["properties"]["voice_id"]["type"], "string");
        assert_eq!(schema["properties"]["song"]["type"], "string");
        assert_eq!(schema["properties"]["background"]["type"], "string");
        assert_eq!(schema["required"], json!(["text"]));
        // stop: no-argument tool
        assert_eq!(tools[1]["name"], "stop");
        let stop_schema = &tools[1]["inputSchema"];
        assert_eq!(stop_schema["type"], "object");
        assert_eq!(stop_schema["properties"], json!({}));
        assert_eq!(stop_schema["required"], json!([]));
    }

    #[test]
    fn tools_call_stop_replies_with_stop_message() {
        // No real playback is started here: with no registry file present the
        // shared stop path reports "nothing playing".
        let _ = std::fs::remove_file(crate::pid_file());
        let reply = handle_line(
            &req(
                Value::from(7),
                "tools/call",
                json!({"name":"stop","arguments":{}}),
            )
            .to_string(),
        )
        .unwrap();
        assert_eq!(reply["result"]["isError"], false);
        let text = reply["result"]["content"][0]["text"].as_str().unwrap();
        assert!(
            text == "nothing playing" || text.starts_with("stopped "),
            "{text}"
        );
    }

    #[test]
    fn unknown_method_is_method_not_found() {
        let reply = handle_line(r#"{"jsonrpc":"2.0","id":3,"method":"resources/list"}"#).unwrap();
        assert_eq!(reply["error"]["code"], -32601);
        assert!(
            reply["error"]["message"]
                .as_str()
                .unwrap()
                .contains("resources/list")
        );
        assert!(reply.get("result").is_none());
    }

    #[test]
    fn parse_error_returns_32700_with_null_id() {
        let reply = handle_line("{not json").unwrap();
        assert_eq!(reply["error"]["code"], -32700);
        assert_eq!(reply["id"], Value::Null);
    }

    #[test]
    fn blank_lines_are_ignored() {
        assert!(handle_line("").is_none());
        assert!(handle_line("   ").is_none());
    }

    #[test]
    fn tools_call_missing_text_is_invalid_params() {
        let reply = handle_line(
            &req(
                Value::from(4),
                "tools/call",
                json!({"name":"announce","arguments":{}}),
            )
            .to_string(),
        )
        .unwrap();
        assert_eq!(reply["error"]["code"], -32602);
    }

    #[test]
    fn tools_call_unknown_tool_is_tool_level_error_result() {
        let reply = handle_line(
            &req(
                Value::from(5),
                "tools/call",
                json!({"name":"nope","arguments":{"text":"x"}}),
            )
            .to_string(),
        )
        .unwrap();
        assert_eq!(reply["result"]["isError"], true);
        assert!(
            reply["result"]["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("unknown tool")
        );
    }

    #[test]
    fn tools_call_bad_voice_type_is_invalid_params() {
        // voice=true is not forced through the live announce path here: the
        // invalid-params check fires before any page/browser/voice work.
        let reply = handle_line(
            &req(
                Value::from(6),
                "tools/call",
                json!({"name":"announce","arguments":{"text":"x","voice":"yes"}}),
            )
            .to_string(),
        )
        .unwrap();
        assert_eq!(reply["error"]["code"], -32602);
    }

    #[test]
    fn non_object_messages_are_silently_dropped() {
        assert!(handle_line("[1,2,3]").is_none());
        assert!(handle_line("42").is_none());
    }

    #[test]
    fn tools_call_bad_voice_id_or_song_type_is_invalid_params() {
        // Type validation fires BEFORE config load, so no config (or env)
        // setup is needed here.
        for prop in ["voice_id", "song"] {
            let mut params = json!({"name":"announce","arguments":{"text":"x"}});
            params["arguments"][prop] = json!(7);
            let reply =
                handle_line(&req(Value::from(12), "tools/call", params).to_string()).unwrap();
            assert_eq!(reply["error"]["code"], -32602, "{prop}");
        }
    }

    #[test]
    fn announce_with_config_invalid_song_is_tool_error_before_any_page_side_effect() {
        // Drive the split path with an explicit default config — no env
        // mutation, no reading the real ~/.config. An invalid song fails
        // with an isError result BEFORE any page is staged or opened.
        struct NoEffects {
            events: Vec<&'static str>,
        }
        impl crate::Effects for NoEffects {
            fn page_url(
                &mut self,
                _target: crate::PageTarget,
                _text: &str,
            ) -> Result<(String, String), String> {
                self.events.push("page_url");
                Ok((String::new(), String::new()))
            }
            fn ding(&mut self, _volume_pct: u64) {
                self.events.push("ding");
            }
            fn open_page(&mut self, _url: &str) -> Result<(), String> {
                self.events.push("open_page");
                Ok(())
            }
            fn start_song(&mut self, _path: &std::path::Path, _volume_pct: u64) {
                self.events.push("start_song");
            }
            fn prepare_speech(
                &mut self,
                _text: &str,
                _opts: &crate::AnnounceOpts,
            ) -> Result<PathBuf, String> {
                self.events.push("prepare_speech");
                Ok(PathBuf::new())
            }
            fn play_prepared(&mut self, _path: &Path, _volume_pct: u64) -> Result<(), String> {
                self.events.push("play_prepared");
                Ok(())
            }
            fn stream_speech(
                &mut self,
                _text: &str,
                _opts: &crate::AnnounceOpts,
            ) -> Result<(), String> {
                self.events.push("stream_speech");
                Ok(())
            }
        }
        let mut effects = NoEffects { events: Vec::new() };
        let args = json!({"text":"x","song":"definitely-not-a-real-song"});
        let args = args.as_object().unwrap();
        let result = announce_with_config(args, &crate::config::Config::default(), &mut effects);
        assert_eq!(result["isError"], true);
        let text = result["content"][0]["text"].as_str().unwrap();
        assert!(
            text.contains("unknown song") || text.contains("cannot read song library"),
            "{text}"
        );
        // The claim in the test name, asserted: the song gate rejected the
        // call BEFORE any page, ding, speech, or song side effect ran.
        assert!(
            effects.events.is_empty(),
            "side effects observed: {:?}",
            effects.events
        );
    }
}

#[cfg(test)]
mod profile_tests {
    use super::*;

    #[test]
    fn announce_schema_offers_profile_enum() {
        let schema = tool_definition()["inputSchema"].clone();
        assert_eq!(schema["properties"]["profile"]["type"], "string");
        assert_eq!(
            schema["properties"]["profile"]["enum"],
            json!([
                "danger",
                "celebration",
                "bubbles",
                "hourglass",
                "clock",
                "split-flap",
                "melt",
                "milady"
            ])
        );
        assert_eq!(schema["required"], json!(["text"]));
    }

    #[test]
    fn profile_with_background_is_rejected_before_opening_anything() {
        let reply = handle_line(
            r#"{"jsonrpc":"2.0","id":9,"method":"tools/call","params":{"name":"announce","arguments":{"text":"x","profile":"danger","background":"aurora"}}}"#,
        )
        .unwrap();
        assert_eq!(reply["error"]["code"], -32602);
    }

    #[test]
    fn non_string_profile_is_invalid_params() {
        let reply = handle_line(
            r#"{"jsonrpc":"2.0","id":10,"method":"tools/call","params":{"name":"announce","arguments":{"text":"x","profile":true}}}"#,
        )
        .unwrap();
        assert_eq!(reply["error"]["code"], -32602);
    }

    /// Records the background each page was asked to show; opens nothing.
    #[derive(Default)]
    struct PageRecorder {
        backgrounds: Vec<Option<String>>,
        profiles: Vec<String>,
    }
    impl crate::Effects for PageRecorder {
        fn page_url(
            &mut self,
            target: crate::PageTarget,
            _text: &str,
        ) -> Result<(String, String), String> {
            match target {
                crate::PageTarget::Celebrate { background } => {
                    self.backgrounds.push(background.map(str::to_string));
                }
                crate::PageTarget::Profile { name } => self.profiles.push(name.to_string()),
            }
            Ok((String::new(), String::new()))
        }
        fn ding(&mut self, _volume_pct: u64) {}
        fn open_page(&mut self, _url: &str) -> Result<(), String> {
            Ok(())
        }
        fn start_song(&mut self, _path: &std::path::Path, _volume_pct: u64) {}
        fn prepare_speech(
            &mut self,
            _text: &str,
            _opts: &AnnounceOpts,
        ) -> Result<std::path::PathBuf, String> {
            Err("not used".into())
        }
        fn play_prepared(&mut self, _path: &std::path::Path, _pct: u64) -> Result<(), String> {
            Ok(())
        }
        fn stream_speech(&mut self, _text: &str, _opts: &AnnounceOpts) -> Result<(), String> {
            Ok(())
        }
    }

    fn announce_background(spec: &str) -> (Value, PageRecorder) {
        announce_with("background", spec)
    }

    fn announce_with(key: &str, spec: &str) -> (Value, PageRecorder) {
        let args = json!({ "text": "x", key: spec });
        let mut effects = PageRecorder::default();
        let result = announce_with_config(
            args.as_object().unwrap(),
            &crate::config::Config::default(),
            &mut effects,
        );
        (result, effects)
    }

    /// Regression: the MCP path once put the background's name into the page
    /// where its CSS belongs, so no background ever showed.
    #[test]
    fn background_name_or_number_reaches_the_page_as_css() {
        let css = crate::backgrounds::resolve("aurora").unwrap();
        for spec in ["aurora", "AURORA", "1"] {
            let (result, effects) = announce_background(spec);
            assert_eq!(result["isError"], false, "{spec}");
            assert_eq!(effects.backgrounds, vec![Some(css.to_string())], "{spec}");
        }
    }

    #[test]
    fn unknown_background_fails_before_any_page() {
        let (result, effects) = announce_background("nope");
        assert_eq!(result["isError"], true);
        let text = result["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("unknown background 'nope'"), "{text}");
        assert!(effects.backgrounds.is_empty());
    }

    #[test]
    fn every_listed_theme_opens_exactly_one_page() {
        for (name, _) in themes::THEMES {
            let (result, effects) = announce_with("theme", name);
            assert_eq!(result["isError"], false, "{name}");
            match themes::resolve(name).unwrap() {
                themes::Theme::Profile(profile) => {
                    assert_eq!(effects.profiles, vec![profile.to_string()], "{name}");
                    assert!(effects.backgrounds.is_empty(), "{name}");
                }
                themes::Theme::Background(css) => {
                    assert_eq!(effects.backgrounds, vec![Some(css.to_string())], "{name}");
                    assert!(effects.profiles.is_empty(), "{name}");
                }
            }
        }
    }

    #[test]
    fn unknown_theme_fails_before_any_page() {
        let (result, effects) = announce_with("theme", "nope");
        assert_eq!(result["isError"], true);
        assert!(effects.backgrounds.is_empty() && effects.profiles.is_empty());
    }

    #[test]
    fn theme_cannot_be_mixed_with_the_older_settings() {
        for other in ["profile", "background"] {
            let reply = handle_line(&format!(
                r#"{{"jsonrpc":"2.0","id":9,"method":"tools/call","params":{{"name":"announce","arguments":{{"text":"x","theme":"danger","{other}":"bubbles"}}}}}}"#
            ))
            .unwrap();
            assert_eq!(reply["error"]["code"], -32602, "{other}");
        }
    }

    #[test]
    fn list_themes_names_every_theme() {
        let reply = handle_line(
            r#"{"jsonrpc":"2.0","id":9,"method":"tools/call","params":{"name":"list_themes"}}"#,
        )
        .unwrap();
        let text = reply["result"]["content"][0]["text"].as_str().unwrap();
        assert_eq!(text.lines().count(), themes::THEMES.len());
        assert!(text.contains("bubbles-background: "));
    }
}
