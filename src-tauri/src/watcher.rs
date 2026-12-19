use crate::capture::{capture_rect_rgba, check_fortnite_visibility_on_monitor, resolve_monitor};
use crate::mmr::{lookup_player_mmr, PlayerMmrRecord};
use crate::ocr::{detect_rgba, get_status};
use crate::scoreboard::{
    crop_rgba_norm, detect_match_result, has_scoreboard_signature, parse_right_lobby_panel,
    parse_scoreboard_ocr, ParsedScoreboard, PlaylistKey,
};
use crate::session::{load_session, record_match_result, SessionState};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayerLiveEntry {
    pub raw_name: String,
    pub lookup_name: String,
    pub clan_tag: Option<String>,
    pub team: String,
    pub confidence: f32,
    pub mmr: Option<PlayerMmrRecord>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScoreboardSnapshot {
    pub playlist: String,
    pub playlist_label: String,
    pub playlist_source: String,
    pub header_text: String,
    pub lobby_signature: String,
    pub scanned_at_ms: u64,
    pub players: Vec<PlayerLiveEntry>,
    pub status_note: String,
}

#[derive(Default)]
struct WatcherConfig {
    api_key: Option<String>,
    auto_scan: bool,
    last_lobby_sig: String,
    last_playlist: Option<PlaylistKey>,
}

pub struct WatcherController {
    running: Arc<AtomicBool>,
    monitor_index: Arc<AtomicI32>,
    manual_scan_flag: Arc<AtomicBool>,
    tab_hint_until_ms: Arc<AtomicU64>,
    config: Arc<Mutex<WatcherConfig>>,
    pub session: Arc<Mutex<SessionState>>,
}

impl Default for WatcherController {
    fn default() -> Self {
        Self {
            running: Arc::new(AtomicBool::new(false)),
            monitor_index: Arc::new(AtomicI32::new(0)),
            manual_scan_flag: Arc::new(AtomicBool::new(false)),
            tab_hint_until_ms: Arc::new(AtomicU64::new(0)),
            config: Arc::new(Mutex::new(WatcherConfig {
                api_key: None,
                auto_scan: true,
                last_lobby_sig: String::new(),
                last_playlist: None,
            })),
            session: Arc::new(Mutex::new(load_session())),
        }
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

impl WatcherController {
    pub fn set_api_key(&self, api_key: Option<String>) {
        let mut cfg = self.config.lock().unwrap();
        cfg.api_key = api_key.filter(|s| !s.trim().is_empty());
    }

    pub fn set_auto_scan(&self, enabled: bool) {
        let mut cfg = self.config.lock().unwrap();
        cfg.auto_scan = enabled;
    }

    pub fn is_auto_scan(&self) -> bool {
        self.config.lock().unwrap().auto_scan
    }

    pub fn set_monitor_index(&self, idx: i32) {
        self.monitor_index.store(idx, Ordering::Relaxed);
    }

    pub fn current_monitor_index(&self) -> i32 {
        self.monitor_index.load(Ordering::Relaxed)
    }

    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::Relaxed)
    }

    pub fn trigger_manual_scan(&self, monitor_index: i32) {
        self.monitor_index.store(monitor_index, Ordering::Relaxed);
        self.manual_scan_flag.store(true, Ordering::SeqCst);
    }

    pub fn notify_scoreboard_hint(&self, delay_ms: u64) {
        self.tab_hint_until_ms
            .store(now_ms().saturating_add(delay_ms), Ordering::SeqCst);
    }

    pub fn reset_lobby_memory(&self) {
        self.config.lock().unwrap().last_lobby_sig.clear();
    }

    pub fn start(&self, app: AppHandle, monitor_index: i32) {
        self.monitor_index.store(monitor_index, Ordering::Relaxed);
        if self.running.swap(true, Ordering::SeqCst) {
            return;
        }

        let running = self.running.clone();
        let mon_idx = self.monitor_index.clone();
        let manual = self.manual_scan_flag.clone();
        let tab_hint = self.tab_hint_until_ms.clone();
        let config = self.config.clone();
        let session = self.session.clone();

        std::thread::Builder::new()
            .name("rl-auto-watcher".into())
            .spawn(move || {
                let mut last_ocr_at = Instant::now() - Duration::from_secs(10);
                let mut last_rl_state: Option<bool> = None;

                while running.load(Ordering::Relaxed) {
                    let is_manual = manual.swap(false, Ordering::SeqCst);
                    let hint_ts = tab_hint.load(Ordering::Relaxed);
                    let hint_ready = hint_ts > 0 && now_ms() >= hint_ts;
                    if hint_ready {
                        tab_hint.store(0, Ordering::SeqCst);
                    }

                    let auto_enabled = config.lock().unwrap().auto_scan;
                    let idx = mon_idx.load(Ordering::Relaxed);
                    let mon = resolve_monitor(idx);

                    let vis = check_fortnite_visibility_on_monitor(&mon);
                    let rl_active = vis.fortnite_on_monitor && vis.center_visible;
                    if last_rl_state != Some(rl_active) {
                        last_rl_state = Some(rl_active);
                        let _ = app.emit(
                            "rl:game-status",
                            json!({
                                "present": vis.fortnite_found,
                                "foreground": rl_active,
                                "monitorLabel": mon.label,
                            }),
                        );
                    }

                    // Skip background polling when RL isn't focused unless user hit F9
                    if !is_manual && (!auto_enabled || !rl_active) {
                        std::thread::sleep(Duration::from_millis(380));
                        continue;
                    }

                    // Respect cooldown between automatic OCR passes
                    if !is_manual && !hint_ready && last_ocr_at.elapsed() < Duration::from_millis(900) {
                        std::thread::sleep(Duration::from_millis(160));
                        continue;
                    }

                    if !get_status().ready {
                        std::thread::sleep(Duration::from_millis(300));
                        continue;
                    }

                    // Capture full monitor frame (external GDI BitBlt — zero injection)
                    let Some(rgba) = capture_rect_rgba(mon.x, mon.y, mon.width, mon.height) else {
                        std::thread::sleep(Duration::from_millis(450));
                        continue;
                    };

                    let w = mon.width as usize;
                    let h = mon.height as usize;

                    // Once a match lobby IS locked: only do a lightweight cropped center-banner check every 8s
                    // for end-of-match Victory/Defeat (or react to manual F9 / new Tab scoreboard).
                    // While NOT locked yet: check the right-side match-start panel every 1.4s at native resolution!
                    let scoreboard_visible = has_scoreboard_signature(&rgba, w, h);
                    let lobby_locked = !config.lock().unwrap().last_lobby_sig.is_empty();
                    let min_interval = if lobby_locked {
                        Duration::from_secs(8)
                    } else {
                        Duration::from_millis(1400)
                    };
                    let periodic_check = last_ocr_at.elapsed() >= min_interval;
                    if !is_manual && !hint_ready && !scoreboard_visible && !periodic_check {
                        std::thread::sleep(Duration::from_millis(260));
                        continue;
                    }

                    last_ocr_at = Instant::now();
                    let _ = app.emit("rl:scan-state", json!({ "scanning": true }));

                    // A) Match-starting right-side lobby panel (cropped 1:1 native pixels for crisp names!)
                    if !lobby_locked || is_manual {
                        if let Some((crop, cw, ch)) = crop_rgba_norm(&rgba, w, h, 0.72, 0.30, 1.0, 0.78) {
                            let lobby_ocr = detect_rgba(&crop, cw, ch);
                            if lobby_ocr.ok {
                                if let Some(lobby) = parse_right_lobby_panel(
                                    &lobby_ocr.texts,
                                    lobby_ocr.resized_image_width,
                                    lobby_ocr.resized_image_height,
                                ) {
                                    let (prev_sig, api_key) = {
                                        let mut cfg = config.lock().unwrap();
                                        cfg.last_playlist = Some(lobby.playlist);
                                        (cfg.last_lobby_sig.clone(), cfg.api_key.clone())
                                    };
                                    // Lock immediately when full (no "Incoming Player" left); otherwise show partial & keep watching
                                    if is_manual || lobby.lobby_signature != prev_sig {
                                        if !lobby.has_incoming {
                                            config.lock().unwrap().last_lobby_sig =
                                                lobby.lobby_signature.clone();
                                        }
                                        let synthetic = ParsedScoreboard {
                                            playlist: lobby.playlist,
                                            playlist_label: lobby.playlist.label().to_string(),
                                            playlist_source: "match_start_panel".to_string(),
                                            players: lobby.players,
                                            header_text: String::new(),
                                            lobby_signature: lobby.lobby_signature,
                                        };
                                        emit_and_resolve_scoreboard(&app, synthetic, api_key);
                                    }
                                    let _ = app.emit("rl:scan-state", json!({ "scanning": false }));
                                    std::thread::sleep(Duration::from_millis(260));
                                    continue;
                                }
                            }
                        }
                    }

                    // B) Cropped center Victory/Defeat banner check (reliable end-of-match W/L tracking)
                    if lobby_locked || periodic_check {
                        if let Some((crop, cw, ch)) = crop_rgba_norm(&rgba, w, h, 0.22, 0.10, 0.78, 0.48) {
                            let banner_ocr = detect_rgba(&crop, cw, ch);
                            if banner_ocr.ok {
                                if let Some(won) = detect_match_result(&banner_ocr.texts) {
                                    let pl = {
                                        let mut cfg = config.lock().unwrap();
                                        cfg.last_lobby_sig.clear();
                                        cfg.last_playlist.unwrap_or(PlaylistKey::Ranked2v2)
                                    };
                                    let mut sess = session.lock().unwrap();
                                    if record_match_result(&mut sess, pl, won, true) {
                                        let _ = app.emit("rl:session-update", sess.clone());
                                    }
                                }
                            }
                        }
                    }

                    // C) Full scoreboard OCR fallback (Tab pressed or manual F9)
                    if is_manual || hint_ready || scoreboard_visible {
                        let ocr_res = detect_rgba(&rgba, w, h);
                        if ocr_res.ok {
                            if let Some(parsed) = parse_scoreboard_ocr(
                                &ocr_res.texts,
                                ocr_res.resized_image_width,
                                ocr_res.resized_image_height,
                            ) {
                                let (prev_sig, api_key) = {
                                    let mut cfg = config.lock().unwrap();
                                    cfg.last_playlist = Some(parsed.playlist);
                                    (cfg.last_lobby_sig.clone(), cfg.api_key.clone())
                                };

                                if is_manual || parsed.lobby_signature != prev_sig {
                                    config.lock().unwrap().last_lobby_sig =
                                        parsed.lobby_signature.clone();
                                    emit_and_resolve_scoreboard(&app, parsed, api_key);
                                }
                            } else if is_manual {
                                let _ = app.emit(
                                    "rl:scan-note",
                                    json!({ "note": "No lobby or scoreboard found yet." }),
                                );
                            }
                        }
                    }

                    let _ = app.emit("rl:scan-state", json!({ "scanning": false }));
                    std::thread::sleep(Duration::from_millis(280));
                }
            })
            .ok();
    }

    pub fn stop(&self) {
        self.running.store(false, Ordering::SeqCst);
    }
}

fn emit_and_resolve_scoreboard(app: &AppHandle, parsed: ParsedScoreboard, api_key: Option<String>) {
    // Emit immediately with detected names + playlist so UI feels instant
    let initial_players: Vec<PlayerLiveEntry> = parsed
        .players
        .iter()
        .map(|p| PlayerLiveEntry {
            raw_name: p.raw_name.clone(),
            lookup_name: p.lookup_name.clone(),
            clan_tag: p.clan_tag.clone(),
            team: match p.team {
                crate::scoreboard::TeamSide::Blue => "blue".into(),
                crate::scoreboard::TeamSide::Orange => "orange".into(),
            },
            confidence: p.confidence,
            mmr: None,
        })
        .collect();

    let mut snapshot = ScoreboardSnapshot {
        playlist: serde_json::to_value(parsed.playlist)
            .ok()
            .and_then(|v| v.as_str().map(|s| s.to_string()))
            .unwrap_or_else(|| "unknown".into()),
        playlist_label: parsed.playlist_label.clone(),
        playlist_source: parsed.playlist_source.clone(),
        header_text: parsed.header_text.clone(),
        lobby_signature: parsed.lobby_signature.clone(),
        scanned_at_ms: now_ms(),
        players: initial_players,
        status_note: format!(
            "Detected {} ({} players) — looking up MMR...",
            parsed.playlist_label,
            parsed.players.len()
        ),
    };
    let _ = app.emit("rl:scoreboard-update", &snapshot);

    // Resolve each player's MMR sequentially (friendly to rate limits) & stream updates
    for entry in snapshot.players.iter_mut() {
        let rec = lookup_player_mmr(&entry.lookup_name, None, api_key.as_deref(), false);
        entry.mmr = Some(rec);
    }

    let ok_count = snapshot
        .players
        .iter()
        .filter(|p| p.mmr.as_ref().is_some_and(|m| m.status == "ok"))
        .count();
    let needs_key = snapshot
        .players
        .iter()
        .any(|p| p.mmr.as_ref().is_some_and(|m| m.status == "needs_api_key"));

    snapshot.status_note = if needs_key {
        "Add a TRN API key in Settings for live Tracker lookups.".into()
    } else if ok_count == snapshot.players.len() {
        format!("Live MMR loaded for all {} players.", ok_count)
    } else {
        format!("Loaded {}/{} players.", ok_count, snapshot.players.len())
    };
    snapshot.scanned_at_ms = now_ms();
    let _ = app.emit("rl:scoreboard-update", &snapshot);
}
