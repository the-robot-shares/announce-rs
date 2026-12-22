# announce-rs

MCP server that pops a themed announcement page in the browser — with an
optional TTS voice and a ding on every open.

## Tools

- `announce` — opens the page. Params: `text`, `background` (10 pure-CSS
  animated backgrounds: aurora, starfield, bubbles, crt, confetti, pulse-grid,
  plasma, sunburst, waves, embers), `profile` (themed HTML pages; mutually
  exclusive with `background`), `voice` (DashScope TTS), `voice_id`
  (per-call voice id, e.g. `Cherry` — does not turn speech on by itself,
  pair with `voice: true`), `song` (per-call background music from the
  song library — overrides the config song; an invalid song fails the call
  before any page opens).
- `stop` — kills any playback this server started (TTS, ding).

## Audio first

With speech on, every page except `danger` is **held until the voice-over is
ready**: announce fetches the complete audio to a temp WAV first, then dings,
opens the page, starts the song and plays the speech — so you never watch a
silent page while TTS streams in. If the speech fetch fails, the page still
opens (CLI exits non-zero; MCP returns an error) and the failure is reported
after the page is up. The `danger` profile is the explicit exception: it
opens at once and streams the speech when ready.

## Profiles

`danger`, `celebration` (fireworks), `bubbles`, `hourglass`, `clock`,
`split-flap`, `melt` — full HTML pages in `~/Downloads/html-message-pages/`.
All theme pages are **fully rendered** (pure CSS/SVG, no raster art) and share
one byte-identical text contract: announce opens a redirect carrying
`#banner-text=<text>` (macOS `open` drops query strings on file:// URLs) and
the page's script renders it into `#banner`. Keep that script block
byte-identical across pages when theming new ones.

## Sound

No in-page audio (autoplay policy). `ding.wav` plays via `afplay` on every
page open (best-effort, never fails the announce); its PID is registered in
`$TMPDIR/announce-playback.pids` so `stop` can kill it.

## Build & install

```
cargo build --release
rm -f ~/Applications/announce/announce
cp target/release/announce ~/Applications/announce/announce
codesign --force --sign - ~/Applications/announce/announce
```

The `rm` before `cp` matters: an in-place overwrite of the running binary
leaves a stale code signature and macOS SIGKILLs (exit 137) the next launch.

Install the ding sidecar once: `ding.wav` lives at
`~/Applications/announce/ding.wav` (see `assets/ding.wav` in this repo).

## Config

`~/.config/announce/config.json` (override the location with the
`ANNOUNCE_CONFIG` env var):

```json
{
  "voice": "Cherry",             // TTS voice id (default: Cherry)
  "model": "qwen3-omni-flash",   // TTS model
  "song": null,                  // default background music (song library stem); applies only to announcements with text — never stop, doctor or config
  "ding": true,                  // play the ding on page open
  "speech_volume": 100,          // 0-100
  "song_volume": 100,            // 0-100
  "ding_volume": 100,            // 0-100
  "speech_timeout_secs": 120     // per-request TTS fetch timeout
}
```

A missing file or key means the default; malformed JSON or an out-of-range
value is a clear error naming the file and key. Unknown keys are preserved
on save. Precedence: CLI flag / MCP param → env (`DASHSCOPE_TTS_MODEL` for
the model) → config → default. `doctor` and speech share the same
resolution.

## CLI

```
announce profile bubbles     # pop a themed page (ding included)
announce "hello there"       # celebration page with speech text
announce --voice-id Cherry --voice "done"   # per-call voice (does not turn speech on by itself)
announce stop                # kill playback
announce config              # interactive numbered menu (lists settings; 9 previews the selected voice)
announce config show         # print the effective config
announce config path         # print the config file path
announce config set key value   # e.g. config set song_volume 40, config set song ""
```

Without a TTY, bare `announce config` prints the current config and exits.
Writes are atomic (temp file + rename) and preserve unknown keys.

## MCP registration

```
claude mcp add announce -s local -- /Users/keithbrings/Applications/announce/announce mcp
```

The running MCP server holds the old binary until restarted; the CLI picks up
rebuilds immediately.
