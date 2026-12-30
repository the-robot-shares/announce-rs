use std::env;
use std::fs;
use std::io::{BufRead, BufReader, IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ExitCode, Stdio};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

mod backgrounds;
mod config;
mod doctor;
mod mcp;
mod themes;

/// Pop-open ding WAV, played (afplay, detached) every time a page opens.
/// Embedded at build time (`assets/ding.wav`) — no sidecar install step.
const DING_WAV_BYTES: &[u8] = include_bytes!("../assets/ding.wav");

/// Stdin-capable streaming player used for voice PCM. afplay cannot read
/// stdin, so streaming uses ffplay (raw PCM via pipe) with the buffered
/// WAV + afplay path kept as fallback. No new crate dependency.
const STREAM_PLAYER: &str = "ffplay";

/// Theme pages embedded at build time (`assets/pages/`), so a fresh clone
/// works without `~/Downloads/html-message-pages`. Each entry is
/// (filename, text); files are written byte-identically to a per-process
/// temp dir on first use. A page found in `~/Downloads/html-message-pages`
/// still takes precedence, keeping a customized setup in charge.
const EMBEDDED_PAGES: [(&str, &str); 8] = [
    ("danger.html", include_str!("../assets/pages/danger.html")),
    (
        "celebrate.html",
        include_str!("../assets/pages/celebrate.html"),
    ),
    ("bubbles.html", include_str!("../assets/pages/bubbles.html")),
    (
        "hourglass.html",
        include_str!("../assets/pages/hourglass.html"),
    ),
    ("clock.html", include_str!("../assets/pages/clock.html")),
    (
        "split-flap.html",
        include_str!("../assets/pages/split-flap.html"),
    ),
    ("melt.html", include_str!("../assets/pages/melt.html")),
    ("milady.html", include_str!("../assets/pages/milady.html")),
];

