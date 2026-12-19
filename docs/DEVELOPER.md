# Territory Wars - State of Emergency: developer reference

> Looking for the friendly, hype version? See the [README](../README.md).

A GPU-accelerated native rewrite of **Territory Wars - State of Emergency**, the TikTok LIVE territory war: real viewers comment a US state, their troops light it up, and armies grind county by county across state lines for five minutes. Built in Rust with `eframe`/`egui` and `wgpu`, and designed as a fixed 1080 x 1920 (9:16) stage for OBS capture.

It looks and plays like the web build, with none of the browser canvas cost: the map is composited on the GPU in three draw calls, and every HUD panel, arrow, tank, jet, nuke, shield, toast and podium is painted natively. The in-game brand mark is gone: the top of the screen is a full-width banner reading **Comment your State to join**, with the round, timer and likes directly below it. Applied gifts trigger a flashing thank-you banner over the map: avatar, truncated username, `sent <Gift>` and `<N> troops for <State>`.

![Gameplay](screenshot.png)

| Lobby | Winner |
| --- | --- |
| ![Lobby](screenshot-lobby.png) | ![Winner](screenshot-winner.png) |

## Why it is fast

The web build was slow because every animation frame cleared a 2160 x 3840 backing store, filled 3,140 county paths, stroked 3,140 borders twice, drew ~50 glow gradients and then rebuilt DOM panels on the same thread. The native build moves all of that off the CPU rasterizer:

- **Map:** one indexed triangle mesh (all county polygons, triangulated once by `earcutr`) plus an owner-ID lookup texture (`R8Uint`, 3,140 cells) and a small colour uniform. A capture is one byte written to the owner texture; the shader picks the state colour and lightens it by troop strength. Draws per frame: neutral base texture, county mesh, line overlay. That is it.
- **HUD, units, FX:** an immediate-mode `egui::Painter` over the same fonts and stage geometry as the web CSS/Canvas build. No DOM, no per-frame layout, no browser.
- **Simulation:** a pure Rust engine ticks at up to 50 ms steps in the same process, with no JSON in the hot loop. The HTTP API serialises one snapshot every 125 ms for external tools.
- **Camera and minimap:** eased toward the featured front, with a live full-US minimap and viewport rectangle.

## Layout

```
territory_wars_state_of_emergency/
  src/
    main.rs          CLI, window startup, headless runner
    config.rs        embedded defaults + external config.json + env overrides
    map.rs           map.json/colors.json, state name parsing, triangulation, base/line textures
    engine.rs        complete game simulation (rounds, joins, fronts, strikes, gifts, wins)
    demo.rs          fake crowd (chat joins, likes, gifts, pending gift, late joiner,
                     optional slow bot chatter for --bots)
    gpu.rs           wgpu compositor for the county map
    map_*.wgsl       fill and textured-quad shaders
    ui.rs            native HUD/map overlays/animations, camera, toasts, podium, screenshot hook
    api.rs           localhost JSON control API (std::net only)
    wins.rs          daily wins tally persistence
    audio.rs         procedural 48 kHz stereo SFX for every event (rodio/cpal)
    narrator.rs      human-voice narrator: KIE Seed Audio clips, caching, KIE fallback
    narrator_clips.rs generated match table of embedded narrator MP3s
    ui.rs            native HUD/map overlays/animations, camera, toasts, podium, screenshot hook
    rng.rs, lib.rs
  assets/            map.json, colors.json, config.json, fonts/*.ttf, narrator/*.mp3, narrator_voice.mp3
  bridge/            optional Node TikTok LIVE bridge (tiktok-live-connector)
  tests/             engine_checks.rs (Rust port of the web build's simulate.js checks)
  scripts/build-windows.ps1
  docs/              screenshots
```

## Audio

Every game event has a layered 48 kHz stereo effect, synthesised at startup in `audio.rs`. `rodio`/`cpal` mixes them and the narrator clips on one output stream through an in-memory `SamplesBuffer` cache; a missing sound card or audio server simply disables audio and the game keeps running.

