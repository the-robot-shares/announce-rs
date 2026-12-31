# announce-rs

MCP server that pops a themed announcement page in the browser — with an
optional TTS voice and a ding on every open. Portable: all theme pages and
the ding sound ship in the repo; no personal paths, no sidecar installs.

![The celebration page: fireworks behind the message "All tests passed"](docs/images/celebration.png)

Use it to let an AI agent (or a script) get your attention: "the build
failed", "the deploy is live", "I need a decision". Your message fills a
full-screen page you can read from across the room.

## Quick start

```
git clone https://github.com/the-robot-shares/announce-rs.git
cd announce-rs
cargo build --release
./target/release/announce --text "Hello from announce"
```

That opens a page and plays the ding. Speech needs an API key; see
Requirements. To install it for Claude Code, see Build & install and MCP
registration.

## Requirements

- **macOS** — playback uses `afplay` and page opens use `open`. **WSL2** works
  too, through small stand-ins; see Linux (WSL2).
- **Rust** (cargo) to build.
- **ffmpeg/ffplay** on your PATH for streamed speech (the `danger` profile
  streams voice live; everything else buffers via `afplay`).
- Your **own Alibaba Cloud (DashScope) API key** for speech:
  `QWEN_API_KEY` or `DASHSCOPE_API_KEY`. **Speech sends your message text to
  Alibaba Cloud's DashScope TTS endpoint** to be converted to audio — don't
  announce anything you wouldn't send there.
- Optional background songs: .mp3 files in a song library directory
  (default `~/Music/announce-songs`, configurable — see Config).

## Text or call a phone

```
announce phone --msg  --to +15551234567 --text "The build failed"
announce phone --call --to +15551234567 --text "The build failed"
```

`--call` reads the message aloud twice. Add `--dry-run` to see what would be
sent. This uses your own Twilio account: set `TWILIO_ACCOUNT_SID` and
`TWILIO_AUTH_TOKEN` (or `TWILIO_API_KEY` and `TWILIO_API_SECRET`), and
`TWILIO_FROM` if you have more than one number. `ANNOUNCE_PHONE_TO` is used when
`--to` is missing. If Twilio refuses a text, the command fails; set `ANNOUNCE_MESSAGES_FALLBACK=1` to try the macOS Messages app instead. The
message text goes to Twilio, and calls and texts cost money.

## How it works

```mermaid
flowchart LR
    A["AI agent"] -->|"MCP: announce"| S["announce"]
    B["Terminal or script"] -->|"CLI: --text"| S
    S --> V{"Speech on?"}
    V -->|"yes"| T["Fetch the full voice-over first"]
    V -->|"no"| P["Play the ding, open the page"]
    T --> P
    P --> Q["Play the song and speech, if any"]
```

1. **One program, two ways in.** `announce mcp` is a stdio MCP server that an
   AI client starts. The same binary is a normal command-line tool.
2. **It builds the page.** Your text is HTML-escaped and put into a themed
   page. The pages are embedded in the binary, so there is nothing else to
   install.
3. **It opens your default browser.** Profile pages read the message from the
   URL fragment. Some openers drop fragments on `file://` URLs, so announce
   opens a small redirect page and the browser follows it.
4. **It plays sound itself.** Browsers block pages from playing audio on their
   own, so the ding, songs and speech come from announce, not from the page.
5. **`stop` ends playback.** Every player it starts is recorded, so `stop`
   can end those and nothing else.

## Tools

- `announce` — opens the page. Params: `text`, `theme` (any name from
  `list_themes`, default `celebration`), `voice` (DashScope TTS), `voice_id`
  (per-call voice id, e.g. `Emily` — does not turn speech on by itself,
  pair with `voice: true`), `song` (per-call background music from the
  song library — overrides the config song; an invalid song fails the call
  before any page opens). The older `profile` and `background` params still
  work; they cannot be combined with `theme` or with each other.
- `list_themes` — lists all 17 themes with a short description of each: the
  seven profile pages and the ten backgrounds. The bubbles background is
  called `bubbles-background` here, because `bubbles` is the profile page.
- `stop` — kills any playback this server started (TTS, ding).

## Audio first

