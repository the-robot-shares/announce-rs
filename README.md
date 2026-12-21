# announce-rs

MCP server that pops a themed announcement page in the browser — with an
optional TTS voice and a ding on every open.

## Tools

- `announce` — opens the page. Params: `text`, `background` (10 pure-CSS
  animated backgrounds: aurora, starfield, bubbles, crt, confetti, pulse-grid,
  plasma, sunburst, waves, embers), `profile` (themed HTML pages; mutually
  exclusive with `background`), `voice` (DashScope qwen3-omni-flash TTS →
  ffplay).
- `stop` — kills any playback this server started (TTS, ding).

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

## CLI

```
announce profile bubbles     # pop a themed page (ding included)
announce stop                # kill playback
```

## MCP registration

```
claude mcp add announce -s local -- /Users/keithbrings/Applications/announce/announce mcp
```

The running MCP server holds the old binary until restarted; the CLI picks up
rebuilds immediately.