- Round and battle start, round end / winner, elimination, revive, shield, blocked nuke, capture (three pitched variants, throttled), milestone chimes, join and state claimed, small / medium / large gift, saved gift, general notice, heart-like ticks (throttled) and the final ten-second countdown ticks.
- Jet and nuke launches and impacts each have their own whoosh and blast; nukes add a long sub-bass rumble and reverb tail.
- Each effect is built from layered oscillators, filtered noise, ADSR envelopes, stereo panning, warm saturation and a small feedback-comb/allpass reverb. Buffers are peak-normalised and played with per-event gain into a master mixer.
- Config: `audio.enabled` and `audio.volume` in `config.json`. Environment overrides: `TW_MUTE=1`, `TW_VOLUME=0.8`. `TW_AUDIO_DEBUG=1` prints device status and effect statistics.
- Build dependency: Linux needs ALSA development headers (`libasound2-dev`); Windows uses WASAPI through `cpal` with no extra packages.


### Narrator

A dramatic male announcer comments on events in short human-voice clips capped at six seconds. The clips are generated with KIE Seed Audio 1.5 (`bytedance/seed-audio-1-5-text-to-audio`, the model enabled for the account) using one reference voice (`assets/narrator_voice.mp3`), then embedded as compact mono MP3s in `src/narrator_clips.rs` so playback is instant.

- `narrator.rs` looks up the event line in the baked library first, then the local cache (`~/.cache/territory-wars/narrator`), then falls back to live KIE generation with the reference voice. Live generation runs in its own thread and never blocks the baked clips.
- Procedural effects duck to 38% while a narrator line is playing. Voice clips are soft-compressed so they stay clear over the action.
- Phrasing rotates by event and state, including adjacent-state pair lines (for example "California has succumbed to Nevada"), attack pair lines generated on demand and cached, join, revive, elimination and capture variants.
- `KIE_API_KEY` is read from the environment, `./.env`, or `~/.hermes/.env`. It is only needed for the live fallback; the baked library works offline.
- Environment: `TW_NARRATOR=0` disables the narrator, `TW_NARRATOR_VOLUME` scales it (default 1.0), `TW_NARRATOR_MIN_GAP_MS` sets minimum spacing (default 2000), `TW_NARRATOR_CACHE` overrides the cache directory, `TW_NARRATOR_DEBUG=1` logs queueing, baked hits, generation, cache hits and playback.
- Rebuilding the clip library: generate each phrase with the reference voice through KIE, trim/encode to mono 64 kbps MP3 into `assets/narrator/`, then regenerate `src/narrator_clips.rs`.

The game logic (`engine.rs`) knows nothing about sockets, windows, HTTP or TikTok. Viewer actions come in as plain JSON objects: `chat`, `like`, `gift`, or a director `join`. Anything that can POST JSON can drive the game.

## Quick start on Linux

Requirements: a Rust toolchain plus the usual desktop libraries for `winit`/`wgpu` (X11 or Wayland, Vulkan or OpenGL ES) and ALSA headers for audio playback. On Ubuntu 24.04 this is typically `libxkbcommon-dev`, `libwayland-dev`, `libx11-dev`, `libxcursor-dev`, `libxi-dev`, `libxrandr-dev`, `libasound2-dev`, `libvulkan1` / Mesa.

```bash
cd territory_wars_state_of_emergency
cargo run --release -- --demo --fast
```

- `--demo` adds fake viewers, likes and gifts.
- `--bots` (alias `--live-bots`) adds a smaller, slower fake crowd for going live; use it alongside the TikTok bridge so early arrivals see action. Bots wait for mustering to end and start joining once the battle timer begins, then trickle in over the first four seconds. Preset pacing: 12 initial bots, 1 late join every 24s, 8 likes/s, bot state comments every 9s, gifts at 35s/60s/120s. Real viewer actions count normally in the same round.
- `--fast` uses a short test round (2 s muster, 75 s battle, 8 s podium, 3 s demo join cadence).
- Without `--demo` or `--bots`, the game starts empty, showing the gray map and "COMMENT YOUR STATE TO JOIN".

Normal stream run:

```bash
cargo run --release -- --demo                 # demo crowd, standard 5-minute round
cargo run --release -- --port 4131            # real viewers through the TikTok bridge
```

The local control API listens on `127.0.0.1:4131` by default. The older Node build uses 4130, so both can run side by side.

## Windows 11

### Option A: build on Windows 11 (recommended)