With speech on, every page except `danger` is **held until the voice-over is
ready**: announce fetches the complete audio to a temp WAV first, then dings,
opens the page, starts the song and plays the speech — so you never watch a
silent page while TTS streams in. If the speech fetch fails, the page still
opens (CLI exits non-zero; MCP returns an error) and the failure is reported
after the page is up. The `danger` profile is the explicit exception: it
opens at once and streams the speech when ready.

**Messages are read word for word.** In testing on 2026-12-23 the default
speech model read a 60-word message exactly in 6 of 6 runs. The previous
default, `qwen3-omni-flash`, reworded it in 3 of 3 runs.

## Profiles

`danger`, `celebration` (fireworks), `bubbles`, `hourglass`, `clock`,
`split-flap`, `melt` — full HTML pages embedded in the binary from
`assets/pages/`, so a fresh clone works out of the box. If a page of the
same name exists in `~/Downloads/html-message-pages/`, that file wins —
drop customized pages there to override the built-ins. An old copy left there
also hides fixes to the built-in page, so remove it when you no longer need it.

![All seven profiles: danger, celebration, bubbles, hourglass, clock, split-flap and melt](docs/images/profiles.png)

`danger` is for things that need you now:

![The danger page: red glow and flames around the message "Build failed"](docs/images/danger.png)

