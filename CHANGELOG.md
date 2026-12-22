# CHANGELOG

## 2026-12-22

Audio-first sequencing (speech is prepared to a temp WAV before the page opens except on `danger`, which opens at once and streams), new `~/.config/announce/config.json` config file with `announce config` menu / `show` / `path` / `set`, CLI `--voice-id`, and MCP `voice_id` + `song` params with per-call song override validated before any side effect. Portability: no hardcoded home paths — `ding.wav` and the 7 theme pages are embedded from `assets/` (pages in `~/Downloads/html-message-pages` still override), the song library is the new `song_library` config key (`~` expanded, default `~/Music/announce-songs`), and a fresh clone now builds and runs on any macOS account.
