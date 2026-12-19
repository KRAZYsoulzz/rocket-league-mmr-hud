# BoostRead — Rocket League MMR HUD

Visual-only, always-on-top Rocket League MMR overlay built with **Tauri v2 + Rust + local PaddleOCR (PP-OCRv4 ONNX)** — zero game injection.

## Key Features
- **Zero-Button Auto-Scanning (ON by default):** Watches Rocket League externally (`GDI BitBlt`) and automatically scans the scoreboard whenever it appears (or when you naturally tap `Tab`).
- **Auto Playlist Detection:** Reads the scoreboard header (with player-count fallback) to lock onto the active mode — **Competitive 1v1 / 2v2 / 3v3**, **Casual**, **Rumble**, **Hoops**, **Dropshot**, **Snow Day**, and **Tournament**.
- **All Playlists View (`F10`):** Click any player in the compact overlay to inspect all of their playlist ratings, ranks, divisions, peak MMR, matches played, and win streaks.
- **Persistent Cache:** Caches lookups locally in `%APPDATA%\rocket-league-mmr-hud\mmr-cache.json` so lobbies stay instant and friendly to rate limits.
- **Global Hotkeys:**
  - `F8` — Toggle **Click-Through** lock
  - `F9` — Optional manual force re-scan
  - `F10` — Toggle **Compact HUD** ↔ **Full Deck**

## Tracker Network API Key (Optional)
Tracker Network may block anonymous requests (`403`) or rate-limit lookups. Open **Full Deck (`F10`) → Settings** to add a personal TRN API Key (stored locally on your PC).

## Development
```bash
npm install
npm run lint
npm test
npm run build
npm run tauri:dev
```
Rust tests:
```bash
cd src-tauri && cargo test
```