1. Install Rust from <https://rustup.rs>. Accept the default **MSVC** toolchain. If Visual Studio Build Tools are not already present, the installer offers to install the C++ build tools; accept.
2. Open PowerShell in this folder and run the helper, or plain cargo:

```powershell
powershell -ExecutionPolicy Bypass -File .\scripts\build-windows.ps1 -Test -Package
# or
cargo test
cargo build --release
.\target\release\territory-wars.exe --demo
```

The script copies a ready-to-run folder to `dist\territory-wars-windows-x64\` (exe, optional `config.json`, `README-WINDOWS.txt`) and, with `-Package`, zips it to `dist\territory-wars-windows-x64.zip`. Add `-RunDemo` to launch it at the end. The exe is a GUI subsystem release binary, so it opens without a console window. Use a debug build (`cargo run`) if you want to see startup logs.

For OBS, add a **Window Capture** or **Game Capture** source for the Territory Wars window, or use **Display Capture** on a 1080 x 1920 vertical monitor. The stage stays 9:16 at any window size.

### Option B: cross-compile the Windows exe from Linux (what was verified here)

```bash
rustup target add x86_64-pc-windows-gnu
cargo install cargo-zigbuild
# install Zig 0.13 (or newer) so `zig` is on PATH, then:
cargo zigbuild --target x86_64-pc-windows-gnu --release
```

Output: `target/x86_64-pc-windows-gnu/release/territory-wars.exe`.

### What has been verified for Windows

- **Physical Windows 11:** the released `territory-wars.exe` was run on a real Windows 11 machine and worked: the full window UI rendered and the game ran normally.
- `cargo zigbuild --target x86_64-pc-windows-gnu --release` links a real PE32+ x86-64 Windows GUI executable, and that .exe was also verified under Wine on Linux:
  - `--headless --demo --fast --seconds 100` completed round 1, started round 2, and produced captures, strikes and a winner.
  - The full window UI launched under Xvfb + Wine and rendered the top banner, status row, matchup, map, leaderboard, feed, hearts & gifts legend and ticker correctly (screenshot: `screenshot-windows.png`).
- A GitHub Actions workflow (`.github/workflows/windows.yml`) runs `cargo test --locked`, `cargo build --release --locked`, a headless demo smoke test and packages the portable folder on `windows-latest`.

Build note: the downloadable Windows exe is cross-compiled from Linux with Zig. Building from source on Windows 11 uses `scripts\build-windows.ps1` (or plain `cargo build --release`) with the default Rust MSVC toolchain. On Linux, a bare `cargo check --target x86_64-pc-windows-msvc` stops at `ring`'s build script because `lib.exe` is absent; that does not affect Windows builds, where the MSVC prerequisites supply it. If MSVC linking ever fails on a Windows machine, `rustup toolchain install stable-gnu` followed by `cargo build --release` is a drop-in fallback.

### Windows details

- The release exe is built with `windows_subsystem = "windows"` (no console). `--headless` still works; read its effect through the exit code or run from the API.
- Everything the game needs (map, fonts, default config) is embedded in the exe. `config.json` beside the exe is optional.
- Daily wins are written to `data\wins.json` next to the exe. Set `TW_WINS_FILE` to override.
- `--size 1080x1920` is the default window. On a 1080p laptop use `--size 540x960`; the stage simply scales.
- The local API binds `127.0.0.1` only.

## Playing with real TikTok LIVE

The TikTok dependency stays outside the game binary. The bridge uses `tiktok-live-connector`, normalises each event and POSTs actions to the native app.

```bash
cd bridge
npm install
node tiktok-bridge.mjs --user YOUR_TIKTOK_HANDLE --api http://127.0.0.1:4131
```

- Chat comment: state name or abbreviation (for example `Texas`, `texas`, `TX`, `I'm from New York!`). Two-letter tokens only count when they are uppercase (plus a message that is exactly two letters in any case), so `ok` joins Oklahoma while `I am in love` joins nothing.
- One state per viewer per round. Joining an already claimed state adds troops instead.
- Hearts (likes) follow the on-screen legend: every heart adds 1 troop to the liker's state, every 100 hearts adds 100 more troops, and every 5,000 hearts launches a nuke for that state (or the land leader if the liker has no state).
- Gifts are classified by name first, then by coin value. **Rose** (small) adds troops and revives an eliminated state. **Paper Crane** (medium) adds troops, raises a shield wall and sends a jet strike. **Galaxy** (large) adds troops and either launches a nuke or blocks one already inbound to the state. Gifts from viewers with no state, or sent between rounds, are banked and applied when they join.
- The **HEARTS & GIFTS LEGEND** under the top banner is generated from config, so it always matches what the engine awards.
- Avatar images load from the URL supplied by the bridge; until one has loaded (or if the network blocks it) the UI shows a coloured initials disc.