/// ffplay args: hide its window/stats, read raw 24 kHz mono 16-bit PCM from
/// stdin, at the given volume percent (ffplay `-volume`, 0-100).
fn player_args(volume_pct: u64) -> Vec<String> {
    [
        "-nostats",
        "-loglevel",
        "quiet",
        "-nodisp",
        "-autoexit",
        "-f",
        "s16le",
        "-ar",
        &TTS_SAMPLE_RATE.to_string(),
        "-ch_layout",
        "mono",
        "-volume",
        &volume_pct.to_string(),
        "-i",
        "pipe:0",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

/// Known demo profiles: (canonical name, filename keywords searched in the
/// profile dirs — the `~/Downloads/html-message-pages` override first, the
/// embedded `assets/pages` copies second). `celebration` maps to keyword
/// `celebrate` because that is how the backing file is actually named;
/// every other profile's keyword is its own name (backing file `<name>.html`).
const KNOWN_PROFILES: [(&str, [&str; 1]); 8] = [
    ("danger", ["danger"]),
    ("celebration", ["celebrate"]),
    ("bubbles", ["bubbles"]),
    ("hourglass", ["hourglass"]),
    ("clock", ["clock"]),
    ("split-flap", ["split-flap"]),
    ("melt", ["melt"]),
    ("milady", ["milady"]),
];

/// Resolved voice/audio settings for one announcement: CLI/MCP parameters
/// layered over the config file (param > env > config > default).
#[derive(Debug, Clone)]
pub struct AnnounceOpts {
    /// Speak at all (CLI `--voice` / MCP `voice`).
    pub voice: bool,
    /// Voice id (`--voice-id` / MCP `voice_id` > config `voice` > default).
    pub voice_id: String,
    pub model: String,
    /// Play the pop-open ding (config `ding`).
    pub ding: bool,
    pub speech_timeout_secs: u64,
    pub speech_volume: u64,
    pub song_volume: u64,
    pub ding_volume: u64,
}

impl AnnounceOpts {
    /// Resolve from `voice` flag + optional voice-id override + config.
    /// Warns (stderr) ONLY when speech is actually on (`voice == true`) and
    /// the resolved voice id is not in the verified list — a
    /// non-speech announcement must stay silent about TTS settings.
    pub fn resolve(voice: bool, voice_id: Option<&str>, cfg: &config::Config) -> AnnounceOpts {
        let model = config::effective_tts_model(
            None,
            cfg.model.as_deref(),
            env::var("DASHSCOPE_TTS_MODEL").ok().as_deref(),
        );
        let resolved_voice_id = config::effective_voice_id(voice_id, cfg.voice.as_deref(), &model);
        if let Some(warning) = voice_warning(voice, &resolved_voice_id, &model) {
            eprintln!("{warning}");
        }
        AnnounceOpts {
            voice,
            voice_id: resolved_voice_id,
            model,
            ding: cfg.ding,
            speech_timeout_secs: cfg.speech_timeout_secs,
            speech_volume: cfg.speech_volume,
            song_volume: cfg.song_volume,
            ding_volume: cfg.ding_volume,
        }
    }
}

/// Pure warning decision so tests stay hermetic: `Some(message)` when a
/// speech-on announcement uses a voice id whose verified status is
/// uncertain. The verified list (`config::KNOWN_VOICES`) describes the
/// DEFAULT model; for any other resolved model the list cannot say whether
/// the voice is valid, so the message says it cannot be checked instead of
/// implying the voice is wrong.
fn voice_warning(voice: bool, voice_id: &str, model: &str) -> Option<String> {
    if !voice {
        return None;
    }
    if model != config::DEFAULT_TTS_MODEL {
        return Some(format!(
            "voice: '{voice_id}' on model {model} — the verified voice list is for {} only, so this voice cannot be checked here; using it anyway",
            config::DEFAULT_TTS_MODEL
        ));
    }
    if config::is_known_voice(voice_id) {
        return None;
    }
    Some(format!(
        "voice: '{}' is not in the verified voice list for {model} (verified: {}); using it anyway",
        voice_id,
        config::KNOWN_VOICES.join(", ")
    ))
}

/// Which page an announcement opens: the generated celebration page (with an
/// optional injected background) or a built-in profile page.
#[derive(Debug, Clone, Copy)]
pub enum PageTarget<'a> {
    /// `background` is resolved CSS (`backgrounds::resolve`), not a name.
    Celebrate {
        background: Option<&'a str>,
    },
    Profile {
        name: &'a str,
    },
}

/// The side effects of one announcement, injected so unit tests can record
/// the order they happen in without touching the network, the browser, audio
/// devices, or the filesystem outside the temp dir.
pub trait Effects {
    /// Build (but do not open) the page; returns (url to open, url to report).
    fn page_url(&mut self, target: PageTarget, text: &str) -> Result<(String, String), String>;
    fn ding(&mut self, volume_pct: u64);
    fn open_page(&mut self, url: &str) -> Result<(), String>;
    /// Start the (pre-resolved, pre-validated) song detached.
    fn start_song(&mut self, path: &Path, volume_pct: u64);
    /// Fetch the COMPLETE spoken audio to a temp WAV file (network wait, no
    /// playback, no page side effects).
    fn prepare_speech(&mut self, text: &str, opts: &AnnounceOpts) -> Result<PathBuf, String>;
    /// Play a prepared WAV file to completion; deletes the temp file.
    fn play_prepared(&mut self, path: &Path, volume_pct: u64) -> Result<(), String>;
    /// Stream speech live (danger path only).
    fn stream_speech(&mut self, text: &str, opts: &AnnounceOpts) -> Result<(), String>;
}

/// The real side effects.
pub struct RealEffects;

impl Effects for RealEffects {
    fn page_url(&mut self, target: PageTarget, text: &str) -> Result<(String, String), String> {
        let home = home_dir()?;
        match target {
            PageTarget::Celebrate { background } => {
                let url = text_page_url_in(&home, text, background)?;
                Ok((url.clone(), url))
            }
            PageTarget::Profile { name } => profile_text_page_url_in(&home, name, text),
        }
    }
    fn ding(&mut self, volume_pct: u64) {
        play_ding(volume_pct);
    }
    fn open_page(&mut self, url: &str) -> Result<(), String> {
        open::that(url).map_err(|e| format!("failed to open browser: {e}"))
    }
    fn start_song(&mut self, path: &Path, volume_pct: u64) {
        play_song_background(path, volume_pct);
    }
    fn prepare_speech(&mut self, text: &str, opts: &AnnounceOpts) -> Result<PathBuf, String> {
        prepare_speech_wav(text, opts)
    }
    fn play_prepared(&mut self, path: &Path, volume_pct: u64) -> Result<(), String> {
        play_prepared_wav(path, volume_pct)
    }
    fn stream_speech(&mut self, text: &str, opts: &AnnounceOpts) -> Result<(), String> {
        stream_speech(text, opts)
    }
}

/// Audio-first announcement orchestration, shared by the CLI and MCP paths.
///
/// With speech on and a non-danger target: prepare the COMPLETE speech audio
/// and resolve the song FIRST (song validated by the caller before any side
/// effect), then ding + open the page + start the song + play the speech.
/// The page opens as soon as the audio is ready — or has failed: a speech
/// failure is returned as the error AFTER the page opened (and the temp WAV
/// cleaned up), so the announcement is never lost to a TTS outage.
///
/// `danger` opens AT ONCE and streams speech after it (recorded decision:
/// "Danger opens at once"); an invalid song still fails before any side
/// effect there.
pub fn run_announcement(
    e: &mut dyn Effects,
    text: &str,
    target: PageTarget,
    song: Option<&Path>,
    opts: &AnnounceOpts,
) -> Result<String, String> {
    let danger =
        matches!(target, PageTarget::Profile { name } if name.eq_ignore_ascii_case("danger"));

    if danger {
        let (open_url, report) = e.page_url(target, text)?;
        if opts.ding {
            e.ding(opts.ding_volume);
        }
        e.open_page(&open_url)?;
        if let Some(s) = song {
            e.start_song(s, opts.song_volume);
        }
        if opts.voice {
            e.stream_speech(text, opts)?;
        }
        return Ok(report);
    }

    // Prepare speech first: this is the network wait that would otherwise
    // leave the user staring at nothing.
    let prepared = if opts.voice {
        Some(e.prepare_speech(text, opts))
    } else {
        None
    };
    let speech_error = match &prepared {
        Some(Err(msg)) => Some(msg.clone()),
        _ => None,
    };

    // If staging or opening the page fails after speech was prepared, the
    // temp WAV must not leak: discard it before propagating the error.
    let (open_url, report) = match e.page_url(target, text) {
        Ok(ok) => ok,
        Err(msg) => {
            discard_prepared(&prepared);
            return Err(msg);
        }
    };
    if opts.ding {
        e.ding(opts.ding_volume);
    }
    if let Err(msg) = e.open_page(&open_url) {
        discard_prepared(&prepared);
        return Err(msg);
    }
    if let Some(s) = song {
        e.start_song(s, opts.song_volume);
    }
    if let Some(p) = prepared {
        match p {
            Ok(path) => {
                let played = e.play_prepared(&path, opts.speech_volume);
                let _ = fs::remove_file(&path); // temp WAV cleaned up after playback
                played?;
            }
            Err(_) => { /* returned below, after the page has opened */ }
        }
    }
    if let Some(msg) = speech_error {
        return Err(msg);
    }
    Ok(report)
}

/// Best-effort removal of a prepared-but-never-played temp WAV so that a
/// failed announcement (page staging or browser open) does not leak files.
fn discard_prepared(prepared: &Option<Result<PathBuf, String>>) {
    if let Some(Ok(path)) = prepared {
        let _ = fs::remove_file(path);
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();

    if args.first().map(String::as_str) == Some("doctor") {
        return ExitCode::from(doctor::run() as u8);
    }

    if args.first().map(String::as_str) == Some("mcp") {
        return ExitCode::from(mcp::run() as u8);
    }

    if args.first().map(String::as_str) == Some("stop") {
        println!("{}", stop_playback());
        return ExitCode::SUCCESS;
    }

    // `config` runs BEFORE loading: its whole job is to diagnose and repair
    // a broken config, so a malformed file must not lock the user out.
    // `config path` works with no usable config at all.
    if args.first().map(String::as_str) == Some("config") {
        return run_config(&args);
    }

    // Config file: a malformed or out-of-range value fails here, BEFORE any
    // side effect, with an error naming the file and the offending key.
    let cfg = match config::Config::load() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("announce: {e}");
            return ExitCode::FAILURE;
        }
    };

    if args.first().map(String::as_str) == Some("profile") {
        return match run_profile(&args, &cfg) {
            Ok(url) => {
                println!("{url}");
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("announce: {e}");
                ExitCode::FAILURE
            }
        };
    }

    let (text, voice, voice_id, song, background, theme, rest) = match parse_flags(&args) {
        Ok(parsed) => parsed,
        Err(e) => {
            eprintln!("announce: {e}");
            return ExitCode::FAILURE;
        }
    };

    // Song: CLI flag wins, else the config song — the config song applies
    // only to announcements with text (never stop/doctor/config or text-less
    // page opens). Resolved + validated BEFORE any side effect.
    let song_spec = song.or_else(|| {
        if text.is_some() {
            cfg.song.clone()
        } else {
            None
        }
    });
    let song_path = match song_spec.as_deref() {
        Some(spec) => match song_library_dir(&cfg).and_then(|lib| resolve_song(spec, &lib)) {
            Ok(p) => Some(p),
            Err(e) => {
                eprintln!("announce: {e}");
                return ExitCode::FAILURE;
            }
        },
        None => None,
    };

    // Same no-side-effects rule for --background: resolve (and fail on an
    // unknown name) before any page is written or opened.
    let background_css = match background.as_deref() {
        Some(spec) => match backgrounds::resolve(spec) {
            Ok(css) => Some(css),
            Err(e) => {
                eprintln!("announce: {e}");
                return ExitCode::FAILURE;
            }
        },
        None => None,
    };

    let opts = AnnounceOpts::resolve(voice, voice_id.as_deref(), &cfg);

    if voice && text.is_none() {
        eprintln!("announce: --voice requires --text \"<message>\"");
        return ExitCode::FAILURE;
    }

    if let Some(spec) = theme.as_deref() {
        let resolved = match themes::resolve(spec) {
            Ok(kind) => kind,
            Err(e) => {
                eprintln!("announce: {e}");
                return ExitCode::FAILURE;
            }
        };
        return match resolved {
            themes::Theme::Profile(name) => {
                if let Some(text) = text.as_deref() {
                    run_themed_profile(name, text, song_path.as_deref(), &opts)
                } else {
                    match run_profile(&["profile".into(), name.to_string()], &cfg) {
                        Ok(url) => {
                            println!("{url}");
                            ExitCode::SUCCESS
                        }
                        Err(e) => {
                            eprintln!("announce: {e}");
                            ExitCode::FAILURE
                        }
                    }
                }
            }
            themes::Theme::Background(css) => {
                let Some(text) = text.as_deref() else {
                    eprintln!("announce: --theme {spec} needs --text \"<message>\"");
                    return ExitCode::FAILURE;
                };
                run_text(text, song_path.as_deref(), Some(css), &opts)
            }
        };
    }

    if let Some(text) = text {
        return run_text(&text, song_path.as_deref(), background_css, &opts);
    }
    let url = match rest.first() {
        Some(url) => url.clone(),
        None => match celebrate_url() {
            Ok(url) => url,
            Err(e) => {
                eprintln!("announce: {e}");
                return ExitCode::FAILURE;
            }
        },
    };

    if let Some(p) = &song_path {
        play_song_background(p, opts.song_volume);
    }
    if opts.ding {
        play_ding(opts.ding_volume);
    }
    match open::that(&url) {
        Ok(()) => {
            println!("{url}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("announce: failed to open browser: {e}");
            ExitCode::FAILURE
        }
    }
}

/// The user's home directory ($HOME); nothing profile- or song-related can
/// resolve without it.
fn home_dir() -> Result<PathBuf, String> {
    env::var("HOME")
        .map(PathBuf::from)
        .map_err(|_| "HOME not set; cannot locate profile pages".to_string())
}

/// Extract the embedded theme pages to a per-process temp dir once and
/// return the dir. Files are written byte-identically from `EMBEDDED_PAGES`.
fn embedded_pages_dir() -> Result<PathBuf, String> {
    static DIR: OnceLock<Result<PathBuf, String>> = OnceLock::new();
    DIR.get_or_init(|| {
        sweep_stale_page_dirs(&env::temp_dir());
        let dir = env::temp_dir().join(format!("announce-pages-{}", std::process::id()));
        fs::create_dir_all(&dir)
            .map_err(|e| format!("cannot create page dir {}: {e}", dir.display()))?;
        for (fname, html) in &EMBEDDED_PAGES {
            let path = dir.join(fname);
            fs::write(&path, html)
                .map_err(|e| format!("cannot write page {}: {e}", path.display()))?;
        }
        Ok(dir)
    })
    .clone()
}

/// Announce crashes used to leave `announce-pages-<pid>` dirs in temp
/// forever. Best-effort sweep: remove ours-named dirs whose mtime is older
/// than an hour. A fresh dir is NEVER touched — a page the browser may
/// still be loading is at most minutes old, so age is a safe liveness
/// signal. All errors are ignored (this is janitorial, never announce-
/// blocking).
fn sweep_stale_page_dirs(temp: &Path) {
    const STALE_AFTER: std::time::Duration = std::time::Duration::from_secs(3600);
    let Ok(entries) = fs::read_dir(temp) else {
        return;
    };
    let now = std::time::SystemTime::now();
    for entry in entries.flatten() {
        let name = entry.file_name();
        if !name.to_string_lossy().starts_with("announce-pages-") {
            continue;
        }
        let Ok(meta) = entry.metadata() else { continue };
        let Ok(modified) = meta.modified() else {
            continue;
        };
        if now
            .duration_since(modified)
            .map(|age| age >= STALE_AFTER)
            .unwrap_or(false)
        {
            if meta.is_dir() {
                let _ = fs::remove_dir_all(entry.path());
            } else {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
}

/// `announce profile [<name> [<version>]]` — resolve a profile and open its
/// HTML file in the default browser as a file:// URL.
fn run_profile(args: &[String], cfg: &config::Config) -> Result<String, String> {
    if args.len() > 3 {
        return Err("usage: announce profile [<name> [<version>]]".into());
    }
    let name = match args.get(1) {
        Some(n) => n.clone(),
        None => next_alternating_profile(&state_file())?,
    };
    let version = args.get(2).map(String::as_str);
    let path = get_profile(&name, version)?;
    let url = file_url(&path);
    if cfg.ding {
        play_ding(cfg.ding_volume);
    }
    open::that(&url).map_err(|e| format!("failed to open browser: {e}"))?;
    Ok(url)
}

/// Open a built-in profile page (`danger`, `celebration`) showing `text`.
///
/// The profile pages read `banner-text` from the URL fragment. macOS `open`
/// drops fragments on file URLs, so a temp redirect page carries the fragment
/// (same approach as `celebrate-ping`). Returns (url to open = the redirect
/// page, url to report = the profile URL with its fragment, which is what
/// the browser ends up showing).
fn profile_text_page_url_in(
    home: &Path,
    name: &str,
    text: &str,
) -> Result<(String, String), String> {
    let path = get_profile_in(home, name, None)?;
    let raw = fs::read_to_string(&path)
        .map_err(|e| format!("cannot read profile page {}: {e}", path.display()))?;
    // The message is in the HTML itself, so the card is readable with
    // JavaScript off. The contract script still replaces it when JS runs.
    let rendered = fill_banner(&raw, text);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let rendered_path = env::temp_dir().join(format!(
        "announce-profile-page-{}-{nanos}.html",
        std::process::id()
    ));
    fs::write(&rendered_path, rendered)
        .map_err(|e| format!("cannot write temp page {}: {e}", rendered_path.display()))?;
    let target = format!(
        "{}#banner-text={}",
        file_url(&rendered_path),
        percent_encode(text)
    );
    let page = env::temp_dir().join(format!(
        "announce-profile-{}-{nanos}.html",
        std::process::id()
    ));
    fs::write(&page, redirect_page(&target))
        .map_err(|e| format!("cannot write temp page {}: {e}", page.display()))?;
    Ok((file_url(&page), target))
}

/// Put `text` in an empty `#banner` element. No-op when the page has no
/// empty banner (the contract script is the fallback).
fn fill_banner(html: &str, text: &str) -> String {
    const EMPTY: &str = "<div id=\"banner\"></div>";
    let Some(i) = html.find(EMPTY) else {
        return html.to_string();
    };
    let filled = format!("<div id=\"banner\">{}</div>", html_escape(text));
    let mut out = String::with_capacity(html.len() + filled.len());
    out.push_str(&html[..i]);
    out.push_str(&filled);
    out.push_str(&html[i + EMPTY.len()..]);
    out
}

/// Percent-encode everything outside the URL unreserved set, so the text can
/// sit safely in a fragment value.
fn percent_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// HTML that immediately navigates to `target` (a file URL with a fragment).
fn redirect_page(target: &str) -> String {
    // Escape for a JS string literal inside <script>: backslash, quote, and `<`
    // (so nothing can close the script element).
    let js = target
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('<', "\\u003c");
    format!(
        "<!doctype html><meta charset=\"utf-8\"><title>announce</title>\
         <meta http-equiv=\"refresh\" content=\"0; url={}\"><script>location.replace(\"{js}\");</script>",
        html_escape(target)
    )
}

/// Resolve a profile to its HTML file: a match in
/// `~/Downloads/html-message-pages` wins; otherwise the embedded
/// `assets/pages` copy is used (extracted to a temp dir), so a fresh clone
/// without that folder still resolves every profile.
fn get_profile(name: &str, version: Option<&str>) -> Result<PathBuf, String> {
    get_profile_in(&home_dir()?, name, version)
}

fn get_profile_in(home: &Path, name: &str, version: Option<&str>) -> Result<PathBuf, String> {
    let embedded = embedded_pages_dir()?;
    let mut last_err: Option<String> = None;
    for dir in [profile_dir(home), embedded] {
        match resolve_profile(&dir, name, version) {
            Ok(p) => return Ok(p),
            Err(e) => last_err = Some(e),
        }
    }
    Err(last_err.unwrap_or_else(|| format!("no profile page found for '{name}'")))
}

/// The user's Downloads override dir for profile pages.
fn profile_dir(home: &Path) -> PathBuf {
    home.join("Downloads").join("html-message-pages")
}

/// Resolve a profile name to an HTML file under `dir`.
///
/// A profile is any `.html` file whose filename contains the profile name
/// (or its known filename keyword, see `KNOWN_PROFILES`) case-insensitively
/// — e.g. `danger.html`, `celebrate.html`. Multiple matches for one name
/// are versions:
///
/// * If EVERY match's file stem carries an explicit version suffix —
///   `v2`/`V3`, optionally after a `-`/`_` separator, or a bare trailing
///   digit run after such a separator — that number is the version label.
/// * Otherwise labels are ordinals `1`, `2`, … assigned in stable
///   filename-sorted order.
///
/// `version == None` picks the default: the match with the highest label
/// (with ordinals that is simply the last file in sorted order, i.e. the
/// latest). Ties resolve to the later file in sorted order. A requested
/// version may be written `2` or `v2`, case-insensitive.
fn resolve_profile(dir: &Path, name: &str, version: Option<&str>) -> Result<PathBuf, String> {
    let mut paths = matches_for(dir, &[name])?;
    if paths.is_empty()
        && let Some((_, keywords)) = known_profile(name)
    {
        paths = matches_for(dir, keywords)?;
    }
    if paths.is_empty() {
        return Err(unknown_profile_error(dir, name));
    }
    let labels = labels_for(&paths);

    match version {
        None => {
            let mut best: (u32, usize) = (0, 0);
            for (i, l) in labels.iter().enumerate() {
                if *l >= best.0 {
                    best = (*l, i);
                }
            }
            Ok(paths.remove(best.1))
        }
        Some(v) => {
            let want = parse_version(v)
                .ok_or_else(|| format!("invalid version '{v}': use a number like 2 or v2"))?;
            labels
                .iter()
                .zip(&paths)
                .find(|(l, _)| **l == want)
                .map(|(_, p)| p.clone())
                .ok_or_else(|| {
                    let list: Vec<String> = labels.iter().map(|l| l.to_string()).collect();
                    format!(
                        "profile '{name}' has no version {want}; versions found: {}",
                        list.join(", ")
                    )
                })
        }
    }
}

/// All `.html` files in `dir` whose filename contains any of `needles`
/// case-insensitively, sorted stably by path.
fn matches_for(dir: &Path, needles: &[&str]) -> Result<Vec<PathBuf>, String> {
    let rd =
        fs::read_dir(dir).map_err(|e| format!("cannot read profile dir {}: {e}", dir.display()))?;
    let lowered: Vec<String> = needles.iter().map(|n| n.to_lowercase()).collect();
    let mut paths: Vec<PathBuf> = rd
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.is_file()
                && p.extension()
                    .map(|e| e.to_string_lossy().eq_ignore_ascii_case("html"))
                    .unwrap_or(false)
                && p.file_name()
                    .map(|f| {
                        let fname = f.to_string_lossy().to_lowercase();
                        lowered.iter().any(|n| fname.contains(n))
                    })
                    .unwrap_or(false)
        })
        .collect();
    paths.sort();
    Ok(paths)
}

/// Version labels for a sorted match list — see `resolve_profile` for the rule.
fn labels_for(paths: &[PathBuf]) -> Vec<u32> {
    let explicit: Vec<Option<u32>> = paths.iter().map(|p| stem_version_number(p)).collect();
    if explicit.iter().all(|e| e.is_some()) {
        explicit.into_iter().flatten().collect()
    } else {
        (1..=paths.len() as u32).collect()
    }
}

/// Numeric version suffix in a file stem: trailing digits preceded by
/// `v`/`V` or a `-`/`_` separator (or the start of the stem).
fn stem_version_number(path: &Path) -> Option<u32> {
    let stem = path.file_stem()?.to_str()?;
    let mut digits_start = stem.len();
    for (i, c) in stem.char_indices().rev() {
        if c.is_ascii_digit() {
            digits_start = i;
        } else {
            break;
        }
    }
    if digits_start == stem.len() {
        return None;
    }
    let digits = &stem[digits_start..];
    let before = &stem[..digits_start];
    let ok = before.ends_with(['v', 'V', '-', '_']) || before.is_empty();
    if !ok {
        return None;
    }
    digits.parse().ok()
}

fn parse_version(v: &str) -> Option<u32> {
    let t = v.trim();
    let t = t
        .strip_prefix('v')
        .or_else(|| t.strip_prefix('V'))
        .unwrap_or(t);
    t.parse().ok()
}

/// The known-profile entry matching `name` case-insensitively, if any.
fn known_profile(name: &str) -> Option<(&'static str, &'static [&'static str; 1])> {
    KNOWN_PROFILES
        .iter()
        .find(|(canonical, _)| canonical.eq_ignore_ascii_case(name))
        .map(|(canonical, keywords)| (*canonical, keywords))
}

/// One-line error listing the known profile names and the versions found for each.
fn unknown_profile_error(dir: &Path, name: &str) -> String {
    let mut known = Vec::new();
    for (canonical, keywords) in &KNOWN_PROFILES {
        let labels = matches_for(dir, keywords)
            .map(|m| labels_for(&m))
            .unwrap_or_default();
        if labels.is_empty() {
            known.push(format!("{canonical} (no files)"));
        } else {
            let list: Vec<String> = labels.iter().map(|l| l.to_string()).collect();
            known.push(format!("{canonical} [{}]", list.join(", ")));
        }
    }
    format!(
        "unknown profile '{name}'; known profiles: {}",
        known.join(", ")
    )
}

/// When no profile is named: alternate between the known profiles on each run,
/// remembering the last choice as a one-line state file under the temp dir
/// (resets on reboot — acceptable for demo magic; first run shows danger).
fn next_alternating_profile(state_path: &Path) -> Result<String, String> {
    let last = fs::read_to_string(state_path).unwrap_or_default();
    let next = if last.trim().eq_ignore_ascii_case(KNOWN_PROFILES[0].0) {
        KNOWN_PROFILES[1].0
    } else {
        KNOWN_PROFILES[0].0
    };
    fs::write(state_path, next).map_err(|e| format!("failed to record last profile: {e}"))?;
    Ok(next.to_string())
}

fn state_file() -> PathBuf {
    env::temp_dir().join("announce-last-profile")
}

/// `announce --song <name-or-path>` — resolve a song in the configured song
/// library (config `song_library`, default `~/Music/announce-songs`) and
/// start playing it with afplay in the background.
fn resolve_song(spec: &str, lib: &Path) -> Result<PathBuf, String> {
    resolve_song_in(lib, spec)
}

/// The configured song library dir (config `song_library`, `~` expanded,
/// default `~/Music/announce-songs`). Needs $HOME.
fn song_library_dir(cfg: &config::Config) -> Result<PathBuf, String> {
    Ok(config::effective_song_library(
        cfg.song_library.as_deref(),
        &home_dir()?,
    ))
}

/// Resolve `name_or_path` against song library `dir`.
///
/// * Absolute paths are accepted only if they resolve (exist) under `dir`
///   and name an .mp3 file.
/// * A bare name matches the filename stem (or full filename) of non-hidden
///   .mp3 files, case-insensitively. An exact stem match wins; otherwise a
///   unique stem containing the name matches; multiple matches are ambiguous.
fn resolve_song_in(dir: &Path, name_or_path: &str) -> Result<PathBuf, String> {
    let candidate = Path::new(name_or_path);
    if candidate.is_absolute() {
        let file_can = candidate
            .canonicalize()
            .map_err(|_| format!("song not found: {name_or_path}"))?;
        // Containment is enforced only when the library dir itself resolves;
        // with no library configured/present, an explicit existing .mp3 path
        // still works.
        if let Ok(dir_can) = dir.canonicalize()
            && !file_can.starts_with(&dir_can)
        {
            return Err(format!("song path must live under {}", dir.display()));
        }
        if !file_can.is_file() || !is_mp3(&file_can) {
            return Err(format!("song path is not an .mp3 file: {name_or_path}"));
        }
        return Ok(file_can);
    }

    let rd = fs::read_dir(dir)
        .map_err(|e| format!("cannot read song library {}: {e}", dir.display()))?;
    let needle = name_or_path.to_lowercase();
    let mut exact: Option<PathBuf> = None;
    let mut partial: Vec<PathBuf> = Vec::new();
    for entry in rd.filter_map(|e| e.ok()) {
        let p = entry.path();
        if !p.is_file() || !is_mp3(&p) {
            continue;
        }
        let fname = p.file_name().map(|f| f.to_string_lossy().into_owned());
        let Some(fname) = fname else { continue };
        if fname.starts_with('.') {
            continue; // hidden files (.DS_Store, ._* AppleDouble, …)
        }
        let stem = p
            .file_stem()
            .map(|s| s.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        if stem == needle || fname.to_lowercase() == needle {
            exact = Some(p);
        } else if stem.contains(&needle) {
            partial.push(p);
        }
    }
    if let Some(p) = exact {
        return Ok(p);
    }
    match partial.len() {
        0 => Err(format!(
            "unknown song '{name_or_path}'; songs live in {}",
            dir.display()
        )),
        1 => Ok(partial.remove(0)),
        n => {
            let names: Vec<String> = partial
                .iter()
                .filter_map(|p| p.file_name().map(|f| f.to_string_lossy().into_owned()))
                .collect();
            Err(format!(
                "ambiguous song '{name_or_path}' matches {n} files: {}",
                names.join(", ")
            ))
        }
    }
}

/// True when `p`'s extension is `mp3` (case-insensitive).
fn is_mp3(p: &Path) -> bool {
    p.extension()
        .map(|e| e.to_string_lossy().eq_ignore_ascii_case("mp3"))
        .unwrap_or(false)
}

/// Start `afplay <path>` detached in the background. The child outlives the
/// announce process (demo music keeps playing after the CLI returns). The
/// child's PID is recorded in the playback registry so `announce stop` can
/// end it later.
fn play_song_background(path: &Path, volume_pct: u64) {
    match std::process::Command::new("afplay")
        .arg("-v")
        .arg(volume_scale(volume_pct))
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(child) => {
            record_pid(&pid_file(), child.id(), "afplay");
            eprintln!(
                "song: playing {} (afplay pid {})",
                path.display(),
                child.id()
            );
        }
        Err(e) => eprintln!("song: failed to start afplay: {e}"),
    }
}

/// Best-effort pop-open ding: stage the embedded `ding.wav` in temp and
/// play it with afplay, detached, recording its PID in the playback
/// registry exactly like the song/TTS players so `announce stop` can end it.
/// NEVER fails the announce — write, spawn or registry errors are logged to
/// stderr only.
fn play_ding(volume_pct: u64) {
    let path = match prepare_ding() {
        Ok(p) => p,
        Err(e) => {
            eprintln!("ding: {e} (ignored)");
            return;
        }
    };
    let child = std::process::Command::new("afplay")
        .arg("-v")
        .arg(volume_scale(volume_pct))
        .arg(&path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    match child {
        Ok(c) => {
            record_pid(&pid_file(), c.id(), "afplay");
            eprintln!("ding: playing {} (afplay pid {})", path.display(), c.id());
        }
        Err(e) => eprintln!("ding: failed to start afplay (ignored): {e}"),
    }
}

/// One-up counter so two staging calls in the SAME process (concurrent
/// threads) never share a staging path — process id alone would race.
static STAGE_SEQ: AtomicU64 = AtomicU64::new(0);

/// Stage `ding.wav` for playback. Concurrent announcements must never see a
/// half-written file and temp must not fill with stale copies, so: write to
/// a process-unique temp name, then atomically rename onto ONE stable
/// content path. The rename never disturbs an already-open reader (rename
/// swaps the directory entry, not the open inode), and no files accumulate.
fn prepare_ding() -> Result<PathBuf, String> {
    let dir = env::temp_dir();
    let staged = dir.join(format!(
        "announce-ding-{}-{}.wav.tmp",
        std::process::id(),
        STAGE_SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    let content = dir.join("announce-ding.wav");
    fs::write(&staged, DING_WAV_BYTES).map_err(|e| {
        // A failed write (disk full) can leave a partial file behind.
        let _ = fs::remove_file(&staged);
        format!("cannot write {}: {e}", staged.display())
    })?;
    fs::rename(&staged, &content).map_err(|e| {
        let _ = fs::remove_file(&staged);
        format!("cannot stage {}: {e}", content.display())
    })?;
    Ok(content)
}

/// Config volume percent (0-100) → afplay `-v` scale value.
fn volume_scale(pct: u64) -> String {
    format!("{:.2}", pct as f64 / 100.0)
}

// --- Playback PID registry (`announce stop`) -------------------------------
//
// Audio plays in a separate process (ffplay for streamed voice, afplay for
// --song), so the page (and later CLI invocations) cannot stop it directly.
// Every spawned player records `<pid> <comm>` in announce-playback.pids in
// the temp dir; `announce stop` SIGTERMs the recorded PIDs that still name a
// player binary and removes the registry file.

/// Command names a PID must still carry to be signalled.
const PLAYER_NAMES: [&str; 2] = ["ffplay", "afplay"];

fn pid_file() -> PathBuf {
    env::temp_dir().join("announce-playback.pids")
}

/// Basename of a `ps comm` value ("/usr/bin/afplay" → "afplay").
fn comm_basename(comm: &str) -> &str {
    comm.rsplit('/').next().unwrap_or(comm)
}

/// True when `comm` names a known playback player binary (rejects reused
/// PIDs now owned by anything else).
fn is_player_name(comm: &str) -> bool {
    PLAYER_NAMES
        .iter()
        .any(|p| comm_basename(comm).eq_ignore_ascii_case(p))
}

/// Parse the registry: one `<pid> <comm>` per line; malformed lines skipped.
fn parse_pid_lines(text: &str) -> Vec<(u32, String)> {
    let mut out = Vec::new();
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        if let (Some(p), Some(c)) = (parts.next(), parts.next())
            && let Ok(pid) = p.parse::<u32>()
        {
            out.push((pid, c.to_string()));
        }
    }
    out
}

/// Append `<pid> <comm>` to the registry at `path`.
fn record_pid(path: &Path, pid: u32, comm: &str) {
    if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "{pid} {comm}");
    }
}

/// Drop `pid` from the registry at `path` (playback ended normally); the
/// file is deleted once no entries remain.
fn remove_pid(path: &Path, pid: u32) {
    let Ok(text) = fs::read_to_string(path) else {
        return;
    };
    let kept: Vec<String> = parse_pid_lines(&text)
        .into_iter()
        .filter(|(p, _)| *p != pid)
        .map(|(p, c)| format!("{p} {c}"))
        .collect();
    if kept.is_empty() {
        let _ = fs::remove_file(path);
    } else {
        let _ = fs::write(path, kept.join("\n") + "\n");
    }
}

/// Current `ps comm` of `pid`; None when the process is gone.
fn ps_comm(pid: u32) -> Option<String> {
    let out = std::process::Command::new("ps")
        .args(["-p", &pid.to_string(), "-o", "comm="])
        .output()
        .ok()?;
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if s.is_empty() { None } else { Some(s) }
}

/// Parent PID of this process (via `ps -o ppid=`), None when unavailable.
fn parent_pid() -> Option<u32> {
    let out = std::process::Command::new("ps")
        .args(["-o", "ppid=", "-p", &std::process::id().to_string()])
        .output()
        .ok()?;
    String::from_utf8_lossy(&out.stdout).trim().parse().ok()
}

/// True when `pid` must never be signalled: PID 0 (a kill to 0 targets the
/// caller's whole process group), this process itself, or its parent shell.
fn is_forbidden_target(pid: u32, self_pid: u32, ppid: Option<u32>) -> bool {
    pid == 0 || pid == self_pid || ppid == Some(pid)
}

/// `announce stop` core (also the MCP `stop` tool): SIGTERM every recorded
/// PID that still names ffplay/afplay, remove the registry, report.
/// Returns "stopped N" or "nothing playing"; callers exit 0 either way.
pub fn stop_playback() -> String {
    let path = pid_file();
    let Ok(text) = fs::read_to_string(&path) else {
        return "nothing playing".to_string();
    };
    let self_pid = std::process::id();
    let ppid = parent_pid();
    let mut stopped = 0usize;
    for (pid, _) in parse_pid_lines(&text) {
        if is_forbidden_target(pid, self_pid, ppid) {
            continue;
        }
        if ps_comm(pid).is_some_and(|c| is_player_name(&c)) {
            let ok = std::process::Command::new("kill")
                .args(["-TERM", &pid.to_string()])
                .status()
                .map(|s| s.success())
                .unwrap_or(false);
            if ok {
                stopped += 1;
            }
        }
    }
    let _ = fs::remove_file(&path);
    if stopped == 0 {
        "nothing playing".to_string()
    } else {
        format!("stopped {stopped}")
    }
}

/// `announce --text "<message>" [...]` — run the audio-first announcement
/// against the generated celebration page and print the page's URL.
fn run_text(
    text: &str,
    song: Option<&Path>,
    background: Option<&str>,
    opts: &AnnounceOpts,
) -> ExitCode {
    match run_announcement(
        &mut RealEffects,
        text,
        PageTarget::Celebrate { background },
        song,
        opts,
    ) {
        Ok(url) => {
            println!("{url}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("announce: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Parse `--text <msg>` / `--text=<msg>`, `--voice`, `--voice-id <id>` /
/// `--voice-id=<id>`, `--song <name>` / `--song=<name>`, and
/// `--background <name|1-11>` / `--background=<name>`, and
/// `--theme <name>` / `--theme=<name>` out of the args,
/// returning them plus any leftover positionals (URL path etc.).
/// `--voice-id` selects the TTS voice but does NOT itself turn speech on.
/// `--theme` and `--background` cannot be combined.
/// Positional/flag parse result: (text, voice, voice_id, song, background, theme, rest).
type ParsedFlags = (
    Option<String>,
    bool,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    Vec<String>,
);

fn parse_flags(args: &[String]) -> Result<ParsedFlags, String> {
    let mut text = None;
    let mut voice = false;
    let mut voice_id = None;
    let mut song = None;
    let mut background = None;
    let mut theme = None;
    let mut rest = Vec::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--voice" => {
                voice = true;
                i += 1;
            }
            "--voice-id" => {
                i += 1;
                match args.get(i) {
                    Some(v) => {
                        voice_id = Some(v.clone());
                        i += 1;
                    }
                    None => {
                        return Err(
                            "usage: announce --voice-id <id> --voice --text \"<message>\"".into(),
                        );
                    }
                }
            }
            _ if args[i].starts_with("--voice-id=") => {
                voice_id = Some(args[i]["--voice-id=".len()..].to_string());
                i += 1;
            }
            "--text" => {
                i += 1;
                match args.get(i) {
                    Some(v) => {
                        text = Some(v.clone());
                        i += 1;
                    }
                    None => return Err("usage: announce --text \"<message>\" [--voice]".into()),
                }
            }
            _ if args[i].starts_with("--text=") => {
                text = Some(args[i]["--text=".len()..].to_string());
                i += 1;
            }
            "--song" => {
                i += 1;
                match args.get(i) {
                    Some(v) => {
                        song = Some(v.clone());
                        i += 1;
                    }
                    None => {
                        return Err(
                            "usage: announce --song <name-or-path> [--text \"<message>\"]".into(),
                        );
                    }
                }
            }
            _ if args[i].starts_with("--song=") => {
                song = Some(args[i]["--song=".len()..].to_string());
                i += 1;
            }
            "--background" => {
                i += 1;
                match args.get(i) {
                    Some(v) => {
                        background = Some(v.clone());
                        i += 1;
                    }
                    None => {
                        return Err(
                            "usage: announce --background <name|1-11> --text \"<message>\"".into(),
                        );
                    }
                }
            }
            _ if args[i].starts_with("--background=") => {
                background = Some(args[i]["--background=".len()..].to_string());
                i += 1;
            }
            "--theme" => {
                i += 1;
                match args.get(i) {
                    Some(v) => {
                        theme = Some(v.clone());
                        i += 1;
                    }
                    None => {
                        return Err("usage: announce --theme <name> [--text \"<message>\"]".into());
                    }
                }
            }
            _ if args[i].starts_with("--theme=") => {
                theme = Some(args[i]["--theme=".len()..].to_string());
                i += 1;
            }
            _ => {
                rest.push(args[i].clone());
                i += 1;
            }
        }
    }
    if theme.is_some() && background.is_some() {
        return Err("announce: --background cannot be combined with --theme".into());
    }
    Ok((text, voice, voice_id, song, background, theme, rest))
}

/// `announce --theme <profile> --text "..."` — open that profile page.
fn run_themed_profile(
    name: &str,
    text: &str,
    song: Option<&Path>,
    opts: &AnnounceOpts,
) -> ExitCode {
    match run_announcement(
        &mut RealEffects,
        text,
        PageTarget::Profile { name },
        song,
        opts,
    ) {
        Ok(url) => {
            println!("{url}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("announce: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Temp copy of the celebration page with `text` (and optionally the CSS of
/// an animated `background`) injected; returns its file:// URL. The base
/// page is `celebrate.html` from `home`'s Downloads override dir when
/// present, else the embedded copy.
fn text_page_url_in(home: &Path, text: &str, background: Option<&str>) -> Result<String, String> {
    let src = celebrate_path_in(home)?;
    let html = fs::read_to_string(&src)
        .map_err(|e| format!("cannot read celebrate page {}: {e}", src.display()))?;
    let patched = inject_text(&html, text);
    let patched = match background {
        Some(css) => inject_background(&patched, css),
        None => patched,
    };
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let path = env::temp_dir().join(format!("announce-text-{}-{nanos}.html", std::process::id()));
    fs::write(&path, patched)
        .map_err(|e| format!("cannot write temp page {}: {e}", path.display()))?;
    Ok(file_url(&path))
}

/// HTML-escape text for safe insertion into an element's innerHTML.
fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

/// Append an override script that sets the page's `#banner` element to the
/// (HTML-escaped) text — placed after the page's own script so it wins, and
/// before `</body>` when present.
fn inject_text(html: &str, text: &str) -> String {
    let snippet = format!(
        "\n<script>(function(){{var b=document.getElementById('banner');if(b)b.innerHTML='{}';}})();</script>\n",
        html_escape(text)
    );
    match rfind_ignore_case(html, "</body>") {
        Some(i) => format!("{}{}{}", &html[..i], snippet, &html[i..]),
        None => format!("{html}{snippet}"),
    }
}

/// Append a `<style>` block with an animated background's CSS — placed
/// before `</body>` when present (same splice point as `inject_text`), so
/// the page stays valid and the background layer sits behind the content.
fn inject_background(html: &str, css: &str) -> String {
    // The layer element must exist in the DOM or the `.announce-bg` CSS
    // (and its ::before/::after animations) never renders.
    let snippet = format!("\n<div class=\"announce-bg\"></div>\n<style>\n{css}\n</style>\n");
    match rfind_ignore_case(html, "</body>") {
        Some(i) => format!("{}{}{}", &html[..i], snippet, &html[i..]),
        None => format!("{html}{snippet}"),
    }
}

/// Last index of `needle` in `hay` case-insensitively (ASCII-safe, no alloc).
fn rfind_ignore_case(hay: &str, needle: &str) -> Option<usize> {
    let (hb, nb) = (hay.as_bytes(), needle.as_bytes());
    if nb.len() > hb.len() {
        return None;
    }
    (0..=hb.len() - nb.len())
        .rev()
        .find(|&i| hb[i..i + nb.len()].eq_ignore_ascii_case(nb))
}

/// Waits before each retry of a rate-limited (HTTP 429) speech request.
const RATE_LIMIT_WAITS_MS: [u64; 2] = [1000, 2000];

/// POST the TTS request and return the SSE response body as a reader. The
/// endpoint and body depend on the model. A 429 is retried twice. The request timeout comes from `opts.speech_timeout_secs`.
fn tts_post(text: &str, opts: &AnnounceOpts) -> Result<Box<dyn Read>, String> {
    let key = api_key().ok_or_else(|| {
        "voice requires an API key: set QWEN_API_KEY (or DASHSCOPE_API_KEY)".to_string()
    })?;
    let base = env::var("DASHSCOPE_BASE_URL")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "https://dashscope-intl.aliyuncs.com".to_string());
    let base = base.trim_end_matches('/');
    let (path, body) = tts_request(text, &opts.voice_id, &opts.model);
    let url = format!("{base}{path}");
    let started = Instant::now();

    let agent = ureq::AgentBuilder::new()
        .timeout(std::time::Duration::from_secs(
            opts.speech_timeout_secs.max(1),
        ))
        .build();
    let send = || {
        agent
            .post(&url)
            .set("Authorization", &format!("Bearer {key}"))
            .set("Content-Type", "application/json")
            .set("Accept", "text/event-stream")
            .set("X-DashScope-SSE", "enable")
            .send_string(&body)
    };
    let mut resp = send();
    for wait in RATE_LIMIT_WAITS_MS {
        if !matches!(resp, Err(ureq::Error::Status(429, _))) {
            break;
        }
        eprintln!("voice: rate limited, trying again in {wait} ms");
        std::thread::sleep(std::time::Duration::from_millis(wait));
        resp = send();
    }

    match resp {
        Ok(r) => {
            let status = r.status();
            eprintln!(
                "voice: HTTP {status}, response headers after {} ms",
                started.elapsed().as_millis()
            );
            Ok(Box::new(r.into_reader()))
        }
        Err(ureq::Error::Status(code, r)) => {
            let detail = r
                .into_string()
                .ok()
                .and_then(|b| error_detail(&b))
                .map(|e| format!(": {e}"))
                .unwrap_or_default();
            Err(format!(
                "voice: HTTP {code} for voice '{}' on {}{detail}",
                opts.voice_id, opts.model
            ))
        }
        Err(e) => Err(format!("voice: request failed: {e}")),
    }
}

/// Fetch the COMPLETE spoken audio for `text` into a temp WAV file (no
/// playback, no page side effects). This is the pre-open wait of the
/// audio-first flow.
fn prepare_speech_wav(text: &str, opts: &AnnounceOpts) -> Result<PathBuf, String> {
    let reader = tts_post(text, opts)?;
    let started = Instant::now();
    let mut pcm = Vec::new();
    let mut br = BufReader::new(reader);
    let mut line = String::new();
    loop {
        line.clear();
        match br.read_line(&mut line) {
            Ok(0) => break,
            Ok(_) => {
                if let Some(payload) = sse_payload(&line) {
                    if let Some(e) = service_error(payload) {
                        return Err(format!("voice: {e}"));
                    }
                    if let Some(chunk) = audio_from_line(payload) {
                        pcm.extend_from_slice(&chunk);
                    }
                }
            }
            Err(e) => return Err(format!("voice: stream read failed: {e}")),
        }
    }
    if pcm.is_empty() {
        return Err("voice: no audio data in response".into());
    }
    let wav = wav_wrap(&pcm);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let path = env::temp_dir().join(format!("announce-voice-{nanos}.wav"));
    fs::write(&path, &wav).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    eprintln!(
        "voice: prepared {} pcm bytes -> {} in {} ms",
        pcm.len(),
        path.display(),
        started.elapsed().as_millis()
    );
    Ok(path)
}

/// Play a prepared WAV to completion with afplay (volume from config),
/// registered in the PID registry like every other player. The caller
/// deletes the temp file afterwards.
fn play_prepared_wav(path: &Path, volume_pct: u64) -> Result<(), String> {
    let mut child = match std::process::Command::new("afplay")
        .arg("-v")
        .arg(volume_scale(volume_pct))
        .arg(path)
        .spawn()
    {
        Ok(c) => c,
        Err(e) => return Err(format!("failed to run afplay: {e}")),
    };
    record_pid(&pid_file(), child.id(), "afplay");
    let out = match child.wait() {
        Ok(s) => s,
        Err(e) => {
            remove_pid(&pid_file(), child.id());
            return Err(format!("failed to run afplay: {e}"));
        }
    };
    remove_pid(&pid_file(), child.id());
    if !out.success() {
        return Err(format!("afplay exited with {out}"));
    }
    Ok(())
}

/// Stream `text` live via DashScope TTS (danger path): speak as chunks
/// arrive. Falls back to the buffered WAV + afplay path inside `play_stream`
/// when the streaming player cannot start.
fn stream_speech(text: &str, opts: &AnnounceOpts) -> Result<(), String> {
    let started = Instant::now();
    let reader = tts_post(text, opts)?;
    play_stream(reader, started, opts.speech_volume)
}

/// Read the SSE stream line by line, decode audio chunks and pipe them to
/// `STREAM_PLAYER` via stdin. Falls back to the buffered WAV + afplay path
/// when the player cannot start (spawn failure or death before any audio).
fn play_stream(reader: impl Read, started: Instant, volume_pct: u64) -> Result<(), String> {
    let child: Option<Child> = match std::process::Command::new(STREAM_PLAYER)
        .args(player_args(volume_pct))
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(c) => {
            record_pid(&pid_file(), c.id(), STREAM_PLAYER);
            Some(c)
        }
        Err(_) => None,
    };
    let mut child = child;
    // PID (if any) registered for this player, so playback-end paths can
    // drop the registry entry.
    let player_pid = child.as_ref().map(|c| c.id());
    let mut stdin: Option<ChildStdin> = child.as_mut().and_then(|c| c.stdin.take());

    let mut pcm: Vec<u8> = Vec::new();
    let mut streamed = 0usize;
    let mut failure: Option<String> = None;
    let mut br = BufReader::new(reader);
    let mut line = String::new();
    loop {
        line.clear();
        match br.read_line(&mut line) {
            Ok(0) => break,
            Ok(_) => {}
            Err(e) => {
                if let Some(mut c) = child.take() {
                    let _ = c.kill();
                }
                remove_pid(&pid_file(), player_pid.unwrap_or(0));
                return Err(format!("voice: stream read failed: {e}"));
            }
        }
        let Some(payload) = sse_payload(&line) else {
            continue;
        };
        if let Some(e) = service_error(payload) {
            // Let audio already sent finish playing, then report the error.
            failure = Some(format!("voice: {e}"));
            break;
        }
        let Some(chunk) = audio_from_line(payload).filter(|c| !c.is_empty()) else {
            continue;
        };
        pcm.extend_from_slice(&chunk);
        if let Some(st) = stdin.as_mut() {
            match st.write_all(&chunk).and_then(|_| st.flush()) {
                Ok(()) => {
                    if streamed == 0 {
                        eprintln!(
                            "voice: first audio {} ms after start (streaming via {STREAM_PLAYER})",
                            started.elapsed().as_millis()
                        );
                    }
                    streamed += chunk.len();
                }
                Err(_) => {
                    // Player exited (missing binary fails at spawn; a dead
                    // device shows up as a write error here).
                    let _ = child.take().map(|mut c| c.wait());
                    stdin = None;
                    remove_pid(&pid_file(), player_pid.unwrap_or(0));
                    if streamed > 0 {
                        return Err(format!("voice: {STREAM_PLAYER} exited mid-stream"));
                    }
                    eprintln!("voice: {STREAM_PLAYER} unavailable; falling back to wav + afplay");
                }
            }
        }
    }
    drop(stdin);
    let _ = child.take().map(|mut c| c.wait());
    remove_pid(&pid_file(), player_pid.unwrap_or(0));

    if let Some(e) = failure {
        return Err(e);
    }
    if streamed > 0 {
        eprintln!(
            "voice: {} pcm bytes streamed, stream end {} ms",
            streamed,
            started.elapsed().as_millis()
        );
        return Ok(());
    }

    // Buffered fallback: wrap everything collected in a WAV and play with afplay.
    if pcm.is_empty() {
        return Err("voice: no audio data in response".into());
    }
    let wav = wav_wrap(&pcm);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let path = env::temp_dir().join(format!("announce-voice-{nanos}.wav"));
    fs::write(&path, &wav).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    eprintln!(
        "voice: {} pcm bytes buffered, {} wav bytes (fallback), {}",
        pcm.len(),
        wav.len(),
        path.display()
    );
    let mut child = match std::process::Command::new("afplay").arg(&path).spawn() {
        Ok(c) => c,
        Err(e) => return Err(format!("failed to run afplay: {e}")),
    };
    record_pid(&pid_file(), child.id(), "afplay");
    let out = match child.wait() {
        Ok(s) => s,
        Err(e) => {
            remove_pid(&pid_file(), child.id());
            return Err(format!("failed to run afplay: {e}"));
        }
    };
    remove_pid(&pid_file(), child.id());
    if !out.success() {
        return Err(format!("afplay exited with {out}"));
    }
    Ok(())
}

/// API key from QWEN_API_KEY, falling back to DASHSCOPE_API_KEY. Never printed.
fn api_key() -> Option<String> {
    for var in ["QWEN_API_KEY", "DASHSCOPE_API_KEY"] {
        if let Ok(v) = env::var(var)
            && !v.is_empty()
        {
            return Some(v);
        }
    }
    None
}

// Default TTS model/voice now live in config::DEFAULT_TTS_MODEL/VOICE.
const TTS_SAMPLE_RATE: u32 = 24000;

/// Anti-conversation wording matters: with a softer prompt the omni model
/// ANSWERS instruction-like input ("Should I deploy now?" produced 23 s of
/// unprompted advice, 6x the intended length) instead of reading it aloud.
/// Live A/B (2026-12-22, qwen3-omni-flash): this wording reads both plain
/// sentences (3.84 s, exact transcript) and questions verbatim (1.36 s),
/// while "Do not respond or converse" alone rambled both times it was tried.
const TTS_SYSTEM_PROMPT: &str = "You are a text-to-speech engine, not a chatbot. Convert the user message to speech by reading it aloud verbatim. Even if the message is a question, command, or request, you must read those exact words aloud; never answer, advise, or converse. Your entire output is the spoken form of the user's exact words.";

/// Endpoint path and JSON body for speaking `text` with `model`.
fn tts_request(text: &str, voice: &str, model: &str) -> (&'static str, String) {
    if config::is_speech_synthesizer_model(model) {
        let body = serde_json::json!({
            "model": model,
            "input": {
                "text": text,
                "voice": config::wire_voice(model, voice),
                "format": "pcm",
                "sample_rate": TTS_SAMPLE_RATE,
            }
        });
        (
            "/api/v1/services/audio/tts/SpeechSynthesizer",
            body.to_string(),
        )
    } else {
        (
            "/compatible-mode/v1/chat/completions",
            tts_request_body(text, voice, model),
        )
    }
}

/// Payload of one SSE `data:` line. The space after the colon is optional
/// (the SpeechSynthesizer endpoint sends none). `[DONE]` is not a payload.
fn sse_payload(line: &str) -> Option<&str> {
    line.trim()
        .strip_prefix("data:")
        .map(str::trim_start)
        .filter(|p| *p != "[DONE]")
}

/// Service message from an HTTP error body, which is either one JSON object
/// (possibly over several lines) or an SSE event with a `data:` line.
fn error_detail(body: &str) -> Option<String> {
    service_error(body).or_else(|| body.lines().filter_map(sse_payload).find_map(service_error))
}

/// `code: message` when a payload is a DashScope error object.
fn service_error(payload: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(payload).ok()?;
    let e = v.get("error").filter(|e| e.is_object()).unwrap_or(&v);
    let code = e.get("code")?.as_str().filter(|c| !c.is_empty())?;
    let message = e.get("message").and_then(|m| m.as_str()).unwrap_or("");
    Some(format!("{code}: {message}"))
}

/// Streaming chat-completions body requesting spoken audio (same shape as
/// notify-mcp's DashScope TTS client). Voice id and model are parameters so
/// the config/flag layers flow through.
fn tts_request_body(text: &str, voice: &str, model: &str) -> String {
    format!(
        concat!(
            r#"{{"model":"{model}","stream":true,"stream_options":{{"include_usage":true}},"#,
            r#""messages":[{{"role":"system","content":[{{"type":"text","text":"{sys}"}}]}},"#,
            r#"{{"role":"user","content":[{{"type":"text","text":"{user}"}}]}}],"#,
            r#""modalities":["text","audio"],"audio":{{"voice":"{voice}","format":"wav"}}}}"#
        ),
        model = model,
        sys = json_escape(TTS_SYSTEM_PROMPT),
        user = json_escape(text),
        voice = voice
    )
}

/// JSON string-escape `s` (quote content only, delimiters added by caller).
fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

/// Collect the audio payload from a whole SSE chat-completions response:
/// each `data:` line's audio object (see `audio_from_line`)
/// holds base64-encoded PCM. (Buffered path / tests; the live voice path
/// decodes per line in `play_stream`.)
#[allow(dead_code)]
fn extract_audio(raw: &str) -> Result<Vec<u8>, String> {
    let mut pcm = Vec::new();
    for line in raw.lines() {
        if let Some(payload) = sse_payload(line)
            && let Some(bytes) = audio_from_line(payload)
        {
            pcm.extend(bytes);
        }
    }
    if pcm.is_empty() {
        Err("voice: no audio data in response".into())
    } else {
        Ok(pcm)
    }
}

/// Decode the audio bytes out of one SSE `data:` payload line: finds
/// choices[].delta.audio.data, message.audio.data or output.audio.data and
/// base64-decodes it.
/// Returns None for lines without audio.
fn audio_from_line(payload: &str) -> Option<Vec<u8>> {
    let i = payload.find("\"audio\"")?;
    let rest = &payload[i..];
    const KEY: &str = "\"data\":\"";
    let k = rest.find(KEY)?;
    let after = &rest[k + KEY.len()..];
    let end = after.find('"')?;
    b64_decode(&after[..end])
}

/// Minimal standard base64 decoder (padding and whitespace tolerated).
fn b64_decode(s: &str) -> Option<Vec<u8>> {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut rev = [255u8; 256];
    for (i, &c) in TABLE.iter().enumerate() {
        rev[c as usize] = i as u8;
    }
    let mut out = Vec::with_capacity(s.len() / 4 * 3);
    let mut buf = 0u32;
    let mut bits = 0u32;
    let mut pad = 0usize;
    for c in s.bytes() {
        match c {
            b'=' => {
                pad += 1;
                continue;
            }
            b'\n' | b'\r' | b' ' | b'\t' => continue,
            _ => {}
        }
        if pad > 0 {
            return None;
        }
        let v = rev[c as usize];
        if v == 255 {
            return None;
        }
        buf = (buf << 6) | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xFF) as u8);
        }
    }
    Some(out)
}

/// Wrap raw 24 kHz mono 16-bit PCM in a RIFF/WAVE header.
fn wav_wrap(pcm: &[u8]) -> Vec<u8> {
    let (rate, channels, bits) = (TTS_SAMPLE_RATE, 1u16, 16u16);
    let byte_rate = rate * channels as u32 * (bits as u32 / 8);
    let len = pcm.len() as u32;
    let mut v = Vec::with_capacity(44 + pcm.len());
    v.extend_from_slice(b"RIFF");
    v.extend_from_slice(&(36 + len).to_le_bytes());
    v.extend_from_slice(b"WAVEfmt ");
    v.extend_from_slice(&16u32.to_le_bytes());
    v.extend_from_slice(&1u16.to_le_bytes()); // PCM
    v.extend_from_slice(&channels.to_le_bytes());
    v.extend_from_slice(&rate.to_le_bytes());
    v.extend_from_slice(&byte_rate.to_le_bytes());
    v.extend_from_slice(&(channels * bits / 8).to_le_bytes()); // block align
    v.extend_from_slice(&bits.to_le_bytes());
    v.extend_from_slice(b"data");
    v.extend_from_slice(&len.to_le_bytes());
    v.extend_from_slice(pcm);
    v
}

/// file:// URL for a path with minimal percent-encoding (std only).
fn file_url(path: &Path) -> String {
    let mut url = String::from("file://");
    for b in path.to_string_lossy().bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b'.' | b'-' | b'_' | b'~' => {
                url.push(b as char)
            }
            _ => url.push_str(&format!("%{b:02X}")),
        }
    }
    url
}

/// Bare `announce` (no arguments): open the celebration page
/// (Downloads override `celebrate.html`, else the embedded copy) in the
/// default browser.
fn celebrate_url() -> Result<String, String> {
    let path = celebrate_path()?;
    if !path.is_file() {
        return Err(format!("celebrate page not found: {}", path.display()));
    }
    Ok(file_url(&path))
}

/// Path to the celebration page: `~/Downloads/html-message-pages/celebrate.html`
/// when present, else the embedded copy extracted to the temp dir.
fn celebrate_path() -> Result<PathBuf, String> {
    celebrate_path_in(&home_dir()?)
}

fn celebrate_path_in(home: &Path) -> Result<PathBuf, String> {
    let override_path = profile_dir(home).join("celebrate.html");
    if override_path.is_file() {
        return Ok(override_path);
    }
    Ok(embedded_pages_dir()?.join("celebrate.html"))
}

/// `announce config` — interactive terminal menu (TTY) or print the current
/// config (no TTY). Subcommands: `config show`, `config path`,
/// `config set <key> <value>`.
fn run_config(args: &[String]) -> ExitCode {
    match args.get(1).map(String::as_str) {
        None => {
            if std::io::stdin().is_terminal() {
                config_menu()
            } else {
                config_print();
                ExitCode::SUCCESS
            }
        }
        Some("show") => config_print(),
        Some("path") => {
            // Must work even with a broken or unusable config: the whole
            // point is telling the user WHERE the config lives.
            match config::config_path() {
                Ok(p) => println!("{}", p.display()),
                Err(e) => {
                    eprintln!("announce: {e}");
                    return ExitCode::FAILURE;
                }
            }
            ExitCode::SUCCESS
        }
        Some("set") => match (
            args.get(2).map(String::as_str),
            args.get(3).map(String::as_str),
        ) {
            (Some(key), Some(value)) => config_set(key, value),
            _ => {
                eprintln!("usage: announce config set <key> <value>");
                ExitCode::FAILURE
            }
        },
        Some(other) => {
            eprintln!("announce: unknown config command '{other}' (use show, path, set)");
            ExitCode::FAILURE
        }
    }
}

/// Print the current config as JSON (or the load error, naming file+key).
/// Fails the process when the config cannot be loaded — a silent success
/// would leave scripts trusting output that was never produced.
fn config_print() -> ExitCode {
    match config::Config::load() {
        Ok(c) => match serde_json::to_string_pretty(&c.to_value()) {
            Ok(json) => {
                println!("{json}");
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("announce: cannot serialize config: {e}");
                ExitCode::FAILURE
            }
        },
        Err(e) => {
            eprintln!("announce: {e}");
            ExitCode::FAILURE
        }
    }
}

/// `announce config set <key> <value>` — validate, save atomically,
/// preserving unknown keys.
fn config_set(key: &str, value: &str) -> ExitCode {
    let result = config::Config::load().and_then(|mut c| {
        c.apply(key, value)?;
        c.save()?;
        Ok(c)
    });
    match result {
        Ok(_) => {
            let where_ = config::config_path()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|e| e);
            println!("saved {key} = {value} to {where_}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("announce: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Read one trimmed stdin line (interactive menu).
fn prompt_line(prompt: &str) -> Option<String> {
    print!("{prompt}");
    let _ = std::io::stdout().flush();
    let mut line = String::new();
    match std::io::stdin().read_line(&mut line) {
        Ok(0) | Err(_) => None,
        Ok(_) => Some(line.trim().to_string()),
    }
}

/// Generic sample sentence used by the config menu's voice preview.
const VOICE_SAMPLE_TEXT: &str = "Hello, this is announce speaking with your selected voice.";

/// Interactive numbered terminal menu: pick a voice (with a sample), edit
/// settings, save. Runs only when stdin is a TTY.
fn config_menu() -> ExitCode {
    let mut cfg = match config::Config::load() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("announce: {e}");
            return ExitCode::FAILURE;
        }
    };
    println!(
        "announce config — editing {}",
        config::config_path()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|e| e)
    );
    loop {
        println!("\nCurrent settings:");
        println!(
            "  1) voice:             {}",
            cfg.voice.as_deref().unwrap_or("(default)")
        );
        println!(
            "  2) model:             {}",
            cfg.model.as_deref().unwrap_or("(default)")
        );
        println!(
            "  3) song:              {}",
            cfg.song.as_deref().unwrap_or("(none)")
        );
        println!(
            "  4) song_library:      {}",
            config::effective_song_library(
                cfg.song_library.as_deref(),
                &home_dir().unwrap_or_default()
            )
            .display()
        );
        println!("  5) ding:              {}", cfg.ding);
        println!("  6) speech_volume:     {}", cfg.speech_volume);
        println!("  7) song_volume:       {}", cfg.song_volume);
        println!("  8) ding_volume:       {}", cfg.ding_volume);
        println!("  9) speech_timeout_secs: {}", cfg.speech_timeout_secs);
        println!("  10) sample the current voice");
        println!("  s) save");
        println!("  q) quit");
        let Some(choice) = prompt_line("choice> ") else {
            break;
        };
        match choice.as_str() {
            "1" => {
                println!("Verified voices for {}:", config::DEFAULT_TTS_MODEL);
                for (i, v) in config::KNOWN_VOICES.iter().enumerate() {
                    println!("  {}) {}", i + 1, v);
                }
                println!("(Any other voice id is accepted with a warning — type it directly.)");
                match prompt_line("voice (number or id, blank to cancel)> ") {
                    Some(v) if !v.is_empty() => {
                        let id = match v.parse::<usize>() {
                            Ok(n) if n >= 1 && n <= config::KNOWN_VOICES.len() => {
                                config::KNOWN_VOICES[n - 1].to_string()
                            }
                            _ => v,
                        };
                        if let Err(e) = cfg.apply("voice", &id) {
                            eprintln!("announce: {e}");
                        }
                    }
                    _ => {}
                }
            }
            "2" | "3" | "4" | "6" | "7" | "8" | "9" => {
                let key = match choice.as_str() {
                    "2" => "model",
                    "3" => "song",
                    "4" => "song_library",
                    "6" => "speech_volume",
                    "7" => "song_volume",
                    "8" => "ding_volume",
                    _ => "speech_timeout_secs",
                };
                let hint = if key == "song" {
                    " (blank clears; name resolved in the song library)"
                } else if key == "song_library" {
                    " (blank clears; ~ paths allowed; where song names resolve)"
                } else if key == "model" {
                    " (blank = default)"
                } else {
                    ""
                };
                if let Some(v) = prompt_line(&format!("{key}{hint}> "))
                    && let Err(e) = cfg.apply(key, &v)
                {
                    eprintln!("announce: {e}");
                }
            }
            "5" => {
                if let Some(v) = prompt_line("ding true/false> ")
                    && let Err(e) = cfg.apply("ding", &v)
                {
                    eprintln!("announce: {e}");
                }
            }
            "10" => {
                // Live preview: fetch the sample sentence for the current
                // voice and play it through the real effects.
                let opts = AnnounceOpts::resolve(true, cfg.voice.as_deref(), &cfg);
                let mut real = RealEffects;
                match real.prepare_speech(VOICE_SAMPLE_TEXT, &opts) {
                    Ok(path) => {
                        if let Err(e) = real.play_prepared(&path, opts.speech_volume) {
                            eprintln!("announce: {e}");
                        }
                        let _ = fs::remove_file(&path);
                    }
                    Err(e) => eprintln!("announce: {e}"),
                }
            }
            "s" => match cfg.save() {
                Ok(()) => {
                    println!(
                        "saved to {}",
                        config::config_path()
                            .map(|p| p.display().to_string())
                            .unwrap_or_else(|e| e)
                    );
                    return ExitCode::SUCCESS;
                }
                Err(e) => eprintln!("announce: {e}"),
            },
            "q" | "" => {
                return ExitCode::SUCCESS;
            }
            other => eprintln!("unknown choice '{other}'"),
        }
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_profile_dir(tag: &str, files: &[&str]) -> PathBuf {
        let dir = env::temp_dir().join(format!("announce-test-{}-{tag}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        for f in files {
            fs::write(dir.join(f), "<html></html>").unwrap();
        }
        dir
    }

    #[test]
    fn resolves_by_name_alias_and_case_insensitively() {
        let dir = temp_profile_dir("ci", &["danger.html", "celebrate.html", "README.md"]);
        assert!(
            resolve_profile(&dir, "DANGER", None)
                .unwrap()
                .ends_with("danger.html")
        );
        // "celebration" resolves through its known filename keyword "celebrate"
        assert!(
            resolve_profile(&dir, "celebration", None)
                .unwrap()
                .ends_with("celebrate.html")
        );
        assert!(resolve_profile(&dir, "nope", None).is_err());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn versions_are_ordinals_and_default_is_last() {
        let dir = temp_profile_dir("vers", &["danger-a.html", "danger-b.html"]);
        assert!(
            resolve_profile(&dir, "danger", None)
                .unwrap()
                .ends_with("danger-b.html")
        );
        assert!(
            resolve_profile(&dir, "danger", Some("1"))
                .unwrap()
                .ends_with("danger-a.html")
        );
        assert!(
            resolve_profile(&dir, "danger", Some("v2"))
                .unwrap()
                .ends_with("danger-b.html")
        );
        let err = resolve_profile(&dir, "danger", Some("3")).unwrap_err();
        assert!(err.contains("versions found: 1, 2"));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn explicit_stem_labels_win_and_default_is_numeric_max() {
        let dir = temp_profile_dir(
            "stem",
            &["danger-v1.html", "danger-v2.html", "danger-v10.html"],
        );
        // explicit labels 1,2,10 — default is numeric max (v10), not lexical-last (v2)
        assert!(
            resolve_profile(&dir, "danger", None)
                .unwrap()
                .ends_with("danger-v10.html")
        );
        assert!(
            resolve_profile(&dir, "danger", Some("10"))
                .unwrap()
                .ends_with("danger-v10.html")
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn parse_flags_handles_both_forms_and_positionals() {
        let a: Vec<String> = ["--text", "hi there", "--voice"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let (text, voice, voice_id, song, _, _, rest) = parse_flags(&a).unwrap();
        assert_eq!(text.as_deref(), Some("hi there"));
        assert!(voice);
        assert!(voice_id.is_none());
        assert!(song.is_none());
        assert!(rest.is_empty());

        let a: Vec<String> = ["--text=eq form", "some/path"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let (text, voice, _, song, _, _, rest) = parse_flags(&a).unwrap();
        assert_eq!(text.as_deref(), Some("eq form"));
        assert!(!voice);
        assert!(song.is_none());
        assert_eq!(rest, vec!["some/path".to_string()]);

        let a: Vec<String> = ["--voice"].iter().map(|s| s.to_string()).collect();
        let (text, voice, _, _, _, _, _) = parse_flags(&a).unwrap();
        assert!(text.is_none());
        assert!(voice);

        // --voice-id in both forms; it does NOT turn speech on by itself
        let a: Vec<String> = ["--voice-id", "Ethan", "--text", "hi"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let (text, voice, voice_id, _, _, _, _) = parse_flags(&a).unwrap();
        assert_eq!(text.as_deref(), Some("hi"));
        assert!(!voice);
        assert_eq!(voice_id.as_deref(), Some("Ethan"));

        let a: Vec<String> = ["--voice-id=Ava", "--voice", "--text=go"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let (_, voice, voice_id, _, _, _, _) = parse_flags(&a).unwrap();
        assert!(voice);
        assert_eq!(voice_id.as_deref(), Some("Ava"));

        let a: Vec<String> = ["--voice-id"].iter().map(|s| s.to_string()).collect();
        assert!(parse_flags(&a).is_err());

        let a: Vec<String> = ["--song", "bubblegum-bolt", "--text", "go"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let (text, voice, _, song, _, _, rest) = parse_flags(&a).unwrap();
        assert_eq!(text.as_deref(), Some("go"));
        assert!(!voice);
        assert_eq!(song.as_deref(), Some("bubblegum-bolt"));
        assert!(rest.is_empty());

        let a: Vec<String> = ["--song=/tmp/x.mp3"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let (_, _, _, song, _, _, _) = parse_flags(&a).unwrap();
        assert_eq!(song.as_deref(), Some("/tmp/x.mp3"));

        let a: Vec<String> = ["--song"].iter().map(|s| s.to_string()).collect();
        assert!(parse_flags(&a).is_err());

        let a: Vec<String> = ["--text", "hi", "--background", "aurora"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let (text, _, _, _, background, _, rest) = parse_flags(&a).unwrap();
        assert_eq!(text.as_deref(), Some("hi"));
        assert_eq!(background.as_deref(), Some("aurora"));
        assert!(rest.is_empty());

        let a: Vec<String> = ["--background=3", "--text=go"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let (_, _, _, _, background, _, _) = parse_flags(&a).unwrap();
        assert_eq!(background.as_deref(), Some("3"));

        let a: Vec<String> = ["--background"].iter().map(|s| s.to_string()).collect();
        assert!(parse_flags(&a).is_err());

        let a: Vec<String> = ["--theme", "milady", "--text", "hi"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let (text, _, _, _, background, theme, _) = parse_flags(&a).unwrap();
        assert_eq!(text.as_deref(), Some("hi"));
        assert!(background.is_none());
        assert_eq!(theme.as_deref(), Some("milady"));

        let a: Vec<String> = ["--theme=starfield"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let (_, _, _, _, _, theme, _) = parse_flags(&a).unwrap();
        assert_eq!(theme.as_deref(), Some("starfield"));

        let a: Vec<String> = ["--theme", "milady", "--background", "aurora"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert!(parse_flags(&a).unwrap_err().contains("cannot be combined"));

        let a: Vec<String> = ["--theme"].iter().map(|s| s.to_string()).collect();
        assert!(parse_flags(&a).is_err());
    }

    #[test]
    fn inject_background_lands_before_body_and_keeps_html_valid() {
        let page = "<html><body><div id=\"banner\"></div></body></html>";
        let out = inject_background(page, "<!-- css -->");
        assert_eq!(out.matches("</body>").count(), 1);
        let style = out.find("<style>").unwrap();
        let body = out.rfind("</body>").unwrap();
        assert!(style < body);
        assert!(out.contains("<!-- css -->"));
        // no-</body> pages: snippet appended at the end (same fallback as
        // inject_text)
        let page = "<html><div></div></html>";
        let out = inject_background(page, "x");
        assert!(out.contains("<style>\nx\n</style>"));
        assert!(out.ends_with("</style>\n"));
    }

    #[test]
    fn html_escape_neutralizes_markup() {
        assert_eq!(
            html_escape("<b class='x'>&\""),
            "&lt;b class=&#39;x&#39;&gt;&amp;&quot;"
        );
        assert_eq!(html_escape("plain text-1.0"), "plain text-1.0");
    }

    #[test]
    fn inject_text_lands_before_body_and_escapes() {
        let page = "<html><body><div id=\"banner\"></div><script>x();</script></body></html>";
        let out = inject_text(page, "a<b>&'\"");
        let before = out.rfind("</body>").unwrap();
        let marker = out
            .find("b.innerHTML='a&lt;b&gt;&amp;&#39;&quot;'")
            .unwrap();
        assert!(marker < before);
        // injected script comes after the page's own script, so the override wins
        assert!(out.find("x();").unwrap() < marker);
        let no_body = "<html><div id=\"banner\"></div></html>";
        assert!(inject_text(no_body, "hi").ends_with("b.innerHTML='hi';})();</script>\n"));
    }

    #[test]
    fn b64_decode_roundtrips_and_rejects_garbage() {
        assert_eq!(b64_decode("aGVsbG8=").unwrap(), b"hello");
        assert_eq!(b64_decode("aGVsbG8h").unwrap(), b"hello!");
        assert_eq!(b64_decode("aGVs\nbG8=").unwrap(), b"hello");
        assert!(b64_decode("a*b").is_none());
        assert!(b64_decode("a=x").is_none());
    }

    #[test]
    fn wav_wrap_produces_valid_44byte_header() {
        let wav = wav_wrap(&[0u8; 100]);
        assert_eq!(wav.len(), 144);
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(&wav[36..40], b"data");
        // data chunk size == 100
        assert_eq!(u32::from_le_bytes(wav[40..44].try_into().unwrap()), 100);
        // RIFF size == 36 + 100
        assert_eq!(u32::from_le_bytes(wav[4..8].try_into().unwrap()), 136);
        // sample rate 24000, mono, 16-bit
        assert_eq!(u32::from_le_bytes(wav[24..28].try_into().unwrap()), 24000);
        assert_eq!(u16::from_le_bytes(wav[22..24].try_into().unwrap()), 1);
        assert_eq!(u16::from_le_bytes(wav[34..36].try_into().unwrap()), 16);
    }

    #[test]
    fn extract_audio_concatenates_delta_chunks() {
        let sse = "data: {\"choices\":[{\"delta\":{\"content\":\"hi\"}}]}\n\n\
                   data: {\"choices\":[{\"delta\":{\"audio\":{\"data\":\"aGVsbG8=\"}}}]}\
                   \n\ndata: {\"choices\":[{\"delta\":{\"audio\":{\"data\":\"IQ==\"}}}]}\
                   \n\ndata: [DONE]\n";
        assert_eq!(extract_audio(sse).unwrap(), b"hello!");
        assert!(extract_audio("data: {\"usage\":{}}\n\ndata: [DONE]\n").is_err());
    }

    #[test]
    fn tts_body_carries_model_voice_and_escaped_text() {
        let body = tts_request_body("say \"hi\"", "Cherry", "qwen3-omni-flash");
        assert!(body.contains("\"model\":\"qwen3-omni-flash\""));
        assert!(body.contains("\"voice\":\"Cherry\""));
        assert!(body.contains("\"stream\":true"));
        assert!(body.contains("\"modalities\":[\"text\",\"audio\"]"));
        assert!(body.contains("say \\\"hi\\\""));
        assert!(!body.contains("QWEN_API_KEY"));
        // config/flag layers flow through as parameters
        let body = tts_request_body("go", "Ethan", "qwen3-tts-flash");
        assert!(body.contains("\"model\":\"qwen3-tts-flash\""));
        assert!(body.contains("\"voice\":\"Ethan\""));
    }

    #[test]
    fn default_model_uses_the_speech_synthesizer_request() {
        let (path, body) = tts_request("say \"hi\"", "Ava", config::DEFAULT_TTS_MODEL);
        assert_eq!(path, "/api/v1/services/audio/tts/SpeechSynthesizer");
        let v: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(v["model"], config::DEFAULT_TTS_MODEL);
        assert_eq!(v["input"]["text"], "say \"hi\"");
        assert_eq!(v["input"]["voice"], "Ava_v3.1");
        assert_eq!(v["input"]["format"], "pcm");
        assert_eq!(v["input"]["sample_rate"], 24000);
        // the previous model still goes to chat completions
        let (path, body) = tts_request("hi", "Cherry", "qwen3-omni-flash");
        assert_eq!(path, "/compatible-mode/v1/chat/completions");
        assert!(body.contains("\"voice\":\"Cherry\""));
    }

    /// Live check of both speech paths. Needs an API key and plays audio:
    /// `cargo test live_speech -- --ignored`.
    #[test]
    #[ignore = "calls the speech service and plays audio"]
    fn live_speech_prepares_and_streams() {
        let mut opts = AnnounceOpts::resolve(true, None, &config::Config::default());
        let text = "Build finished. Should I deploy now?";
        let wav = prepare_speech_wav(text, &opts).unwrap();
        assert!(fs::metadata(&wav).unwrap().len() > 48_000);
        play_prepared_wav(&wav, 100).unwrap();
        fs::remove_file(&wav).unwrap();
        stream_speech(text, &opts).unwrap();

        opts.voice_id = "Cherry".into();
        let err = prepare_speech_wav(text, &opts).unwrap_err();
        assert!(
            err.contains("Cherry") && err.contains("InvalidParameter"),
            "{err}"
        );

        // The plus model works with its own default voice.
        opts.model = "qwen-audio-3.1-tts-plus".into();
        opts.voice_id = config::effective_voice_id(None, None, &opts.model);
        fs::remove_file(prepare_speech_wav(text, &opts).unwrap()).unwrap();

        // The previous model still works when it is asked for.
        opts.voice_id = "Cherry".into();
        opts.model = "qwen3-omni-flash".into();
        fs::remove_file(prepare_speech_wav(text, &opts).unwrap()).unwrap();
    }

    #[test]
    fn sse_lines_parse_with_and_without_a_space() {
        assert_eq!(sse_payload("data:{}\n"), Some("{}"));
        assert_eq!(sse_payload("data: {}\r\n"), Some("{}"));
        assert_eq!(sse_payload("data: [DONE]"), None);
        assert_eq!(sse_payload("event:result"), None);
        let sse = "id:1\nevent:result\n:HTTP_STATUS/200\n\
                   data:{\"output\":{\"type\":\"sentence-begin\",\"audio\":{\"data\":\"\"}}}\n\n\
                   data:{\"output\":{\"audio\":{\"data\":\"aGVsbG8=\"}}}\n";
        assert_eq!(extract_audio(sse).unwrap(), b"hello");
    }

    #[test]
    fn service_errors_are_read_from_both_error_shapes() {
        assert_eq!(
            service_error(r#"{"request_id":"x","code":"InvalidParameter","message":"bad voice"}"#),
            Some("InvalidParameter: bad voice".into())
        );
        assert_eq!(
            service_error(r#"{"error":{"code":"limit","message":"slow down"}}"#),
            Some("limit: slow down".into())
        );
        assert_eq!(
            service_error(r#"{"output":{"audio":{"data":"aGk="}}}"#),
            None
        );
        assert_eq!(service_error(r#"{"choices":[],"error":null}"#), None);
        // HTTP error bodies: an SSE event, or JSON spread over lines
        for body in [
            "id:1\nevent:result\n:HTTP_STATUS/400\ndata:{\"code\":\"Bad\",\"message\":\"voice\"}\n",
            "{\n  \"code\": \"Bad\",\n  \"message\": \"voice\"\n}",
        ] {
            assert_eq!(error_detail(body), Some("Bad: voice".into()));
        }
    }

    /// Regression (2026-12-22): the old prompt ("Do not respond or converse")
    /// let qwen3-omni-flash ANSWER instruction-like input instead of reading
    /// it — "Should I deploy now?" produced 23.4 s of unprompted advice
    /// (1,125,120 PCM bytes) where ~1.4 s was intended. The system prompt must
    /// keep the read-verbatim-even-if-a-question clauses; softening them back
    /// reintroduces conversational drift. (Offline assertion of the request
    /// body only; the live A/B evidence is recorded on TTS_SYSTEM_PROMPT.)
    #[test]
    fn tts_system_prompt_forbids_answering_not_just_conversing() {
        assert!(TTS_SYSTEM_PROMPT.contains("not a chatbot"));
        assert!(TTS_SYSTEM_PROMPT.contains("verbatim"));
        assert!(TTS_SYSTEM_PROMPT.contains("never answer, advise, or converse"));
        // the question-shaped input itself must reach the body untouched
        let body = tts_request_body("Should I deploy now?", "Cherry", "qwen3-omni-flash");
        assert!(body.contains("Should I deploy now?"));
        assert!(body.contains("never answer, advise, or converse"));
    }

    #[test]
    fn json_escape_escapes_quotes_and_controls() {
        assert_eq!(json_escape("a\"b\\c\nd"), "a\\\"b\\\\c\\nd");
        assert_eq!(json_escape("\u{1}"), "\\u0001");
        assert_eq!(json_escape("ok"), "ok");
    }

    fn temp_song_dir(tag: &str, files: &[&str]) -> PathBuf {
        let dir = env::temp_dir().join(format!("announce-songs-{}-{tag}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        for f in files {
            fs::write(dir.join(f), b"id3").unwrap();
        }
        dir
    }

    #[test]
    fn song_resolves_exact_stem_case_insensitively() {
        let dir = temp_song_dir("exact", &["bubblegum-bolt.mp3", "amber-drift.mp3"]);
        assert!(
            resolve_song_in(&dir, "bubblegum-bolt")
                .unwrap()
                .ends_with("bubblegum-bolt.mp3")
        );
        assert!(
            resolve_song_in(&dir, "BUBBLEGUM-BOLT")
                .unwrap()
                .ends_with("bubblegum-bolt.mp3")
        );
        // full filename with extension also matches
        assert!(
            resolve_song_in(&dir, "amber-drift.mp3")
                .unwrap()
                .ends_with("amber-drift.mp3")
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn song_substring_matches_uniquely_and_errors_when_ambiguous() {
        let dir = temp_song_dir(
            "partial",
            &[
                "ambient-cafe.mp3",
                "ambient-clock-ticking.mp3",
                "lullaby.mp3",
            ],
        );
        // unique substring
        assert!(
            resolve_song_in(&dir, "cafe")
                .unwrap()
                .ends_with("ambient-cafe.mp3")
        );
        // ambiguous substring
        let err = resolve_song_in(&dir, "ambient").unwrap_err();
        assert!(err.contains("ambiguous song 'ambient'"), "{err}");
        // unknown
        let err = resolve_song_in(&dir, "nope").unwrap_err();
        assert!(err.contains("unknown song 'nope'"), "{err}");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn song_skips_hidden_files() {
        let dir = temp_song_dir("hidden", &[".secret-song.mp3", "visible.mp3"]);
        // hidden files never match, even exactly
        assert!(resolve_song_in(&dir, "secret-song").is_err());
        assert!(resolve_song_in(&dir, "visible").is_ok());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn song_absolute_path_only_under_library() {
        let dir = temp_song_dir("abspath", &["inside.mp3"]);
        let inside = dir.join("inside.mp3");
        // resolve_song_in canonicalizes (macOS /var → /private/var), so compare canonically
        assert_eq!(
            resolve_song_in(&dir, inside.to_str().unwrap()).unwrap(),
            inside.canonicalize().unwrap()
        );

        // outside the library → refused
        let outside = temp_song_dir("outside-lib", &["outside.mp3"]);
        let opath = outside.join("outside.mp3");
        let err = resolve_song_in(&dir, opath.to_str().unwrap()).unwrap_err();
        assert!(err.contains("must live under"), "{err}");

        // missing path → not found
        assert!(resolve_song_in(&dir, "/no/such/file.mp3").is_err());
        // non-mp3 under the library → refused
        fs::write(dir.join("notes.txt"), b"hi").unwrap();
        let err = resolve_song_in(&dir, dir.join("notes.txt").to_str().unwrap()).unwrap_err();
        assert!(err.contains("not an .mp3"), "{err}");

        fs::remove_dir_all(&dir).unwrap();
        fs::remove_dir_all(&outside).unwrap();
    }

    #[test]
    fn audio_from_line_decodes_one_chunk_and_skips_non_audio() {
        assert_eq!(
            audio_from_line("{\"choices\":[{\"delta\":{\"audio\":{\"data\":\"aGVsbG8=\"}}}]}")
                .unwrap(),
            b"hello"
        );
        assert_eq!(audio_from_line("{\"usage\":{}}"), None,);
        assert_eq!(
            audio_from_line("{\"choices\":[{\"delta\":{\"content\":\"hi\"}}]}"),
            None
        );
    }

    fn temp_pid_path(tag: &str) -> PathBuf {
        let p = env::temp_dir().join(format!("announce-pids-test-{}-{tag}", std::process::id()));
        let _ = fs::remove_file(&p);
        p
    }

    #[test]
    fn pid_registry_roundtrip_parse_and_remove() {
        let path = temp_pid_path("rt");
        // empty registry → parse yields nothing
        assert!(parse_pid_lines("").is_empty());

        record_pid(&path, 101, "afplay");
        record_pid(&path, 202, "ffplay");
        assert_eq!(
            parse_pid_lines(&fs::read_to_string(&path).unwrap()),
            vec![(101, "afplay".to_string()), (202, "ffplay".to_string())]
        );

        remove_pid(&path, 101);
        assert_eq!(
            parse_pid_lines(&fs::read_to_string(&path).unwrap()),
            vec![(202, "ffplay".to_string())]
        );
        // last entry removed → file is deleted (nothing playing next time)
        remove_pid(&path, 202);
        assert!(!path.exists());
        // removing from a missing file is a no-op
        remove_pid(&path, 202);
        fs::remove_file(&path).ok();
    }

    #[test]
    fn pid_parse_skips_malformed_lines() {
        let entries = parse_pid_lines("12 afplay\nnot-a-pid ffplay\n\n99 lone-pid extra\nabc\n");
        assert_eq!(
            entries,
            vec![(12, "afplay".to_string()), (99, "lone-pid".to_string())]
        );
    }

    #[test]
    fn player_name_check_rejects_non_players() {
        assert!(is_player_name("ffplay"));
        assert!(is_player_name("afplay"));
        assert!(is_player_name("AFPLAY")); // case-insensitive
        assert!(is_player_name("/usr/bin/afplay")); // full path form
        assert!(is_player_name("/opt/homebrew/bin/ffplay"));
        // reused PID now owned by something else → rejected
        assert!(!is_player_name("sh"));
        assert!(!is_player_name("/bin/zsh"));
        assert!(!is_player_name("announce"));
        assert!(!is_player_name(""));
        // basename helper
        assert_eq!(comm_basename("/usr/bin/afplay"), "afplay");
        assert_eq!(comm_basename("ffplay"), "ffplay");
    }

    #[test]
    fn stop_playback_with_no_registry_reports_nothing() {
        // No pid file for this test's PID-space → nothing playing.
        let _ = fs::remove_file(pid_file());
        assert_eq!(stop_playback(), "nothing playing");
    }

    #[test]
    fn stop_never_targets_self_parent_or_zero() {
        // PID 0 would signal this process's whole group — always forbidden.
        assert!(is_forbidden_target(0, 42, Some(7)));
        assert!(is_forbidden_target(0, 42, None));
        // own PID
        assert!(is_forbidden_target(42, 42, Some(7)));
        assert!(is_forbidden_target(42, 42, None));
        // parent PID
        assert!(is_forbidden_target(7, 42, Some(7)));
        // unknown parent (ps failed) → parent check degrades, others still hold
        assert!(!is_forbidden_target(7, 42, None));
        // a real player PID is never forbidden
        assert!(!is_forbidden_target(999, 42, Some(7)));
        assert!(!is_forbidden_target(999, 42, None));
    }

    // --- Audio-first ordering (Effects recorder; no network/browser/audio) --

    struct Recorder {
        events: Vec<String>,
        fail_prepare: bool,
        fail_page_url: bool,
        fail_open: bool,
        /// Path of the (real) temp WAV `prepare_speech` creates on success,
        /// so leak tests can watch it get cleaned up.
        prepared_path: PathBuf,
    }

    /// Per-call unique suffix for test WAV paths — process id alone would
    /// collide if two tests in this process ran concurrently.
    static RECORDER_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

    impl Recorder {
        fn new(fail_prepare: bool) -> Recorder {
            Recorder {
                events: Vec::new(),
                fail_prepare,
                fail_page_url: false,
                fail_open: false,
                prepared_path: env::temp_dir().join(format!(
                    "announce-ordering-test-{}-{}.wav",
                    std::process::id(),
                    RECORDER_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
                )),
            }
        }
    }

    impl Effects for Recorder {
        fn page_url(
            &mut self,
            target: PageTarget,
            _text: &str,
        ) -> Result<(String, String), String> {
            if self.fail_page_url {
                return Err("voice: cannot stage page".into());
            }
            let name = match target {
                PageTarget::Celebrate { .. } => "celebrate",
                PageTarget::Profile { name } => name,
            };
            self.events.push(format!("page:{name}"));
            Ok(("file:///open".into(), "file:///report".into()))
        }
        fn ding(&mut self, _volume_pct: u64) {
            self.events.push("ding".into());
        }
        fn open_page(&mut self, _url: &str) -> Result<(), String> {
            if self.fail_open {
                return Err("failed to open browser: no browser".into());
            }
            self.events.push("open".into());
            Ok(())
        }
        fn start_song(&mut self, path: &Path, _volume_pct: u64) {
            self.events.push(format!("song:{}", path.display()));
        }
        fn prepare_speech(&mut self, _text: &str, _opts: &AnnounceOpts) -> Result<PathBuf, String> {
            self.events.push("prepare".into());
            if self.fail_prepare {
                Err("voice: HTTP 429".into())
            } else {
                // A real file: the orchestrator must remove it if the run
                // fails before playback.
                fs::write(&self.prepared_path, b"RIFF-test").unwrap();
                Ok(self.prepared_path.clone())
            }
        }
        fn play_prepared(&mut self, path: &Path, _volume_pct: u64) -> Result<(), String> {
            self.events.push("play".into());
            let _ = fs::remove_file(path); // mirrors RealEffects' post-play cleanup
            Ok(())
        }
        fn stream_speech(&mut self, _text: &str, _opts: &AnnounceOpts) -> Result<(), String> {
            self.events.push("stream".into());
            Ok(())
        }
    }

    fn ordering_opts() -> AnnounceOpts {
        AnnounceOpts {
            voice: true,
            voice_id: "Cherry".into(),
            model: "qwen3-omni-flash".into(),
            ding: true,
            speech_timeout_secs: 120,
            speech_volume: 100,
            song_volume: 100,
            ding_volume: 100,
        }
    }

    /// Same but with the ding suppressed (config `ding: false`).
    fn ordering_opts_no_ding() -> AnnounceOpts {
        let mut o = ordering_opts();
        o.ding = false;
        o
    }

    #[test]
    fn audio_first_ordering_prepare_then_ding_open_play() {
        let mut rec = Recorder::new(false);
        let url = run_announcement(
            &mut rec,
            "hello",
            PageTarget::Celebrate { background: None },
            None,
            &ordering_opts(),
        )
        .unwrap();
        assert_eq!(url, "file:///report");
        // prepare (complete audio) FIRST, then ding + open page + play.
        // page must exist before open, play strictly after open.
        let idx = |e: &str| rec.events.iter().position(|x| x == e).unwrap();
        assert_eq!(rec.events[0], "prepare", "order: {:?}", rec.events);
        assert!(
            idx("page:celebrate") < idx("open"),
            "order: {:?}",
            rec.events
        );
        assert!(idx("open") < idx("play"), "order: {:?}", rec.events);
    }

    #[test]
    fn danger_opens_at_once_and_streams_after() {
        let mut rec = Recorder::new(false);
        run_announcement(
            &mut rec,
            "hello",
            PageTarget::Profile { name: "danger" },
            None,
            &ordering_opts(),
        )
        .unwrap();
        // danger is the exception: NO prepare wait — page opens at once,
        // speech streams afterwards.
        assert_eq!(
            rec.events,
            vec![
                "page:danger".to_string(),
                "ding".to_string(),
                "open".to_string(),
                "stream".to_string()
            ]
        );
    }

    #[test]
    fn danger_with_song_still_fails_before_any_side_effect_at_the_caller() {
        // Song resolution/validation happens before run_announcement (see
        // main + handle_announce_call); this asserts the danger branch still
        // starts a pre-resolved song after opening, not before.
        let mut rec = Recorder::new(false);
        run_announcement(
            &mut rec,
            "hello",
            PageTarget::Profile { name: "danger" },
            Some(Path::new("/songs/a.mp3")),
            &ordering_opts(),
        )
        .unwrap();
        let open = rec.events.iter().position(|e| e == "open").unwrap();
        let song = rec
            .events
            .iter()
            .position(|e| e.starts_with("song:"))
            .unwrap();
        assert!(open < song, "order: {:?}", rec.events);
    }

    #[test]
    fn page_still_opens_when_speech_prepare_fails() {
        let mut rec = Recorder::new(true);
        let out = run_announcement(
            &mut rec,
            "hello",
            PageTarget::Celebrate { background: None },
            None,
            &ordering_opts(),
        );
        // Page opened anyway; prepare failure returned as the error after.
        assert!(
            rec.events.contains(&"open".to_string()),
            "order: {:?}",
            rec.events
        );
        assert_eq!(out.unwrap_err(), "voice: HTTP 429");
        // and no play of a nonexistent prepared file
        assert!(!rec.events.contains(&"play".to_string()));
    }

    #[test]
    fn non_danger_profile_also_prepares_before_open() {
        let mut rec = Recorder::new(false);
        run_announcement(
            &mut rec,
            "hello",
            PageTarget::Profile {
                name: "celebration",
            },
            None,
            &ordering_opts(),
        )
        .unwrap();
        assert_eq!(rec.events[0], "prepare", "order: {:?}", rec.events);
        assert!(rec.events.contains(&"open".to_string()));
        assert!(rec.events.last() == Some(&"play".to_string()));
    }

    #[test]
    fn song_starts_after_page_opens_and_volume_scale_maps_percent() {
        let mut rec = Recorder::new(false);
        run_announcement(
            &mut rec,
            "hello",
            PageTarget::Celebrate { background: None },
            Some(Path::new("/songs/a.mp3")),
            &ordering_opts(),
        )
        .unwrap();
        let open = rec.events.iter().position(|e| e == "open").unwrap();
        let song = rec
            .events
            .iter()
            .position(|e| e.starts_with("song:"))
            .unwrap();
        let play = rec.events.iter().position(|e| e == "play").unwrap();
        assert!(open < song && song < play, "order: {:?}", rec.events);
        assert_eq!(volume_scale(100), "1.00");
        assert_eq!(volume_scale(0), "0.00");
        assert_eq!(volume_scale(55), "0.55");
    }

    #[test]
    fn ding_false_suppresses_the_ding_in_the_normal_flow() {
        let mut rec = Recorder::new(false);
        run_announcement(
            &mut rec,
            "hello",
            PageTarget::Celebrate { background: None },
            None,
            &ordering_opts_no_ding(),
        )
        .unwrap();
        assert!(
            !rec.events.contains(&"ding".to_string()),
            "ding=false must not ding: {:?}",
            rec.events
        );
        // The rest of the announcement still happens.
        assert!(rec.events.contains(&"open".to_string()));
        assert!(rec.events.contains(&"play".to_string()));
    }

    #[test]
    fn ding_false_suppresses_the_ding_in_the_danger_flow() {
        let mut rec = Recorder::new(false);
        run_announcement(
            &mut rec,
            "hello",
            PageTarget::Profile { name: "danger" },
            None,
            &ordering_opts_no_ding(),
        )
        .unwrap();
        assert_eq!(
            rec.events,
            vec![
                "page:danger".to_string(),
                "open".to_string(),
                "stream".to_string()
            ],
            "ding=false must not ding in the danger flow"
        );
    }

    #[test]
    fn prepared_wav_is_removed_when_page_staging_fails() {
        let mut rec = Recorder::new(false);
        rec.fail_page_url = true;
        let out = run_announcement(
            &mut rec,
            "hello",
            PageTarget::Celebrate { background: None },
            None,
            &ordering_opts(),
        );
        assert!(out.is_err());
        assert!(
            !rec.prepared_path.exists(),
            "temp WAV leaked after page_url failure"
        );
    }

    #[test]
    fn prepared_wav_is_removed_when_open_page_fails() {
        let mut rec = Recorder::new(false);
        rec.fail_open = true;
        let out = run_announcement(
            &mut rec,
            "hello",
            PageTarget::Celebrate { background: None },
            None,
            &ordering_opts(),
        );
        assert!(out.is_err());
        assert!(
            !rec.prepared_path.exists(),
            "temp WAV leaked after open_page failure"
        );
    }

    #[test]
    fn voice_warning_fires_only_for_voice_on_with_unknown_id() {
        // Speech off: never warn, whatever the voice id.
        assert!(voice_warning(false, "Totally-Bogus", "qwen3-omni-flash").is_none());
        assert!(voice_warning(false, "Cherry", "some-other-model").is_none());
        // Speech on, verified voice, default model: no warning.
        assert!(voice_warning(true, "Ava", config::DEFAULT_TTS_MODEL).is_none());
        // Speech on, unknown voice, default model: warn, and name the model.
        let w = voice_warning(true, "Totally-Bogus", config::DEFAULT_TTS_MODEL).unwrap();
        assert!(w.contains("not in the verified voice list"), "warning: {w}");
        assert!(w.contains("Totally-Bogus"), "warning: {w}");
        // Another model: the known-voice list does not apply — say it cannot
        // be checked, never imply the voice is wrong (even a known voice).
        let w = voice_warning(true, "Totally-Bogus", "some-other-model").unwrap();
        assert!(w.contains("cannot be checked"), "warning: {w}");
        assert!(
            !w.contains("not in the verified voice list"),
            "warning: {w}"
        );
        assert!(w.contains("some-other-model"), "warning: {w}");
        assert!(w.contains("Totally-Bogus"), "warning: {w}");
        let w = voice_warning(true, "Cherry", "some-other-model").unwrap();
        assert!(w.contains("cannot be checked"), "warning: {w}");
    }

    #[test]
    fn prepare_ding_stages_content_atomically_without_piling_files() {
        let path = prepare_ding().expect("prepare_ding");
        // One stable content path, holding the real bytes.
        assert_eq!(path, env::temp_dir().join("announce-ding.wav"));
        let bytes = fs::read(&path).expect("read staged ding");
        assert_eq!(bytes, DING_WAV_BYTES);
        // Staging copies are gone — nothing accumulates in temp (staged
        // names carry a per-call counter after the pid, so match by prefix).
        let staged_prefix = format!("announce-ding-{}-", std::process::id());
        let leftovers: Vec<std::path::PathBuf> = fs::read_dir(env::temp_dir())
            .expect("list temp dir")
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .map(|n| n.to_string_lossy().starts_with(&staged_prefix))
                    .unwrap_or(false)
            })
            .collect();
        assert!(
            leftovers.is_empty(),
            "staging files left behind: {:?}",
            leftovers
        );
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn sweep_stale_page_dirs_removes_only_aged_entries() {
        let root = env::temp_dir().join(format!("announce-sweep-test-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        // A stale STRAY FILE (aged mtime 2h into the past) and a fresh dir.
        // Directories cannot be utimes-d via std, so the aged entry is a
        // file — the sweep handles both and the age check is identical.
        let old = root.join("announce-pages-999001");
        let fresh = root.join("announce-pages-999002");
        fs::write(&old, b"stray").unwrap();
        fs::create_dir_all(&fresh).unwrap();
        let f = std::fs::OpenOptions::new().write(true).open(&old).unwrap();
        let aged = std::time::SystemTime::now() - std::time::Duration::from_secs(7200);
        f.set_times(std::fs::FileTimes::new().set_modified(aged))
            .unwrap();
        drop(f);
        sweep_stale_page_dirs(&root);
        assert!(!old.exists(), "stale page entry must be swept");
        assert!(fresh.exists(), "fresh page dir must NEVER be swept");
        let _ = fs::remove_dir_all(&root);
    }

    /// Manual check (`cargo test -- --ignored`): run the real --background
    /// pipeline (read celebrate page → inject text + style) for aurora AND
    /// crt, write the temp pages, WITHOUT opening a browser. Asserts each
    /// carries its own keyframes + the transparent html,body override, and
    /// that the two pages' CSS actually differs.
    #[test]
    #[ignore]
    fn generates_temp_page_with_background_style() {
        let src = celebrate_path().expect("celebrate page");
        let html = fs::read_to_string(&src).expect("read celebrate page");
        let mut pages = Vec::new();
        for (bg, keyframes) in [("aurora", "announce-aurora"), ("crt", "announce-scan")] {
            let css = backgrounds::resolve(bg).unwrap_or_else(|e| panic!("{bg}: {e}"));
            let patched = inject_background(&inject_text(&html, "background check"), css);
            let path = env::temp_dir().join(format!("announce-{bg}-check.html"));
            fs::write(&path, &patched).unwrap_or_else(|e| panic!("write {}: {e}", path.display()));
            let out = fs::read_to_string(&path).unwrap();
            assert!(out.contains("<style>"), "{bg}: no style block injected");
            assert!(out.contains("announce-bg"), "{bg}: no background layer css");
            assert!(out.contains(keyframes), "{bg}: missing its keyframes");
            assert!(
                out.contains("html,body{background:transparent"),
                "{bg}: missing transparent body override"
            );
            assert!(out.contains("</body>"), "{bg}: closing </body> lost");
            assert_eq!(out.matches("</body>").count(), 1);
            pages.push((bg, out));
        }
        // the two rendered pages must not carry identical background CSS
        assert_ne!(pages[0].1, pages[1].1, "aurora and crt pages identical");
        assert!(
            !pages[0].1.contains("announce-scan"),
            "aurora page got crt keyframes"
        );
        assert!(
            !pages[1].1.contains("announce-aurora"),
            "crt page got aurora keyframes"
        );
        for (bg, _) in &pages {
            println!(
                "temp page written: {}",
                env::temp_dir()
                    .join(format!("announce-{bg}-check.html"))
                    .display()
            );
        }
    }
}

#[cfg(test)]
mod profile_text_tests {
    use super::*;

    #[test]
    fn percent_encode_keeps_unreserved_and_escapes_the_rest() {
        assert_eq!(percent_encode("Ab9-_.~"), "Ab9-_.~");
        assert_eq!(percent_encode("A b/é&="), "A%20b%2F%C3%A9%26%3D");
    }

    #[test]
    fn redirect_page_escapes_script_breakers() {
        let html = redirect_page("file:///x.html#banner-text=</script>\"\\");
        assert!(
            !html.contains("</script>\""),
            "script element can be closed: {html}"
        );
        assert!(html.contains("\\u003c/script>"));
        assert!(html.contains("location.replace("));
    }
}

#[cfg(test)]
mod portability_tests {
    use super::*;

    /// Fresh temp HOME with NO Downloads dir: every known profile resolves
    /// from the embedded pages and the generated text page builds from the
    /// embedded celebration page. No browser, audio, network or real HOME.
    fn fresh_home(tag: &str) -> PathBuf {
        let home = env::temp_dir().join(format!("announce-home-{}-{tag}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        fs::create_dir_all(&home).unwrap();
        home
    }

    /// Minimal percent-decode for a file:// URL produced by `file_url`.
    fn url_path(url: &str) -> PathBuf {
        let rest = url.strip_prefix("file://").expect("file url");
        let bytes = rest.as_bytes();
        let mut out = Vec::new();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'%' && i + 2 < bytes.len() {
                out.push(u8::from_str_radix(&rest[i + 1..i + 3], 16).expect("percent escape"));
                i += 3;
            } else {
                out.push(bytes[i]);
                i += 1;
            }
        }
        PathBuf::from(String::from_utf8(out).unwrap())
    }

    #[test]
    fn embedded_pages_resolve_all_profiles_with_fresh_home() {
        let home = fresh_home("profiles");
        assert!(
            !profile_dir(&home).exists(),
            "test home must have no Downloads"
        );
        for (name, _) in &KNOWN_PROFILES {
            let path = get_profile_in(&home, name, None).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert!(path.is_file(), "{name}: resolved path missing: {path:?}");
            let html = fs::read_to_string(&path).unwrap();
            // every page parses its text from the #banner-text fragment
            assert!(
                html.contains("p.get('banner-text') || p.get('banner_text')"),
                "{name}: banner-text script block missing"
            );
        }
        fs::remove_dir_all(&home).unwrap();
    }

    /// The announcement text is in the HTML, so the card is readable with
    /// JavaScript off. Markup in the message is escaped.
    #[test]
    fn milady_message_is_in_the_html() {
        let home = fresh_home("milady");
        let (_open, report) = profile_text_page_url_in(&home, "milady", "PASTEL <hi>").unwrap();
        let file = report.split('#').next().unwrap();
        let html = fs::read_to_string(url_path(file)).unwrap();
        assert!(
            html.contains("<div id=\"banner\">PASTEL &lt;hi&gt;</div>"),
            "message was not written into the banner: {html}"
        );
        assert!(html.contains("prefers-reduced-motion"), "{html}");
        assert!(
            !html.contains("url("),
            "milady page must not request a file"
        );
        assert!(html.contains("<h1>milady</h1>"));
        assert!(html.contains("aria-current=\"true\">milady</strong>"));
        fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn downloads_override_wins_over_embedded() {
        let home = fresh_home("override");
        let dir = profile_dir(&home);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("danger.html"), "<html>OVERRIDE-MARKER</html>").unwrap();
        let path = get_profile_in(&home, "danger", None).unwrap();
        assert!(path.starts_with(&dir), "override dir must win: {path:?}");
        assert!(
            fs::read_to_string(&path)
                .unwrap()
                .contains("OVERRIDE-MARKER"),
            "resolved the embedded copy instead of the Downloads override"
        );
        fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn text_page_builds_from_embedded_celebrate_without_downloads() {
        let home = fresh_home("textpage");
        assert!(!profile_dir(&home).exists());
        // the celebration base resolves to the embedded copy
        let base = celebrate_path_in(&home).unwrap();
        assert!(base.is_file(), "embedded celebrate page missing: {base:?}");
        assert!(
            base.starts_with(env::temp_dir()),
            "base must be the temp copy"
        );
        // the generated text page is written and carries the injected text
        let url = text_page_url_in(&home, "PORTABLE-HELLO", None).unwrap();
        let path = url_path(&url);
        assert!(path.is_file(), "generated page missing: {path:?}");
        let html = fs::read_to_string(&path).unwrap();
        assert!(
            html.contains("PORTABLE-HELLO"),
            "text not injected into generated page"
        );
        assert!(
            html.contains("p.get('banner-text')"),
            "generated page lost the celebration text contract"
        );
        fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn missing_song_library_clear_error_for_names_absolute_paths_still_work() {
        let missing = env::temp_dir().join(format!("announce-no-lib-{}", std::process::id()));
        let _ = fs::remove_dir_all(&missing);
        // name lookup without a library: clear error, not a panic
        let err = resolve_song_in(&missing, "some-song").unwrap_err();
        assert!(
            err.contains("cannot read song library")
                && err.contains(&missing.display().to_string()),
            "{err}"
        );
        // an explicit existing .mp3 path still resolves with no library
        let dir = env::temp_dir().join(format!("announce-libless-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let abs = dir.join("somewhere.mp3");
        fs::write(&abs, b"id3").unwrap();
        assert_eq!(
            resolve_song_in(&missing, abs.to_str().unwrap()).unwrap(),
            abs.canonicalize().unwrap()
        );
        // but a missing path still fails clearly
        assert!(resolve_song_in(&missing, "/no/such/song.mp3").is_err());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn each_embedded_page_carries_the_banner_text_script_block() {
        // The copies in assets/pages must keep the pages' text contract:
        // every page parses #banner-text from the URL fragment (the exact
        // script block shipped in the author's ~/Downloads set).
        for (fname, html) in &EMBEDDED_PAGES {
            assert!(
                html.contains("p.get('banner-text') || p.get('banner_text')"),
                "{fname}: banner-text script block missing or altered"
            );
        }
    }

    #[test]
    fn no_tracked_file_contains_a_personal_absolute_path() {
        // Built from parts so this source file itself stays free of the
        // literal this test exists to reject.
        let needle = concat!("/", "Users", "/");
        let out = std::process::Command::new("git")
            .args(["-C", env!("CARGO_MANIFEST_DIR"), "ls-files", "-z"])
            .output()
            .expect("git ls-files");
        assert!(out.status.success(), "git ls-files failed");
        let mut offenders = Vec::new();
        for f in out.stdout.split(|b| *b == 0) {
            if f.is_empty() {
                continue;
            }
            let path =
                Path::new(env!("CARGO_MANIFEST_DIR")).join(String::from_utf8_lossy(f).as_ref());
            let Ok(bytes) = fs::read(&path) else {
                continue; // unreadable (e.g. submodule gitlink) — skip
            };
            let text = String::from_utf8_lossy(&bytes);
            if text.contains(needle) {
                offenders.push(String::from_utf8_lossy(f).into_owned());
            }
        }
        assert!(
            offenders.is_empty(),
            "tracked files contain a personal absolute home path: {offenders:?}"
        );
    }
}