All theme pages are **fully rendered** (pure CSS/SVG, no raster art) and share
one byte-identical text contract: announce opens a redirect carrying
`#banner-text=<text>` (macOS `open` drops query strings on file:// URLs) and
the page's script renders it into `#banner`. Keep that script block
byte-identical across pages when theming new ones.

## Backgrounds

With `background` set, the celebration page gets one of ten animated CSS
backgrounds. Fireworks still play on top. Use a name or a number from 1 to 10:

![The ten backgrounds: aurora, starfield, bubbles, crt, confetti, pulse-grid, plasma, sunburst, waves and embers](docs/images/backgrounds.png)

When your system asks for reduced motion, the backgrounds and every profile
except `celebration` stop animating. The fireworks do not honor that setting yet.

## Sound

No in-page audio (autoplay policy). `ding.wav` is embedded from
`assets/ding.wav` and plays via `afplay` on every page open (best-effort,
never fails the announce); its PID is registered in
`$TMPDIR/announce-playback.pids` so `stop` can kill it.

## Build & install

```
git clone https://github.com/the-robot-shares/announce-rs.git announce-rs
cd announce-rs
cargo build --release
mkdir -p ~/Applications/announce
rm -f ~/Applications/announce/announce
cp target/release/announce ~/Applications/announce/announce
codesign --force --sign - ~/Applications/announce/announce
```

The `rm` before `cp` matters: an in-place overwrite of the running binary
leaves a stale code signature and macOS SIGKILLs (exit 137) the next launch.

## Linux (WSL2)

announce calls macOS `afplay` and opens pages with the system opener. Under
WSL2, two stand-ins in `scripts/wsl/` cover both, for the announce process
only; the Rust code is unchanged.

```
sudo apt install cargo ffmpeg
cargo build --release
mkdir -p ~/Applications/announce/wsl-bin
cp target/release/announce scripts/wsl/announce-wsl ~/Applications/announce/
cp scripts/wsl/wsl-bin/* ~/Applications/announce/wsl-bin/
claude mcp add announce -s user -- "$HOME/Applications/announce/announce-wsl" mcp
```

- **Pages:** `wsl-bin/powershell.exe` copies each page into the Windows temp
  folder (`announce\`), rewrites its local links, and opens it in the Windows
  default browser with the real PowerShell.
- **Ding, songs, speech WAV:** `wsl-bin/afplay` plays them with `ffplay`
  through WSLg audio. Live (streamed) speech calls `ffplay` directly.
- **Needs:** WSL2 with Windows interop and WSLg. Native Linux (without
  Windows) and native Windows are not supported by these scripts.
- **Tested:** `cargo test`, a text page, a themed profile, the ding and
  `stop` on WSL2 (Ubuntu 26.04, aarch64). Speech and songs are not tested.

![danger page on WSL2](docs/images/wsl2-danger.png)
![bubbles page on WSL2](docs/images/wsl2-bubbles.png)

## Config

`~/.config/announce/config.json` (override the location with the
`ANNOUNCE_CONFIG` env var). The file is **strict JSON** — no comments:

```json
{
  "voice": "Ava",
  "model": "qwen-audio-3.1-tts-flash",
  "song": null,
  "song_library": "~/Music/announce-songs",
  "ding": true,
  "speech_volume": 100,
  "song_volume": 100,
  "ding_volume": 100,
  "speech_timeout_secs": 120
}
```

- `voice` — TTS voice id (default: `Ava`). Verified voices for the default
  model (each confirmed by a live request on 2026-12-23). American: `Ava`,
  `Abby`, `Annie`, `Beth`, `Betty`, `Cally`, `Cindy`, `Donna`, `Andy`,
  `Brian`, `David`. British: `Emily`, `Luna`, `Eric`, `Luca`. Announce adds
  the `_v3.1` suffix the service expects. Other ids are accepted with a
  warning.
- `model` — TTS model (default: `qwen-audio-3.1-tts-flash`). To keep the
  previous model, set `qwen3-omni-flash` with one of its own voices, such as
  `Cherry`; Alibaba lists it as retiring on 2027-03-01.
- `song` — default background music (song library stem); applies only to
  announcements with text — never `stop`, `doctor` or `config`.
- `song_library` — directory `song`/`--song` names resolve against (`~` is
  expanded); default `~/Music/announce-songs`. Explicit absolute .mp3 paths
  work even without a library — this is intentional for a local personal
  tool (only `.mp3` files are accepted, and players are spawned directly,
  never through a shell).
- `speech_volume`, `song_volume`, `ding_volume` — 0-100.
- `speech_timeout_secs` — per-request TTS fetch timeout.

A missing file or key means the default; malformed JSON or an out-of-range
value is a clear error naming the file and key. Unknown keys are preserved
on save. Precedence: CLI flag / MCP param → env (`DASHSCOPE_TTS_MODEL` for
the model) → config → default. `doctor` and speech share the same
resolution.

## CLI

```
announce --text "hello there" --voice --voice-id Ava
                             # celebration page, spoken text (per-call voice id;
                             # --voice-id alone does NOT turn speech on)
announce --text "hello there"           # celebration page, silent
announce --text "done" --voice          # spoken, default voice
announce --text "hello" --song "achieved"   # with background music
announce --background aurora --text "deployed"  # custom background
announce https://example.com # open a URL (positional args are URLs, not text)
announce profile bubbles     # pop a themed page (ding included)
announce stop                # kill playback
announce config              # interactive numbered menu (10 previews the selected voice)
announce config show         # print the effective config
announce config path         # print the config file path (works even if the file is broken)
announce config set key value   # e.g. config set song_volume 40, config set song_library "~/my-songs"
```

**Text vs URLs:** message text is passed with `--text "<message>"`. Any other
positional argument is treated as a **URL to open**; a profile name given
after the `profile` subcommand (`announce profile <name>`) selects a themed
page. Positional arguments are never speech text.

**Speech audio paths:** `afplay` (built into macOS) plays the buffered TTS
WAV, the ding and songs. `ffmpeg`/`ffplay` on PATH is needed only for the
`danger` profile, which streams speech live instead of buffering.

Without a TTY, bare `announce config` prints the current config and exits.
Writes are atomic (temp file + rename) and preserve unknown keys.

## Helper script

`tools/celebrate-ping` shows the celebration or danger page with Python 3
alone, without building announce. It is for macOS and has no sound or speech:

```
tools/celebrate-ping "All green" "93 probes, 0 alerts"
tools/celebrate-ping --danger "Site down" "5xx on /login"
```

## MCP registration

Register the installed copy (`~/Applications/announce/announce`) so the
server keeps working across rebuilds:

```
claude mcp add announce -s local -- "$HOME/Applications/announce/announce" mcp
```

(Your shell expands `$HOME` before claude sees it; substitute your absolute
home path if yours does not. To register a dev build instead, point at
`$PWD/target/release/announce` from the repo directory.)

Check the setup any time with `~/Applications/announce/announce doctor`
(never prints key values) — use the installed path, not bare `announce`,
which only works if the binary is on your PATH.

The running MCP server holds the old binary until restarted; the CLI picks up
rebuilds immediately.

## License

MIT — see [LICENSE](LICENSE).