The bridge self-test checks normalisation without a TikTok connection:

```bash
cd bridge && npm install && npm run self-test
```

## Local control API

Bound to `127.0.0.1`, JSON in and out, `Cache-Control: no-store`.

| Method | Path | Purpose |
| --- | --- | --- |
| GET | `/health` | `{"ok":true}` |
| GET | `/api/state` | Latest snapshot (owners, states, attacks, featured, strikes, likes, feed, wins, events, popups) |
| GET | `/api/config` | Effective config as camelCase JSON |
| POST | `/api/action` | Normalised viewer action (see below) |
| POST | `/api/demo/join` | `{ "name": "Demo Viewer", "state": "Texas" }` sends a chat join |
| POST | `/api/demo/like` | `{ "name": "Demo Viewer", "count": 10 }` |
| POST | `/api/demo/gift` | `{ "name": "Demo Viewer", "coins": 50, "giftName": "Donut" }` |
| POST | `/api/demo/skip` | Skip the current phase (mustering to battle, battle to podium, podium to next round) |

```bash
# join as a viewer with an avatar
curl -s -X POST http://127.0.0.1:4131/api/action -H 'content-type: application/json' -d '{
  "type":"chat",
  "user":{"id":"u-1","name":"Maya R.","avatar":"https://example.com/avatar.jpg"},
  "text":"Texas"
}'

# jump to the podium in demo testing
curl -s -X POST http://127.0.0.1:4131/api/demo/skip
```

Director-only actions (`join`) are not exposed as chat text; chat text only joins by state name. `type:"join"` with a numeric `state` index is available for custom controllers.

## Game model in one minute

- The map is 51 states (50 + DC) and 3,140 counties. Each county has an owner (neutral, or a state index).
- Joining a neutral state claims its home counties, gives base troops, and seizes up to `minHomeCells` home counties if an enemy already ate part of it. Joining an eliminated state is refused until a small gift revives it.
- Troops fight on fronts. A front is a queue of adjacent enemy or neutral counties. Both sides lose troops every step; the capture probability per second depends on the attacker/defender troop ratio squared, so a much bigger army takes land quickly and even fights grind. Each captured county becomes a stepping stone for the next push, which is how empires grow past their own state lines.
- Neutral counties have a small fixed defence. States that lose their last county are eliminated, and their fronts and strikes are removed.
- Several fronts run at once (default max 9, at most 3 per attacker and 3 per defender), and attackers are drawn with a weight of `troops ^ attackerWeightPower`, favouring the strongest states. Enemy targets are weighted above neutral ones.
- Special air routes (default Alaska to Washington and Hawaii to California) let those two states fight across the map.
- A jet front, a Paper Crane jet strike, a 5,000-heart nuke and a Galaxy nuke all capture counties for the launching state. A nuke can be blocked by a Galaxy from its target state, and shields cut incoming defence and capture speed.
- At the end of battle the state with the most **counties** wins, not the most troops. Ties break on troops. The podium lists the top three contributors by points, counts down and resets the map for the next round. Daily wins survive restarts in `data/wins.json`.

## Config

Defaults come from `assets/config.json`, embedded in the binary. The app then deep-merges the first external `config.json` it finds: `$TW_CONFIG`, then `./config.json`, then beside the executable, then two levels above it (useful when running from `target/release`). Environment overrides apply last.

