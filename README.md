# BoostRead — External Rocket League MMR & Session HUD

Always-on-top, transparent, click-through Windows companion overlay for Rocket League that displays live MMR, Peak/High MMR, custom club colors, and per-mode session records automatically — with **zero game injection, zero memory reading, and zero modification of game files** (100% Easy Anti-Cheat safe).

## How It Works

1. **Official Rocket League Stats API (`127.0.0.1:49123`)** — Reads live match telemetry (`UpdateState`, `MatchCreated`, `MatchEnded`, `MatchDestroyed`) natively streamed by Rocket League when `TAStatsAPI.ini` is enabled. Provides exact player platform IDs (`Steam|...`, `Epic|...`, `XboxOne|...`, `PS4|...`, `Switch|...`), exact team assignments, custom club hex colors, exact playlist IDs across all modes, automatic late-joiner fill-in, and `MatchGuid`-deduplicated win/loss detection.
2. **Read-Only `Launch.log` Sync** — Detects your local account ID (`Steam|...|0` / `Epic|...|0`) so your team is always on the left wing and opponents on the right wing.
3. **Live Multi-Platform MMR Engine (`mmr-api-v2` + Steam XML + Local Peak History + Optional RapidAPI)**
   - Live current MMR, Rank, and Division across all playlists via `https://mmr.kmdw.dev` (free, zero API key, ~250ms, customizable server URL in Settings).
   - Free Steam vanity/profile resolution via official Steam Community XML.
   - Persistent local Peak MMR history (`HI`) tracked per exact `PrimaryId` across matches & sessions.
   - Optional RapidAPI (`rocket-league1.p.rapidapi.com`) key in Settings for external all-time Peak MMR (`PK`), Games Played, Win Streak, and manual Epic/PSN/Xbox username lookups.
4. **Calibrated Visual OCR Fallback (PaddleOCR ONNX)** — Automatically activates only if Stats API isn't connected, watching the right-side pre-match lobby panel, Tab scoreboard (filtering titles/clan tags), custom score-box colors, and confirmed victory/defeat banners.

## Controls & Hotkeys

- **`F10`** — Toggle between minimal top-bar score wings and Full Breakdown Deck (`Esc` closes Deck).
- **`F8`** — Toggle click-through lock in HUD mode.
- **`F9`** — Trigger manual visual scan fallback.

## Dual-Monitor Support

Defaults to **Auto (Follow Rocket League Window)** using exact Win32 physical pixel coordinates so mixed-resolution / negative-coordinate dual-monitor setups (e.g., `1920x1080` primary + `2560x1440` secondary) align cleanly without DPI drift.

## Build & Test

```bash
npm install
npm run lint
npm test
npm run build
cargo test --manifest-path src-tauri/Cargo.toml
cargo build --release --manifest-path src-tauri/Cargo.toml
```
