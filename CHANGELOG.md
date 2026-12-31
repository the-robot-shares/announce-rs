# CHANGELOG

## 2026-12-31

New `announce phone --msg|--call --to <number> --text "..."`: texts or calls a number through your own Twilio account. A text Twilio refuses falls back to Messages on macOS. Branch `feature/phone`.

## 2026-12-24

MCP: new `list_themes` tool and a single `theme` param on `announce` covering all seven profiles and ten backgrounds. The older `profile` and `background` params still work. Branch `feature/mcp-themes`.

Confetti, bubbles, starfield and embers backgrounds redrawn: confetti pieces were too thin to see, bubbles were cut in half, and the stars and embers were barely visible.

MCP `background` now works: the page got the background's name instead of its CSS, so agents saw the plain celebration page. An unknown background name now fails the call before a page opens. Branch `fix/mcp-backgrounds`.

## 2026-12-23

Default speech model is now `qwen-audio-3.1-tts-flash` with the voice `Ava` (was `qwen3-omni-flash` with `Cherry`, which retires 2027-03-01 and reworded long messages). 15 English voices are verified; plain names work and the `_v3.1` suffix is added for you. Rate-limited requests are retried twice, and speech errors now include the service's message. **If your config sets a `voice` from the old model but no `model`, change the voice or set `model` to `qwen3-omni-flash`.** Branch `feature/ava-voice`.

README explains how announce works, with a quick start, a diagram and screenshots of all seven profiles and ten backgrounds (`docs/images/`). `tools/celebrate-ping` added: opens the celebration or danger page with Python alone.

WSL2 support: `scripts/wsl/` adds an `announce-wsl` launcher with `afplay` and `powershell.exe` stand-ins (pages open in the Windows browser, audio plays through `ffplay`), plus a README section and screenshots. No Rust changes. Branch `feature/linux-support`.

## 2026-12-22

MIT license added (LICENSE file, `license = "MIT"` in Cargo.toml, README License section). `KNOWN_VOICES` extended from `Cherry` to the 8 voices verified live against qwen3-omni-flash on 2026-12-22 (Cherry, Serena, Ethan, Chelsie, Jennifer, Aiden, Ryan, Vivian) — the list is verified by live request, not taken from the documentation pages, so voice warnings, config-menu labels, README and the MCP `voice_id` description now say "verified" instead of "documented". README states the speech-model limitation: longer messages can be reworded (a 60-word message was reworded in 3 of 3 test runs; four short messages read correctly), so keep spoken messages short.

PR #1 review follow-ups (#2): danger.html redraws the static reduced-motion flame bed on resize (resizing cleared the canvas); voice warnings for a non-default model now say the voice cannot be checked (the documented list describes the default model only) instead of implying the voice is wrong; `prepare_ding` staging and the test Recorder use per-call-unique temp names so concurrent threads/tests cannot race; `announce config show` exits nonzero on a serialization failure instead of printing empty JSON; the doctor config hint mentions `ANNOUNCE_CONFIG`; README text-vs-URLs grammar clarified; `tests/cli_config.rs` covers `config set` on a malformed file (unchanged file asserted) and proves `ANNOUNCE_CONFIG` wins over a valid HOME config.

Audio-first sequencing (speech is prepared to a temp WAV before the page opens except on `danger`, which opens at once and streams), new `~/.config/announce/config.json` config file with `announce config` menu / `show` / `path` / `set`, CLI `--voice-id`, and MCP `voice_id` + `song` params with per-call song override validated before any side effect. Portability: no hardcoded home paths — `ding.wav` and the 7 theme pages are embedded from `assets/` (pages in `~/Downloads/html-message-pages` still override), the song library is the new `song_library` config key (`~` expanded, default `~/Music/announce-songs`), and a fresh clone now builds and runs on any macOS account. TTS: hardened the system prompt after a live A/B — the old wording let qwen3-omni-flash ANSWER instruction-like input ("Should I deploy now?" produced 23.4 s of unprompted advice, ~6x the intended length) instead of reading it aloud; the new prompt reads questions verbatim (1.36 s live, exact transcript) without changing plain sentences (3.84 s). README: real clone URL, `claude mcp add` and `doctor` point at the installed `~/Applications/announce/announce`. PR #1 review pass: `ding: false` now actually suppresses the ding in both flows; `announce config path/show/set` and the menu run (with a clear error) even when the config file is malformed, and never overwrite it; a config serialization failure aborts the save instead of writing an empty file; blank/whitespace `--voice-id` is trimmed and treated as unset; missing HOME errors instead of a relative config path; a prepared speech WAV is deleted when page staging or the URL open fails; voice warnings fire only when voice is on and name the resolved model; the ding is staged atomically per-process (no concurrent-clobber temp file) and stale `announce-pages-*` temp dirs are swept by age; MCP tests no longer mutate the process env (the new `tests/cli_config.rs` separately covers the CLI's own malformed-config behavior through the real binary); `doctor` reports the config check and names the required set correctly; reduced-motion fixes verified by headless-Chrome screenshots in bubbles/hourglass/melt (their base transforms placed elements off-screen — hourglass motes were invisible in every mode) and danger.html gains a static reduced-motion render plus flame/ember caps; README documents positional-URL vs text grammar, afplay-only playback paths, and the intentional absolute-.mp3 escape hatch.