| Key | Default | Meaning |
| --- | --- | --- |
| `roundSeconds` | 300 | Battle duration (seconds) |
| `musteringSeconds` | 8 | Opening lobby before the battle |
| `endCountdownSeconds` | 20 | Podium / reset countdown |
| `join.baseTroops`, `join.troopsPerJoin`, `join.maxTroops` | 1200, 220, 500000 | Troops on claiming a state, extra per additional joiner, cap |
| `join.minHomeCells` | 2 | Foothold cells when joining a partly eaten state |
| `battle.maxFronts`, `maxFrontsPerAttacker`, `maxFrontsPerDefender` | 9, 3, 3 | Concurrency limits |
| `battle.spawnIntervalMs`, `frontMaxSeconds`, `captureSpeed`, `lossFactor` | 700, 14, 0.42, 0.05 | Front pacing and attrition |
| `battle.attackerWeightPower`, `enemyTargetWeight`, `neutralTargetWeight` | 1.35, 1.35, 0.9 | Attacker/target selection weights |
| `battle.jetFrontChance`, `jetFrontSpeedMultiplier`, `jetFrontCells` | 0.06, 1.9, 3 | Jet-front behaviour |
| `battle.cameraHoldSeconds` | 7 | How long the camera stays on a featured fight |
| `battle.airRoutes` | AK-WA, HI-CA | Special adjacent pairs |
| `likes.troopsPerLike` | 1 | Troops per heart |
| `likes.commentLikes` | 50 | Like-equivalent value of a repeated state comment from a viewer who already joined |
| `likes.heartMilestones` | every 100: +100 troops; every 5000: nuke | Heart milestones, each with its own meter |
| `gifts.small.names`, `maxCoins`, `troops`, `reviveCells`, `reviveTroops` | Rose, TikTok; 19, 700, 6, 900 | Small gift (revive) |
| `gifts.medium.names`, `minCoins`, `maxCoins`, `troops`, `shieldSeconds`, `shieldDefenseBoost`, `shieldSlow` | Paper Crane, Donut; 20, 99, 1400, 24, 1.8, 0.35 | Medium gift (shield + jet) |
| `gifts.large.names`, `minCoins`, `troops` | Galaxy, Rocket; 100, 2600 | Large gift (nuke or counter) |
| `strikes.jet` | flight 2.8 s, damage 520, captures 3, radius 95 | Jet strike |
| `strikes.nuke` | flight 6 s, damage 200 + 25% of troops, captures 8, radius 125 | Nuke |
| `demo.*` | see file | Demo crowd behaviour (including `demo.chatEverySeconds` for bot state comments; 0 disables) |
| `audio.enabled`, `audio.volume` | true, 0.85 | Master sound switch and volume (0.0 to 1.5) |

Environment variables: `ROUND_SECONDS`, `MUSTER_SECONDS`, `END_COUNTDOWN_SECONDS`, `TIKTOK_USERNAME`, `TW_CONFIG`, `TW_WINS_FILE`, `TW_WINDOW` (for example `540x960`), `TW_WINDOW_POS` (`x,y`), `TW_MUTE` (`1`), `TW_VOLUME` (0.0 to 1.5), and the test/screenshot helpers below. Runtime flags win where they overlap.

## CLI and environment helpers

```
territory-wars [--demo|--bots] [--fast] [--port N] [--size WxH] [--no-api]
             [--headless] [--seconds N]
```

| Variable | Effect |
| --- | --- |
| `TW_WINDOW`, `TW_WINDOW_POS` | Initial window size and top-left position |
| `TW_CONFIG`, `TW_WINS_FILE` | External config and wins file paths |
| `TW_SCREENSHOT`, `TW_SCREENSHOT_DELAY`, `TW_EXIT_AFTER_SHOT` | Save a PNG of the window after N seconds (default 8), then optionally close. Used for the docs captures. |
| `TW_BENCH` | Run N frames, print average frame CPU and draw time, then close |
| `TW_MUTE`, `TW_VOLUME` | Mute audio, or override the master volume (0.0 to 1.5) |
| `TW_AUDIO_DEBUG` | Print sound card status, effect durations, peaks and render time at startup |
| `TW_NARRATOR`, `TW_NARRATOR_VOLUME`, `TW_NARRATOR_MIN_GAP_MS`, `TW_NARRATOR_CACHE`, `TW_NARRATOR_DEBUG` | Narrator switch, volume, spacing, cache directory and debug log |

Screenshots are taken with eframe's framebuffer screenshot command, so they are pixel-exact captures of the rendered window. For clean hero shots, use Xvfb at 1200 x 2000 with `--size 1080x1920`.

## Verification log

Run from `territory_wars_state_of_emergency/`:

```text
$ cargo test
test result: ok. 6 passed; 0 failed

$ ./target/release/territory-wars --headless --demo --fast --seconds 100
headless 100s | round 2 | phase Battle | joined 19 | captures 255 | strikes 10 | eliminations 0 | winners today 1

$ wine target/x86_64-pc-windows-gnu/release/territory-wars.exe --headless --demo --fast --seconds 100
headless 100s | round 2 | phase Battle | joined 19 | captures 298 | strikes 10 | eliminations 0 | winners today 1

$ node bridge/tiktok-bridge.mjs --self-test
bridge self-test passed

$ TW_BENCH=600 xvfb-run -s "-screen 0 1200x2000x24" ./target/release/territory-wars --demo --fast --size 1080x1920
bench: 600 frames in 23.59s (25.4 fps incl. vsync), update+cpu avg 0.63 ms, draw avg 0.44 ms
```

The benchmark ran on the software Vulkan renderer inside Xvfb (no GPU), which is why the frame rate reads 25 fps; CPU time per frame was 1.07 ms total (update plus draw), so a real GPU is not CPU-bound. A prebuilt Windows x64 zip of this build, including the exe, bridge files and batch launchers, is included at `dist/territory-wars-windows-x64.zip`; the unpacked copy used for the Wine checks above lives in `dist/territory-wars-windows-x64/`. Run the PowerShell helper with `-Package` to regenerate it on Windows.

The Rust test suite (`tests/engine_checks.rs`) covers state-name parsing, one-state-per-viewer locking, late joiners getting a foothold, neutral and enemy captures, growing beyond home borders, simultaneous fronts, the 1-troop heart, the 100-heart troop bonus, the 5,000-heart nuke, gift classification by name (Paper Crane, Galaxy, Rose), medium shield/jet, banked large gifts, nuke blocking, between-round gift banking and round-two application, elimination and revive, land-based wins, the demo round and the reset. Invariants (land counts equal owned counties, living states own land, front targets are not owned by the attacker) are checked continuously during the long battle and demo tests.

## Notes and limitations

- Remote avatars use `egui_extras` HTTP loaders (`ehttp`/`ureq`/`rustls`). They are best-effort: if an image is slow or unreachable the initials disc remains.
- The initial window size is 1080 x 1920. On a display shorter than that, pass `--size 540x960` or resize; the stage letterboxes inside the window.
- The map base and line overlay are rendered once at 2x (2000 x 1240) on a worker-less startup path, then composited to a 2072 x 1664 offscreen texture each frame.
- The original web build in `../territory_wars` is untouched and remains a useful reference and fallback.
- Fonts: Barlow Condensed, Space Mono, Teko (SIL Open Font License 1.1). Map geometry: US Atlas counties/states as bundled in the parent project.

## Meuler Stream Server

[Meuler Stream Server](https://github.com/OnlineTechSupportBiz/meuler-stream-server) is the standalone browser-based host activity server. It runs Scrapling's stealth Chromium with a persistent profile, opens TikTok login for one manual sign-in, saves `data/session.json` (and the profile), and exposes `GET /status`, `POST /login`, `POST /activity`, `POST /chat`, `POST /like` on `127.0.0.1:4195`. `POST /activity` accepts `{text, likes}`, enforces a minimum gap with jitter and performs mouse-moved like clicks plus chunked human-speed chat typing. Set `MEULER_URL=http://127.0.0.1:4195` in `bridge/host.env` to route host activity through it; the bridge's `tiktok-live-connector` `sendMessage` path remains as a fallback.

## Host activity in the bridge

`bridge/tiktok-bridge.mjs --host-state Texas [--host-every 45]` (or `TW_HOST_STATE` in `bridge/host.env`) posts that state name to the LIVE chat on a timer after connecting. It uses `tiktok-live-connector` 2.6 `connection.sendMessage`, which needs a `session` cookie bundle (`TIKTOK_SESSION_ID` and `TIKTOK_TARGET_IDC`) and an Euler Stream key with send-chat access (`EULER_SIGN_API_KEY`). `bridge/host.env` is loaded automatically if present and is gitignored. The connector exposes sending chat only; likes are receive-only. Each post echoes back through the chat listener and goes to the local app as a normal state comment.
