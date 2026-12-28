use crate::capture::{
    capture_rect_rgba, check_fortnite_visibility_on_monitor, find_rocket_league_monitor,
    resolve_monitor,
};
use crate::log_reader::{read_current_launch_log, LocalLogInfo};
use crate::mmr::{
    lookup_player_mmr_with_id, remember_player_identity, LookupOptions, PlayerMmrRecord,
    DEFAULT_MMR_API_BASE,
};
use crate::ocr::{detect_rgba, get_status};
use crate::scoreboard::{
    crop_rgba_norm, detect_match_result_for_team, detect_rl_hud_scale_strip,
    parse_ingame_scoreboard_crop, parse_right_lobby_panel, sample_score_box_club_colors,
    split_clan_tag, ParsedScoreboard, PlaylistKey, TeamSide,
};
use crate::session::{
    load_session, record_match_result_detailed, update_session_playlist_mmr, MatchPlayerStats,
    SessionState,
};
use crate::stats_api::{
    inspect_stats_api_ini, is_ignored_practice_playlist, is_recordable_online_playlist,
    run_stats_api_loop, LiveMatchState, StatsApiStatus, StatsEvent,
};
use crate::storage::append_diag_log;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter};

/// Post-match PsyNet MMR reconciliation retry schedule (cumulative: 3.5s, 8s, 13s, 19s, 26s, 34s).
const POST_MATCH_MMR_RETRY_DELAYS_MS: [u64; 6] = [3500, 4500, 5000, 6000, 7000, 8000];
const MAX_SEEN_IDENTITIES: usize = 512;

struct MmrLookupTarget {
    index: usize,
    lookup_name: String,
    primary_id: Option<String>,
    platform: Option<String>,
    force_refresh: bool,
}

struct MmrLookupJob {
    generation: u64,
    lobby_signature: String,
    expected_match_guid: Option<String>,
    resolved_playlist: PlaylistKey,
    is_ocr: bool,
    opts: LookupOptions,
    targets: Vec<MmrLookupTarget>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayerLiveEntry {
    pub raw_name: String,
    pub lookup_name: String,
    #[serde(default)]
    pub primary_id: Option<String>,
    #[serde(default)]
    pub platform: Option<String>,
    pub clan_tag: Option<String>,
    pub team: String, // "blue" (left / my team) | "orange" (right / opponent)
    pub confidence: f32,
    pub mmr: Option<PlayerMmrRecord>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TeamTheme {
    pub name: String,
    pub primary_color: String,
    pub secondary_color: Option<String>,
    pub score: Option<i32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScoreboardSnapshot {
    pub playlist: String,
    pub playlist_label: String,
    pub playlist_source: String,
    pub header_text: String,
    pub lobby_signature: String,
    #[serde(default)]
    pub match_guid: Option<String>,
    #[serde(default)]
    pub arena: Option<String>,
    #[serde(default)]
    pub left_team: TeamTheme,
    #[serde(default)]
    pub right_team: TeamTheme,
    #[serde(default)]
    pub in_match: bool,
    pub scanned_at_ms: u64,
    pub players: Vec<PlayerLiveEntry>,
    pub status_note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemTelemetryStatus {
    pub stats_api: StatsApiStatus,
    pub local_player_name: Option<String>,
    pub local_primary_id: Option<String>,
    pub active_source: String, // "stats_api" | "visual_ocr" | "idle"
    pub rl_running: bool,
    pub rl_monitor_label: String,
    #[serde(default)]
    pub detected_hud_scale: Option<f32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayerBoostTelemetry {
    pub boost: u8,
    pub boosting: bool,
    pub demolished: bool,
}

struct WatcherConfig {
    mmr_api_base: Option<String>,
    rapidapi_key: Option<String>,
    auto_scan: bool,
    last_lobby_sig: String,
    last_playlist: Option<PlaylistKey>,
    current_players: Vec<PlayerLiveEntry>,
    last_snapshot: Option<ScoreboardSnapshot>,
    local_log: LocalLogInfo,
    stats_status: StatsApiStatus,
    active_match_guid: Option<String>,
    active_my_team_num: u8,
    active_my_team_name: String,
    active_opp_team_name: String,
    active_playlist_id: i64,
    active_is_online: bool,
    active_is_replay: bool,
    active_arena: String,
    active_overtime: bool,
    active_scores: (i32, i32),
    active_match_started: bool,
    active_local_pre_match_mmr: Option<i32>,
    active_player_stats: Vec<MatchPlayerStats>,
    lookup_generation: u64,
    seen_identities: HashMap<String, String>,
    last_boost_emit_ms: u64,
    last_boost_payload: HashMap<String, PlayerBoostTelemetry>,
    active_source: String,
    rl_running: bool,
    rl_monitor_label: String,
    detected_hud_scale: Option<f32>,
    hud_scale_auto_done: bool,
    hud_scale_calibrated_guid: Option<String>,
}

impl Default for WatcherConfig {
    fn default() -> Self {
        let (ini_found, enabled_in_ini, configured_port) = inspect_stats_api_ini();
        let local_log = read_current_launch_log();
        if let (Some(ref name), Some(ref pid)) = (&local_log.local_player_name, &local_log.local_primary_id) {
            remember_player_identity(name, pid);
        }
        Self {
            mmr_api_base: Some(DEFAULT_MMR_API_BASE.to_string()),
            rapidapi_key: None,
            auto_scan: true,
            last_lobby_sig: String::new(),
            last_playlist: None,
            current_players: Vec::new(),
            last_snapshot: None,
            local_log,
            stats_status: StatsApiStatus {
                ini_found,
                enabled_in_ini,
                configured_port,
                connected: false,
                in_match: false,
                last_event: None,
            },
            active_match_guid: None,
            active_my_team_num: 0,
            active_my_team_name: String::new(),
            active_opp_team_name: String::new(),
            active_playlist_id: -1,
            active_is_online: false,
            active_is_replay: false,
            active_arena: String::new(),
            active_overtime: false,
            active_scores: (0, 0),
            active_match_started: false,
            active_local_pre_match_mmr: None,
            active_player_stats: Vec::new(),
            lookup_generation: 0,
            seen_identities: HashMap::new(),
            last_boost_emit_ms: 0,
            last_boost_payload: HashMap::new(),
            active_source: "idle".into(),
            rl_running: false,
            rl_monitor_label: String::new(),
            detected_hud_scale: None,
            hud_scale_auto_done: false,
            hud_scale_calibrated_guid: None,
        }
    }
}

pub struct WatcherController {
    running: Arc<AtomicBool>,
    monitor_index: Arc<AtomicI32>,
    manual_scan_flag: Arc<AtomicBool>,
    tab_hint_until_ms: Arc<AtomicU64>,
    stats_in_match: Arc<AtomicBool>,
    config: Arc<Mutex<WatcherConfig>>,
    pub session: Arc<Mutex<SessionState>>,
}

impl Default for WatcherController {
    fn default() -> Self {
        Self {
            running: Arc::new(AtomicBool::new(false)),
            monitor_index: Arc::new(AtomicI32::new(-1)), // -1 = Auto-follow Rocket League monitor
            manual_scan_flag: Arc::new(AtomicBool::new(false)),
            tab_hint_until_ms: Arc::new(AtomicU64::new(0)),
            stats_in_match: Arc::new(AtomicBool::new(false)),
            config: Arc::new(Mutex::new(WatcherConfig::default())),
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

fn default_left_theme() -> TeamTheme {
    TeamTheme {
        name: "BLUE".into(),
        primary_color: "#29C5FF".into(),
        secondary_color: Some("#0D6EFD".into()),
        score: None,
    }
}

fn default_right_theme() -> TeamTheme {
    TeamTheme {
        name: "ORANGE".into(),
        primary_color: "#FF7A1A".into(),
        secondary_color: Some("#C2410C".into()),
        score: None,
    }
}

fn empty_idle_snapshot(note: &str) -> ScoreboardSnapshot {
    ScoreboardSnapshot {
        playlist: "unknown".into(),
        playlist_label: "Waiting for Match".into(),
        playlist_source: "none".into(),
        header_text: String::new(),
        lobby_signature: String::new(),
        match_guid: None,
        arena: None,
        left_team: default_left_theme(),
        right_team: default_right_theme(),
        in_match: false,
        scanned_at_ms: now_ms(),
        players: Vec::new(),
        status_note: note.into(),
    }
}

fn playlist_key_to_wire(pl: PlaylistKey) -> String {
    serde_json::to_value(pl)
        .ok()
        .and_then(|v| v.as_str().map(|s| s.to_string()))
        .unwrap_or_else(|| "unknown".into())
}

impl WatcherController {
    pub fn set_api_key(&self, api_key: Option<String>) {
        let mut cfg = self.config.lock().unwrap_or_else(|e| e.into_inner());
        cfg.rapidapi_key = api_key.filter(|s| !s.trim().is_empty());
    }

    pub fn set_mmr_api_base(&self, base_url: Option<String>) {
        let mut cfg = self.config.lock().unwrap_or_else(|e| e.into_inner());
        cfg.mmr_api_base = base_url
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .or_else(|| Some(DEFAULT_MMR_API_BASE.to_string()));
    }

    pub fn lookup_options(&self) -> LookupOptions {
        let cfg = self.config.lock().unwrap_or_else(|e| e.into_inner());
        LookupOptions {
            mmr_api_base: cfg.mmr_api_base.clone(),
            rapidapi_key: cfg.rapidapi_key.clone(),
        }
    }

    pub fn mark_hud_scale_calibrated(&self) {
        let mut cfg = self.config.lock().unwrap_or_else(|e| e.into_inner());
        cfg.hud_scale_auto_done = true;
    }

    pub fn set_auto_scan(&self, enabled: bool) {
        let mut cfg = self.config.lock().unwrap_or_else(|e| e.into_inner());
        cfg.auto_scan = enabled;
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
        let mut cfg = self.config.lock().unwrap_or_else(|e| e.into_inner());
        cfg.lookup_generation = cfg.lookup_generation.wrapping_add(1);
        cfg.last_lobby_sig.clear();
        cfg.current_players.clear();
        cfg.active_match_guid = None;
        cfg.active_match_started = false;
    }

    pub fn current_snapshot(&self) -> Option<ScoreboardSnapshot> {
        self.config
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .last_snapshot
            .clone()
    }

    pub fn detect_hud_scale_now(
        &self,
        app: &AppHandle,
        monitor_index: i32,
        forced: bool,
    ) -> Option<f32> {
        let mon = resolve_monitor(monitor_index);
        let strip_h = (((mon.height as f32) * 0.07).round().max(48.0) as i32).min(mon.height);
        let rgba = capture_rect_rgba(mon.x, mon.y, mon.width, strip_h)?;
        let scale = detect_rl_hud_scale_strip(
            &rgba,
            mon.width as usize,
            mon.height as usize,
            strip_h as usize,
        )?;
        {
            let mut cfg = self.config.lock().unwrap_or_else(|e| e.into_inner());
            cfg.detected_hud_scale = Some(scale);
            cfg.hud_scale_auto_done = true;
        }
        let _ = app.emit(
            "rl:hud-scale-detected",
            json!({ "scale": scale, "forced": forced }),
        );
        emit_system_status(app, &self.config);
        Some(scale)
    }

    pub fn system_status(&self) -> SystemTelemetryStatus {
        let cfg = self.config.lock().unwrap_or_else(|e| e.into_inner());
        SystemTelemetryStatus {
            stats_api: cfg.stats_status.clone(),
            local_player_name: cfg.local_log.local_player_name.clone(),
            local_primary_id: cfg.local_log.local_primary_id.clone(),
            active_source: cfg.active_source.clone(),
            rl_running: cfg.rl_running,
            rl_monitor_label: cfg.rl_monitor_label.clone(),
            detected_hud_scale: cfg.detected_hud_scale,
        }
    }

    pub fn start(&self, app: AppHandle, monitor_index: i32) {
        self.monitor_index.store(monitor_index, Ordering::Relaxed);
        if self.running.swap(true, Ordering::SeqCst) {
            return;
        }

        let (mmr_tx, mmr_rx) = mpsc::channel::<MmrLookupJob>();

        // Thread 0: Dedicated background MMR worker (keeps 30 Hz telemetry and OCR loops non-blocking)
        {
            let running = self.running.clone();
            let config = self.config.clone();
            let session = self.session.clone();
            let app_mmr = app.clone();

            std::thread::Builder::new()
                .name("rl-mmr-worker".into())
                .spawn(move || {
                    run_mmr_worker_loop(running, mmr_rx, app_mmr, config, session);
                })
                .ok();
        }

        // Thread 1: Official Rocket League Stats API TCP stream (zero injection, zero memory reading)
        {
            let running = self.running.clone();
            let config = self.config.clone();
            let session = self.session.clone();
            let stats_in_match = self.stats_in_match.clone();
            let monitor_index = self.monitor_index.clone();
            let app_stats = app.clone();
            let mmr_tx_stats = mmr_tx.clone();

            let port = std::env::var("RL_STATS_API_PORT")
                .ok()
                .and_then(|s| s.parse::<u16>().ok())
                .unwrap_or_else(|| {
                    config
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .stats_status
                        .configured_port
                });

            std::thread::Builder::new()
                .name("rl-stats-stream".into())
                .spawn(move || {
                    append_diag_log(
                        "info",
                        "stats_api",
                        &format!("Starting official Stats API listener on 127.0.0.1:{port}"),
                        None,
                    );
                    run_stats_api_loop(port, running, move |event| {
                        handle_stats_event(
                            &app_stats,
                            &config,
                            &session,
                            &stats_in_match,
                            &monitor_index,
                            &mmr_tx_stats,
                            event,
                        );
                    });
                })
                .ok();
        }

        // Thread 2: Auto-monitor follower + Launch.log sync + Visual OCR fallback (only when Stats API isn't in match)
        {
            let running = self.running.clone();
            let mon_idx = self.monitor_index.clone();
            let manual = self.manual_scan_flag.clone();
            let tab_hint = self.tab_hint_until_ms.clone();
            let stats_in_match = self.stats_in_match.clone();
            let config = self.config.clone();
            let session = self.session.clone();
            let mmr_tx_ocr = mmr_tx;

            std::thread::Builder::new()
                .name("rl-visual-watcher".into())
                .spawn(move || {
                    let mut last_ocr_at = Instant::now() - Duration::from_secs(10);
                    let mut last_log_sync = Instant::now() - Duration::from_secs(10);
                    let mut last_rl_state: Option<bool> = None;
                    let mut last_attached_mon_id: Option<i64> = None;
                    let mut pending_result_votes: Option<(bool, u8)> = None;

                    while running.load(Ordering::Relaxed) {
                        let is_manual = manual.swap(false, Ordering::SeqCst);
                        let hint_ts = tab_hint.load(Ordering::Relaxed);
                        let hint_ready = hint_ts > 0 && now_ms() >= hint_ts;
                        if hint_ready {
                            tab_hint.store(0, Ordering::SeqCst);
                        }

                        // Refresh read-only Launch.log every 4s for local identity & playlist
                        if last_log_sync.elapsed() >= Duration::from_secs(4) {
                            last_log_sync = Instant::now();
                            let log_info = read_current_launch_log();
                            if let (Some(ref name), Some(ref pid)) =
                                (&log_info.local_player_name, &log_info.local_primary_id)
                            {
                                remember_player_identity(name, pid);
                            }
                            let mut cfg = config.lock().unwrap_or_else(|e| e.into_inner());
                            cfg.local_log = log_info;
                        }

                        let idx = mon_idx.load(Ordering::Relaxed);
                        let mon = resolve_monitor(idx);
                        let vis = check_fortnite_visibility_on_monitor(&mon);
                        let rl_active = vis.fortnite_on_monitor && vis.center_visible;

                        // Auto-follow Rocket League across dual monitors (1920x1080 + 2560x1440)
                        if idx < 0 {
                            if let Some(rl_mon) = find_rocket_league_monitor() {
                                if last_attached_mon_id != Some(rl_mon.id) {
                                    last_attached_mon_id = Some(rl_mon.id);
                                    let _ = app.emit(
                                        "rl:auto-monitor-changed",
                                        json!({
                                            "monitorId": rl_mon.id,
                                            "monitorIndex": rl_mon.index,
                                            "label": rl_mon.label,
                                        }),
                                    );
                                    crate::reposition_hud_if_in_hud_mode(&app, rl_mon.index as i32);
                                }
                            }
                        }

                        {
                            let mut cfg = config.lock().unwrap_or_else(|e| e.into_inner());
                            cfg.rl_running = vis.fortnite_found;
                            cfg.rl_monitor_label = mon.label.clone();
                        }

                        crate::sync_window_with_rl_state(&app, vis.fortnite_found);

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
                            emit_system_status(&app, &config);
                        }

                        // If official Stats API is streaming the active match, skip OCR completely (0% OCR CPU!)
                        if stats_in_match.load(Ordering::Relaxed) && !is_manual {
                            pending_result_votes = None;
                            std::thread::sleep(Duration::from_millis(550));
                            continue;
                        }

                        let auto_enabled = config.lock().unwrap_or_else(|e| e.into_inner()).auto_scan;
                        if !is_manual && (!auto_enabled || !rl_active) {
                            std::thread::sleep(Duration::from_millis(450));
                            continue;
                        }

                        if !get_status().ready {
                            std::thread::sleep(Duration::from_millis(350));
                            continue;
                        }

                        let lobby_locked = !config
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .last_lobby_sig
                            .is_empty();
                        let min_interval = if lobby_locked {
                            Duration::from_secs(4)
                        } else {
                            Duration::from_millis(1200)
                        };
                        if !is_manual && !hint_ready && last_ocr_at.elapsed() < min_interval {
                            std::thread::sleep(Duration::from_millis(220));
                            continue;
                        }

                        let Some(rgba) = capture_rect_rgba(mon.x, mon.y, mon.width, mon.height) else {
                            std::thread::sleep(Duration::from_millis(450));
                            continue;
                        };

                        let w = mon.width as usize;
                        let h = mon.height as usize;
                        last_ocr_at = Instant::now();
                        let _ = app.emit("rl:scan-state", json!({ "scanning": true }));

                        if !lobby_locked || is_manual || hint_ready {
                            let (left_hex, right_hex) = sample_score_box_club_colors(&rgba, w, h);
                            let mut found_match = false;

                            // Visual Target 1: Pre-match right-side lobby panel (Server: / READY)
                            if let Some((crop, cw, ch)) =
                                crop_rgba_norm(&rgba, w, h, 0.72, 0.30, 1.0, 0.78)
                            {
                                let lobby_ocr = detect_rgba(&crop, cw, ch);
                                if lobby_ocr.ok {
                                    if let Some(lobby) = parse_right_lobby_panel(
                                        &lobby_ocr.texts,
                                        lobby_ocr.resized_image_width,
                                        lobby_ocr.resized_image_height,
                                    ) {
                                        found_match = true;
                                        let (prev_sig, log_pl, opts) = {
                                            let mut cfg =
                                                config.lock().unwrap_or_else(|e| e.into_inner());
                                            let pl = if cfg.local_log.active_playlist != PlaylistKey::Unknown {
                                                cfg.local_log.active_playlist
                                            } else {
                                                lobby.playlist
                                            };
                                            cfg.last_playlist = Some(pl);
                                            cfg.active_source = "visual_ocr".into();
                                            (
                                                cfg.last_lobby_sig.clone(),
                                                pl,
                                                LookupOptions {
                                                    mmr_api_base: cfg.mmr_api_base.clone(),
                                                    rapidapi_key: cfg.rapidapi_key.clone(),
                                                },
                                            )
                                        };
                                        if is_manual || lobby.lobby_signature != prev_sig {
                                            if !lobby.has_incoming {
                                                config
                                                    .lock()
                                                    .unwrap_or_else(|e| e.into_inner())
                                                    .last_lobby_sig = lobby.lobby_signature.clone();
                                            }
                                            let synthetic = ParsedScoreboard {
                                                playlist: log_pl,
                                                playlist_label: log_pl.label().to_string(),
                                                playlist_source: "match_start_panel".to_string(),
                                                players: lobby.players,
                                                header_text: String::new(),
                                                lobby_signature: lobby.lobby_signature,
                                            };
                                            emit_and_merge_ocr_scoreboard(
                                                &app,
                                                &config,
                                                &mmr_tx_ocr,
                                                synthetic,
                                                opts,
                                                left_hex.clone(),
                                                right_hex.clone(),
                                            );
                                        }
                                    }
                                }
                            }

                            // Visual Target 2: In-game Tab scoreboard (merges missing players only!)
                            if !found_match {
                                if let Some((crop, cw, ch)) =
                                    crop_rgba_norm(&rgba, w, h, 0.25, 0.30, 0.72, 0.72)
                                {
                                    let sb_ocr = detect_rgba(&crop, cw, ch);
                                    if sb_ocr.ok {
                                        if let Some(mut parsed) = parse_ingame_scoreboard_crop(
                                            &sb_ocr.texts,
                                            sb_ocr.resized_image_width,
                                            sb_ocr.resized_image_height,
                                        ) {
                                            found_match = true;
                                            let (prev_sig, opts) = {
                                                let mut cfg = config
                                                    .lock()
                                                    .unwrap_or_else(|e| e.into_inner());
                                                if parsed.playlist_source == "player_count"
                                                    && cfg.local_log.active_playlist
                                                        != PlaylistKey::Unknown
                                                {
                                                    parsed.playlist = cfg.local_log.active_playlist;
                                                    parsed.playlist_label =
                                                        parsed.playlist.label().to_string();
                                                    parsed.playlist_source = "launch_log".into();
                                                }
                                                cfg.last_playlist = Some(parsed.playlist);
                                                cfg.active_source = "visual_ocr".into();
                                                (
                                                    cfg.last_lobby_sig.clone(),
                                                    LookupOptions {
                                                        mmr_api_base: cfg.mmr_api_base.clone(),
                                                        rapidapi_key: cfg.rapidapi_key.clone(),
                                                    },
                                                )
                                            };
                                            if is_manual || parsed.lobby_signature != prev_sig {
                                                config
                                                    .lock()
                                                    .unwrap_or_else(|e| e.into_inner())
                                                    .last_lobby_sig =
                                                    parsed.lobby_signature.clone();
                                                emit_and_merge_ocr_scoreboard(
                                                    &app,
                                                    &config,
                                                    &mmr_tx_ocr,
                                                    parsed,
                                                    opts,
                                                    left_hex,
                                                    right_hex,
                                                );
                                            }
                                        }
                                    }
                                }
                            }

                            if !found_match && is_manual {
                                let _ = app.emit(
                                    "rl:scan-note",
                                    json!({ "note": "No pre-match lobby or Tab scoreboard visible." }),
                                );
                            }
                        } else if let Some((crop, cw, ch)) =
                            crop_rgba_norm(&rgba, w, h, 0.22, 0.10, 0.78, 0.48)
                        {
                            // Require 2 consecutive matching VICTORY/DEFEAT reads to prevent false positives
                            let banner_ocr = detect_rgba(&crop, cw, ch);
                            if banner_ocr.ok {
                                let local_team = {
                                    let cfg = config.lock().unwrap_or_else(|e| e.into_inner());
                                    resolve_local_team(&cfg)
                                };
                                if let Some(won) =
                                    detect_match_result_for_team(&banner_ocr.texts, local_team)
                                {
                                    let votes = match pending_result_votes {
                                        Some((prev_won, c)) if prev_won == won => c.saturating_add(1),
                                        _ => 1,
                                    };
                                    pending_result_votes = Some((won, votes));
                                    if votes >= 2 {
                                        pending_result_votes = None;
                                        let (pl, guid) = {
                                            let mut cfg =
                                                config.lock().unwrap_or_else(|e| e.into_inner());
                                            cfg.last_lobby_sig.clear();
                                            cfg.current_players.clear();
                                            (
                                                cfg.last_playlist.unwrap_or(PlaylistKey::Ranked2v2),
                                                cfg.local_log.active_match_guid.clone(),
                                            )
                                        };
                                        let mut sess =
                                            session.lock().unwrap_or_else(|e| e.into_inner());
                                        if record_match_result_detailed(
                                            &mut sess,
                                            pl,
                                            won,
                                            guid.as_deref(),
                                            None,
                                            None,
                                            None,
                                            false,
                                            Vec::new(),
                                            true,
                                        ) {
                                            let _ = app.emit("rl:session-update", sess.clone());
                                        }
                                    }
                                } else {
                                    pending_result_votes = None;
                                }
                            }
                        }

                        let _ = app.emit("rl:scan-state", json!({ "scanning": false }));
                        std::thread::sleep(Duration::from_millis(260));
                    }
                })
                .ok();
        }
    }

    pub fn stop(&self) {
        self.running.store(false, Ordering::SeqCst);
    }
}

fn emit_system_status(app: &AppHandle, config: &Arc<Mutex<WatcherConfig>>) {
    let cfg = config.lock().unwrap_or_else(|e| e.into_inner());
    let status = SystemTelemetryStatus {
        stats_api: cfg.stats_status.clone(),
        local_player_name: cfg.local_log.local_player_name.clone(),
        local_primary_id: cfg.local_log.local_primary_id.clone(),
        active_source: cfg.active_source.clone(),
        rl_running: cfg.rl_running,
        rl_monitor_label: cfg.rl_monitor_label.clone(),
        detected_hud_scale: cfg.detected_hud_scale,
    };
    drop(cfg);
    let _ = app.emit("rl:system-status", status);
}

fn resolve_local_team(cfg: &WatcherConfig) -> Option<TeamSide> {
    cfg.current_players.iter().find_map(|p| {
        let pid = p.primary_id.as_deref().unwrap_or("");
        let is_local = cfg.local_log.matches_local_player(pid, &p.lookup_name)
            || cfg.local_log.matches_local_player(pid, &p.raw_name);
        if !is_local {
            return None;
        }
        match p.team.as_str() {
            "blue" => Some(TeamSide::Blue),
            "orange" => Some(TeamSide::Orange),
            _ => None,
        }
    })
}

fn remember_identity_deduped(cfg: &mut WatcherConfig, name: &str, primary_id: &str) {
    let clean_name = name.trim();
    let clean_pid = primary_id.trim();
    if clean_name.len() < 2 || !clean_pid.contains('|') {
        return;
    }
    let key = clean_name.to_ascii_lowercase();
    if cfg.seen_identities.get(&key).map(String::as_str) == Some(clean_pid) {
        return;
    }
    if cfg.seen_identities.len() >= MAX_SEEN_IDENTITIES {
        cfg.seen_identities.clear();
    }
    cfg.seen_identities.insert(key, clean_pid.to_string());
    remember_player_identity(clean_name, clean_pid);
}

fn infer_early_leave_winner_team(
    is_online: bool,
    is_replay: bool,
    playlist_id: i64,
    match_started: bool,
    my_team_num: u8,
    scores: (i32, i32),
) -> Option<u8> {
    if !is_online || is_replay || !is_recordable_online_playlist(playlist_id) || !match_started {
        return None;
    }
    let opp_team_num = if my_team_num == 0 { 1 } else { 0 };
    if scores.0 > scores.1 {
        Some(my_team_num)
    } else {
        // Leaving while trailing or abandoning a tied online match counts as a loss
        Some(opp_team_num)
    }
}

fn is_lookup_job_current(cfg: &WatcherConfig, job: &MmrLookupJob) -> bool {
    cfg.lookup_generation == job.generation
        && cfg.last_lobby_sig == job.lobby_signature
        && cfg.active_match_guid == job.expected_match_guid
}

fn apply_mmr_lookup_results(
    cfg: &mut WatcherConfig,
    job: &MmrLookupJob,
    results: Vec<(usize, PlayerMmrRecord)>,
) -> Option<(ScoreboardSnapshot, Option<i32>)> {
    if !is_lookup_job_current(cfg, job) {
        return None;
    }
    let mut snapshot = cfg.last_snapshot.clone()?;
    if snapshot.lobby_signature != job.lobby_signature {
        return None;
    }

    for (idx, rec) in results {
        if let Some(slot) = snapshot.players.get_mut(idx) {
            if slot.platform.is_none() {
                slot.platform = rec.platform.clone();
            }
            if job.is_ocr && slot.primary_id.is_none() {
                slot.primary_id = rec.primary_id.clone();
            }
            slot.mmr = Some(rec);
        }
    }

    let ok_count = snapshot
        .players
        .iter()
        .filter(|p| p.mmr.as_ref().is_some_and(|m| m.status == "ok"))
        .count();
    snapshot.status_note = if ok_count == snapshot.players.len() {
        format!("Live MMR loaded for all {} players.", ok_count)
    } else if job.is_ocr {
        format!(
            "Loaded {}/{} players (enable Stats API for instant 100% IDs).",
            ok_count,
            snapshot.players.len()
        )
    } else {
        format!(
            "Live MMR loaded for {}/{} players.",
            ok_count,
            snapshot.players.len()
        )
    };
    snapshot.scanned_at_ms = now_ms();

    let local_rating = if job.is_ocr {
        None
    } else {
        let lr = snapshot.players.iter().find_map(|p| {
            let is_local = cfg
                .local_log
                .matches_local_player(p.primary_id.as_deref().unwrap_or(""), &p.lookup_name);
            if !is_local {
                return None;
            }
            p.mmr
                .as_ref()?
                .playlists
                .iter()
                .find(|pl| pl.key == job.resolved_playlist)
                .map(|pl| pl.rating)
        });
        if let Some(r) = lr {
            if cfg.active_local_pre_match_mmr.is_none() {
                cfg.active_local_pre_match_mmr = Some(r);
            }
        }
        lr
    };

    cfg.current_players = snapshot.players.clone();
    cfg.last_snapshot = Some(snapshot.clone());
    Some((snapshot, local_rating))
}

fn run_mmr_worker_loop(
    running: Arc<AtomicBool>,
    rx: mpsc::Receiver<MmrLookupJob>,
    app: AppHandle,
    config: Arc<Mutex<WatcherConfig>>,
    session: Arc<Mutex<SessionState>>,
) {
    while running.load(Ordering::Relaxed) {
        let mut job = match rx.recv_timeout(Duration::from_millis(250)) {
            Ok(j) => j,
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        };
        // Coalesce superseded queued jobs so rapid lobby changes only fetch the latest lobby
        while let Ok(newer) = rx.try_recv() {
            job = newer;
        }
        {
            let cfg = config.lock().unwrap_or_else(|e| e.into_inner());
            if !is_lookup_job_current(&cfg, &job) {
                continue;
            }
        }

        let results: Vec<(usize, PlayerMmrRecord)> = std::thread::scope(|s| {
            let handles: Vec<_> = job
                .targets
                .iter()
                .map(|target| {
                    let opts_ref = &job.opts;
                    s.spawn(move || {
                        let rec = lookup_player_mmr_with_id(
                            &target.lookup_name,
                            target.primary_id.as_deref(),
                            target.platform.as_deref(),
                            opts_ref,
                            target.force_refresh,
                        );
                        (target.index, rec)
                    })
                })
                .collect();
            handles
                .into_iter()
                .filter_map(|h| h.join().ok())
                .collect()
        });

        let committed = {
            let mut cfg = config.lock().unwrap_or_else(|e| e.into_inner());
            apply_mmr_lookup_results(&mut cfg, &job, results)
        };

        if let Some((snapshot, local_rating)) = committed {
            if let Some(r) = local_rating {
                let mut sess = session.lock().unwrap_or_else(|e| e.into_inner());
                if update_session_playlist_mmr(&mut sess, job.resolved_playlist, r, None, None) {
                    let _ = app.emit("rl:session-update", sess.clone());
                }
            }
            let _ = app.emit("rl:scoreboard-update", &snapshot);
        }
    }
}

fn reconcile_post_match_mmr<F, E>(
    session: &Arc<Mutex<SessionState>>,
    pl_key: PlaylistKey,
    guid: Option<&str>,
    pre_mmr: Option<i32>,
    delays_ms: &[u64],
    mut fetch_mmr: F,
    mut on_session_updated: E,
) -> bool
where
    F: FnMut(usize) -> Option<i32>,
    E: FnMut(SessionState),
{
    for (attempt, &delay_ms) in delays_ms.iter().enumerate() {
        if delay_ms > 0 {
            std::thread::sleep(Duration::from_millis(delay_ms));
        }
        if let Some(new_mmr) = fetch_mmr(attempt) {
            let is_last = attempt + 1 >= delays_ms.len();
            if !is_last && pre_mmr == Some(new_mmr) {
                continue;
            }
            let updated_snapshot = {
                let mut s = session.lock().unwrap_or_else(|e| e.into_inner());
                if update_session_playlist_mmr(&mut s, pl_key, new_mmr, guid, pre_mmr) {
                    Some(s.clone())
                } else {
                    None
                }
            };
            if let Some(snap) = updated_snapshot {
                on_session_updated(snap);
            }
            return true;
        }
    }
    false
}

fn handle_stats_event(
    app: &AppHandle,
    config: &Arc<Mutex<WatcherConfig>>,
    session: &Arc<Mutex<SessionState>>,
    stats_in_match: &Arc<AtomicBool>,
    monitor_index: &Arc<AtomicI32>,
    mmr_tx: &mpsc::Sender<MmrLookupJob>,
    event: StatsEvent,
) {
    match event {
        StatsEvent::Connected => {
            {
                let mut cfg = config.lock().unwrap_or_else(|e| e.into_inner());
                cfg.stats_status.connected = true;
                cfg.stats_status.last_event = Some("Connected".into());
            }
            append_diag_log("info", "stats_api", "Connected to Rocket League Stats API", None);
            emit_system_status(app, config);
        }
        StatsEvent::Disconnected => {
            stats_in_match.store(false, Ordering::SeqCst);
            {
                let mut cfg = config.lock().unwrap_or_else(|e| e.into_inner());
                cfg.stats_status.connected = false;
                cfg.stats_status.in_match = false;
                cfg.stats_status.last_event = Some("Disconnected".into());
                cfg.active_source = "idle".into();
            }
            emit_system_status(app, config);
        }
        StatsEvent::MatchCreated => {
            let log_info = read_current_launch_log();
            {
                let mut cfg = config.lock().unwrap_or_else(|e| e.into_inner());
                cfg.local_log = log_info;
                cfg.stats_status.in_match = true;
                cfg.stats_status.last_event = Some("MatchCreated".into());
                cfg.active_source = "stats_api".into();
                cfg.active_match_started = false;
            }
            stats_in_match.store(true, Ordering::SeqCst);
            emit_system_status(app, config);
        }
        StatsEvent::MatchDestroyed => {
            // If the player left/forfeited before MatchEnded/bHasWinner arrived, infer and record
            // the outcome (strictly deduplicated by MatchGuid) and schedule post-match MMR check.
            let inferred_winner = {
                let cfg = config.lock().unwrap_or_else(|e| e.into_inner());
                infer_early_leave_winner_team(
                    cfg.active_is_online,
                    cfg.active_is_replay,
                    cfg.active_playlist_id,
                    cfg.active_match_started,
                    cfg.active_my_team_num,
                    cfg.active_scores,
                )
            };
            if let Some(winner_team) = inferred_winner {
                try_record_stats_match_outcome(app, config, session, Some(winner_team), None);
            }

            stats_in_match.store(false, Ordering::SeqCst);
            let idle = empty_idle_snapshot("Match ended — ready for next match.");
            {
                let mut cfg = config.lock().unwrap_or_else(|e| e.into_inner());
                cfg.lookup_generation = cfg.lookup_generation.wrapping_add(1);
                cfg.stats_status.in_match = false;
                cfg.stats_status.last_event = Some("MatchDestroyed".into());
                cfg.active_match_guid = None;
                cfg.active_match_started = false;
                cfg.last_lobby_sig.clear();
                cfg.current_players.clear();
                cfg.active_local_pre_match_mmr = None;
                cfg.active_player_stats.clear();
                cfg.last_boost_payload.clear();
                cfg.last_snapshot = Some(idle.clone());
                cfg.active_source = "idle".into();
            }
            let _ = app.emit("rl:boost-update", json!({ "players": {} }));
            let _ = app.emit("rl:scoreboard-update", &idle);
            emit_system_status(app, config);
        }
        StatsEvent::MatchEnded {
            winner_team_num,
            winner_name,
        } => {
            {
                let mut cfg = config.lock().unwrap_or_else(|e| e.into_inner());
                cfg.stats_status.last_event = Some("MatchEnded".into());
            }
            try_record_stats_match_outcome(app, config, session, winner_team_num, winner_name.as_deref());
            emit_system_status(app, config);
        }
        StatsEvent::UpdateState(state) => {
            process_stats_update_state(
                app,
                config,
                session,
                stats_in_match,
                monitor_index,
                mmr_tx,
                state,
            );
        }
    }
}

/// Records a completed online match once (deduplicated strictly by MatchGuid) from either
/// `UpdateState { bHasWinner: true, Winner }` or `MatchEnded`, capturing the full final
/// scoreboard and scheduling a post-match PsyNet MMR refresh for exact +/- MMR delta.
fn try_record_stats_match_outcome(
    app: &AppHandle,
    config: &Arc<Mutex<WatcherConfig>>,
    session: &Arc<Mutex<SessionState>>,
    winner_team_num: Option<u8>,
    winner_name: Option<&str>,
) {
    let (
        is_online,
        is_replay,
        pl_id,
        pl_key,
        guid,
        my_team,
        my_team_name,
        opp_team_name,
        scores,
        arena,
        overtime,
        match_players,
        local_pid,
        local_name,
        pre_mmr,
        lookup_opts,
    ) = {
        let cfg = config.lock().unwrap_or_else(|e| e.into_inner());
        (
            cfg.active_is_online,
            cfg.active_is_replay,
            cfg.active_playlist_id,
            cfg.last_playlist.unwrap_or(PlaylistKey::Unknown),
            cfg.active_match_guid.clone(),
            cfg.active_my_team_num,
            cfg.active_my_team_name.clone(),
            cfg.active_opp_team_name.clone(),
            cfg.active_scores,
            cfg.active_arena.clone(),
            cfg.active_overtime,
            cfg.active_player_stats.clone(),
            cfg.local_log.local_primary_id.clone(),
            cfg.local_log.local_player_name.clone(),
            cfg.active_local_pre_match_mmr,
            LookupOptions {
                mmr_api_base: cfg.mmr_api_base.clone(),
                rapidapi_key: cfg.rapidapi_key.clone(),
            },
        )
    };

    if !is_online || is_replay || !is_recordable_online_playlist(pl_id) {
        return;
    }

    let won = if let Some(w) = winner_team_num {
        Some(w == my_team)
    } else if let Some(wn) = winner_name.map(str::trim).filter(|s| !s.is_empty()) {
        if !my_team_name.is_empty() && wn.eq_ignore_ascii_case(&my_team_name) {
            Some(true)
        } else if !opp_team_name.is_empty() && wn.eq_ignore_ascii_case(&opp_team_name) {
            Some(false)
        } else if scores.0 != scores.1 {
            Some(scores.0 > scores.1)
        } else {
            None
        }
    } else if scores.0 != scores.1 {
        Some(scores.0 > scores.1)
    } else {
        None
    };

    let Some(did_win) = won else {
        return;
    };

    let recorded = {
        let mut sess = session.lock().unwrap_or_else(|e| e.into_inner());
        let ok = record_match_result_detailed(
            &mut sess,
            pl_key,
            did_win,
            guid.as_deref(),
            Some(scores.0),
            Some(scores.1),
            Some(&arena),
            overtime,
            match_players,
            true,
        );
        if ok {
            append_diag_log(
                "info",
                "session",
                &format!(
                    "Recorded {} {} ({}-{})",
                    pl_key.label(),
                    if did_win { "WIN" } else { "LOSS" },
                    scores.0,
                    scores.1
                ),
                Some(&json!({ "matchGuid": guid, "winner": winner_name })),
            );
            let _ = app.emit("rl:session-update", sess.clone());
        }
        ok
    };

    // Fetch updated live PsyNet MMR with extended retries (up to ~34s) to capture exact +/- MMR delta
    if recorded {
        if let Some(pid) = local_pid {
            let app_m = app.clone();
            let sess_m = session.clone();
            let guid_m = guid.clone();
            let name_m = local_name.unwrap_or_else(|| pid.clone());
            std::thread::Builder::new()
                .name("rl-postmatch-mmr".into())
                .spawn(move || {
                    reconcile_post_match_mmr(
                        &sess_m,
                        pl_key,
                        guid_m.as_deref(),
                        pre_mmr,
                        &POST_MATCH_MMR_RETRY_DELAYS_MS,
                        |_attempt| {
                            let rec = lookup_player_mmr_with_id(
                                &name_m,
                                Some(&pid),
                                None,
                                &lookup_opts,
                                true,
                            );
                            if rec.status != "ok" {
                                return None;
                            }
                            rec.playlists
                                .iter()
                                .find(|p| p.key == pl_key)
                                .map(|p| p.rating)
                        },
                        |updated| {
                            let _ = app_m.emit("rl:session-update", updated);
                        },
                    );
                })
                .ok();
        }
    }
}

fn process_stats_update_state(
    app: &AppHandle,
    config: &Arc<Mutex<WatcherConfig>>,
    session: &Arc<Mutex<SessionState>>,
    stats_in_match: &Arc<AtomicBool>,
    monitor_index: &Arc<AtomicI32>,
    mmr_tx: &mpsc::Sender<MmrLookupJob>,
    state: LiveMatchState,
) {
    // Ignore practice/training/offline/workshop completely
    if is_ignored_practice_playlist(state.playlist_id) {
        stats_in_match.store(false, Ordering::SeqCst);
        return;
    }

    stats_in_match.store(true, Ordering::SeqCst);

    // Filter out AI bots (identities are deduplicated in memory on lobby changes below)
    let humans: Vec<_> = state.players.iter().filter(|p| !p.is_bot).collect();

    // Determine which TeamNum is the local player's team (left wing)
    let my_team_num = {
        let cfg = config.lock().unwrap_or_else(|e| e.into_inner());
        humans
            .iter()
            .find(|p| cfg.local_log.matches_local_player(&p.primary_id, &p.name))
            .map(|p| p.team_num)
            .or_else(|| {
                state.target_shortcut.and_then(|sc| {
                    humans
                        .iter()
                        .find(|p| p.shortcut == sc)
                        .map(|p| p.team_num)
                })
            })
            .unwrap_or(0)
    };
    let opp_team_num = if my_team_num == 0 { 1 } else { 0 };

    let my_team_raw = state
        .teams
        .iter()
        .find(|t| t.team_num == my_team_num)
        .unwrap_or(&state.teams[0]);
    let opp_team_raw = state
        .teams
        .iter()
        .find(|t| t.team_num == opp_team_num)
        .unwrap_or(&state.teams[1]);

    let left_theme = TeamTheme {
        name: my_team_raw.name.clone(),
        primary_color: my_team_raw
            .color_primary
            .clone()
            .unwrap_or_else(|| if my_team_num == 0 { "#29C5FF".into() } else { "#FF7A1A".into() }),
        secondary_color: my_team_raw.color_secondary.clone(),
        score: Some(my_team_raw.score),
    };
    let right_theme = TeamTheme {
        name: opp_team_raw.name.clone(),
        primary_color: opp_team_raw
            .color_primary
            .clone()
            .unwrap_or_else(|| if opp_team_num == 0 { "#29C5FF".into() } else { "#FF7A1A".into() }),
        secondary_color: opp_team_raw.color_secondary.clone(),
        score: Some(opp_team_raw.score),
    };

    // Build stable lobby signature from MatchGuid + sorted human PrimaryIds + TeamNums
    let mut sig_parts: Vec<String> = humans
        .iter()
        .map(|p| format!("{}:{}", p.team_num, p.primary_id.to_ascii_lowercase()))
        .collect();
    sig_parts.sort();
    let guid_key = if state.match_guid.is_empty() {
        format!("local-{}", state.playlist_id)
    } else {
        state.match_guid.clone()
    };
    let lobby_sig = format!("stats|{}|{}|{}", guid_key, state.playlist_id, sig_parts.join(","));

    let (
        need_lookup,
        opts,
        existing_by_pid,
        prev_match_changed,
        boost_emit_later,
        lookup_gen,
        need_local_pre_match_refresh,
        local_log_snapshot,
    ) = {
        let mut cfg = config.lock().unwrap_or_else(|e| e.into_inner());
        let match_changed = cfg.active_match_guid.as_deref() != Some(guid_key.as_str());
        if match_changed {
            cfg.lookup_generation = cfg.lookup_generation.wrapping_add(1);
            cfg.current_players.clear();
            cfg.active_local_pre_match_mmr = None;
            cfg.active_match_started = false;
            cfg.active_player_stats.clear();
            cfg.last_boost_payload.clear();
            cfg.active_match_guid = Some(guid_key.clone());
        }

        // Auto-calibrate HUD scale ONCE when first installed/uncalibrated so a weird arena or
        // loading screen can NEVER overwrite a good calibration on game #5. Users can press F9
        // anytime (or click Auto-Detect in Settings) to realign on demand.
        let should_calibrate_hud = !cfg.hud_scale_auto_done
            && state.time_seconds > 0
            && !state.is_replay
            && cfg.hud_scale_calibrated_guid.as_deref() != Some(guid_key.as_str());
        if should_calibrate_hud {
            cfg.hud_scale_calibrated_guid = Some(guid_key.clone());
            let app_c = app.clone();
            let cfg_c = config.clone();
            let mon_idx = monitor_index.load(Ordering::Relaxed);
            std::thread::Builder::new()
                .name("rl-hud-scale-cal".into())
                .spawn(move || {
                    let mut prev_reading: Option<f32> = None;
                    for attempt in 0..6 {
                        std::thread::sleep(Duration::from_millis(if attempt == 0 { 1800 } else { 1800 }));
                        let mon = resolve_monitor(mon_idx);
                        let strip_h =
                            (((mon.height as f32) * 0.07).round().max(48.0) as i32).min(mon.height);
                        if let Some(rgba) = capture_rect_rgba(mon.x, mon.y, mon.width, strip_h) {
                            if let Some(scale) = detect_rl_hud_scale_strip(
                                &rgba,
                                mon.width as usize,
                                mon.height as usize,
                                strip_h as usize,
                            ) {
                                // Require 2 consecutive matching readings (±3%) so transient goal/kickoff flashes never lock a wrong scale
                                if let Some(prev) = prev_reading {
                                    if (prev - scale).abs() <= 0.03 {
                                        let locked = (((prev + scale) * 0.5) * 100.0).round() / 100.0;
                                        {
                                            let mut c = cfg_c.lock().unwrap_or_else(|e| e.into_inner());
                                            c.detected_hud_scale = Some(locked);
                                            c.hud_scale_auto_done = true;
                                        }
                                        append_diag_log(
                                            "info",
                                            "hud_scale",
                                            &format!("Auto-calibrated RL HUD scale to {}%", (locked * 100.0).round() as i32),
                                            None,
                                        );
                                        let _ = app_c.emit("rl:hud-scale-detected", json!({ "scale": locked }));
                                        emit_system_status(&app_c, &cfg_c);
                                        break;
                                    }
                                }
                                prev_reading = Some(scale);
                            }
                        }
                    }
                })
                .ok();
        }
        cfg.active_my_team_num = my_team_num;
        cfg.active_my_team_name = my_team_raw.name.clone();
        cfg.active_opp_team_name = opp_team_raw.name.clone();
        cfg.active_playlist_id = state.playlist_id;
        cfg.active_is_online = state.is_online;
        cfg.active_is_replay = state.is_replay;
        cfg.active_arena = state.arena.clone();
        cfg.active_overtime = state.is_overtime;
        cfg.active_scores = (my_team_raw.score, opp_team_raw.score);
        if (state.time_seconds > 0 && state.time_seconds < 300)
            || state.is_overtime
            || my_team_raw.score > 0
            || opp_team_raw.score > 0
            || humans
                .iter()
                .any(|p| p.score > 0 || p.touches > 0 || p.goals > 0)
        {
            cfg.active_match_started = true;
        }
        cfg.last_playlist = Some(state.playlist);
        cfg.stats_status.in_match = true;
        cfg.stats_status.last_event = Some("UpdateState".into());
        cfg.active_source = "stats_api".into();

        // Snapshot latest human scoreboard stats for MatchEnded history (preserves score/goals/assists/saves/shots/demos)
        let mut live_stats: Vec<MatchPlayerStats> = Vec::with_capacity(humans.len());
        let mut live_boost: HashMap<String, PlayerBoostTelemetry> = HashMap::new();
        for target_team in [my_team_num, opp_team_num] {
            for p in humans.iter().filter(|p| p.team_num == target_team) {
                let (_tag, clean_name) = split_clan_tag(&p.name);
                let is_local = cfg.local_log.matches_local_player(&p.primary_id, &p.name);
                live_stats.push(MatchPlayerStats {
                    name: clean_name,
                    primary_id: Some(p.primary_id.clone()),
                    platform: p.platform.clone(),
                    team: if target_team == my_team_num {
                        "blue".into()
                    } else {
                        "orange".into()
                    },
                    is_local,
                    score: p.score,
                    goals: p.goals,
                    assists: p.assists,
                    saves: p.saves,
                    shots: p.shots,
                    demos: p.demos,
                    touches: p.touches,
                });
                if let Some(boost) = p.boost {
                    live_boost.insert(
                        p.primary_id.to_ascii_lowercase(),
                        PlayerBoostTelemetry {
                            boost,
                            boosting: p.boosting,
                            demolished: p.demolished,
                        },
                    );
                }
            }
        }
        // Merge live human scoreboard stats into active_player_stats so anyone who leaves/forfeits
        // before MatchEnded/bHasWinner keeps their final recorded line in Match Scoreboard History.
        if !live_stats.is_empty() {
            for incoming in live_stats {
                let inc_key = incoming
                    .primary_id
                    .as_deref()
                    .unwrap_or(&incoming.name)
                    .to_ascii_lowercase();
                if let Some(existing) = cfg.active_player_stats.iter_mut().find(|e| {
                    e.primary_id
                        .as_deref()
                        .unwrap_or(&e.name)
                        .to_ascii_lowercase()
                        == inc_key
                }) {
                    if incoming.score >= existing.score
                        || incoming.goals >= existing.goals
                        || incoming.touches >= existing.touches
                    {
                        *existing = incoming;
                    }
                } else {
                    cfg.active_player_stats.push(incoming);
                }
            }
            cfg.active_player_stats.sort_by(|a, b| {
                let ta = if a.team == "blue" { 0u8 } else { 1u8 };
                let tb = if b.team == "blue" { 0u8 } else { 1u8 };
                ta.cmp(&tb).then_with(|| b.score.cmp(&a.score))
            });
        }

        // Throttled lightweight boost telemetry emit (~14 Hz max, only when values actually change)
        let now = now_ms();
        let boost_to_emit = if live_boost != cfg.last_boost_payload
            && now.saturating_sub(cfg.last_boost_emit_ms) >= 70
        {
            cfg.last_boost_emit_ms = now;
            cfg.last_boost_payload = live_boost.clone();
            Some(live_boost)
        } else {
            None
        };

        // Check if roster, colors, or match changed — skip redundant 30Hz emissions!
        let sig_changed = cfg.last_lobby_sig != lobby_sig;
        let colors_changed = cfg.last_snapshot.as_ref().is_none_or(|s| {
            s.left_team.primary_color != left_theme.primary_color
                || s.right_team.primary_color != right_theme.primary_color
                || s.left_team.score != left_theme.score
                || s.right_team.score != right_theme.score
        });

        if !sig_changed && !colors_changed {
            drop(cfg);
            if let Some(bm) = boost_to_emit {
                let _ = app.emit("rl:boost-update", json!({ "players": bm }));
            }
            if state.has_winner {
                try_record_stats_match_outcome(
                    app,
                    config,
                    session,
                    None,
                    state.winner_name.as_deref(),
                );
            }
            return;
        }

        if !sig_changed && colors_changed {
            if let Some(ref mut snap) = cfg.last_snapshot {
                snap.left_team = left_theme;
                snap.right_team = right_theme;
                snap.scanned_at_ms = now;
                let updated = snap.clone();
                drop(cfg);
                if let Some(bm) = boost_to_emit {
                    let _ = app.emit("rl:boost-update", json!({ "players": bm }));
                }
                let _ = app.emit("rl:scoreboard-update", &updated);
                if state.has_winner {
                    try_record_stats_match_outcome(
                        app,
                        config,
                        session,
                        None,
                        state.winner_name.as_deref(),
                    );
                }
            }
            return;
        }

        let boost_emit_later = boost_to_emit;

        // Deduplicate known player identities in memory only when lobby composition changes
        for p in &humans {
            let (_tag, clean) = split_clan_tag(&p.name);
            remember_identity_deduped(&mut cfg, &clean, &p.primary_id);
            remember_identity_deduped(&mut cfg, &p.name, &p.primary_id);
        }

        cfg.lookup_generation = cfg.lookup_generation.wrapping_add(1);
        let lookup_gen = cfg.lookup_generation;
        let need_local_refresh = cfg.active_local_pre_match_mmr.is_none();
        let local_log_snap = cfg.local_log.clone();

        cfg.last_lobby_sig = lobby_sig.clone();
        let existing: HashMap<String, Option<PlayerMmrRecord>> = cfg
            .current_players
            .iter()
            .filter_map(|p| {
                p.primary_id
                    .as_ref()
                    .map(|pid| (pid.to_ascii_lowercase(), p.mmr.clone()))
            })
            .collect();
        let opts = LookupOptions {
            mmr_api_base: cfg.mmr_api_base.clone(),
            rapidapi_key: cfg.rapidapi_key.clone(),
        };
        (
            true,
            opts,
            existing,
            match_changed,
            boost_emit_later,
            lookup_gen,
            need_local_refresh,
            local_log_snap,
        )
    };

    if let Some(bm) = boost_emit_later {
        let _ = app.emit("rl:boost-update", json!({ "players": bm }));
    }
    if state.has_winner {
        try_record_stats_match_outcome(app, config, session, None, state.winner_name.as_deref());
    }

    if !need_lookup || humans.is_empty() {
        return;
    }

    // Build ordered entries: left team (my_team_num) first, right team second
    let mut entries: Vec<PlayerLiveEntry> = Vec::with_capacity(humans.len());
    for target_team in [my_team_num, opp_team_num] {
        for p in humans.iter().filter(|p| p.team_num == target_team) {
            let (clan_tag, clean_name) = split_clan_tag(&p.name);
            let pid_low = p.primary_id.to_ascii_lowercase();
            let reused = existing_by_pid.get(&pid_low).cloned().flatten();
            entries.push(PlayerLiveEntry {
                raw_name: p.name.clone(),
                lookup_name: clean_name,
                primary_id: Some(p.primary_id.clone()),
                platform: p.platform.clone(),
                clan_tag,
                team: if target_team == my_team_num {
                    "blue".into()
                } else {
                    "orange".into()
                },
                confidence: 1.0,
                mmr: reused,
            });
        }
    }

    let resolved_playlist = if state.playlist != PlaylistKey::Unknown {
        state.playlist
    } else {
        config
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .local_log
            .active_playlist
    };

    let missing_count = entries.iter().filter(|e| e.mmr.is_none()).count();
    let snapshot = ScoreboardSnapshot {
        playlist: playlist_key_to_wire(resolved_playlist),
        playlist_label: resolved_playlist.label().to_string(),
        playlist_source: "stats_api".into(),
        header_text: format!("{} · {}", resolved_playlist.label(), state.arena),
        lobby_signature: lobby_sig,
        match_guid: if state.match_guid.is_empty() {
            None
        } else {
            Some(state.match_guid.clone())
        },
        arena: if state.arena.is_empty() {
            None
        } else {
            Some(state.arena.clone())
        },
        left_team: left_theme,
        right_team: right_theme,
        in_match: true,
        scanned_at_ms: now_ms(),
        players: entries,
        status_note: if missing_count > 0 {
            format!(
                "Live {} ({} players) — fetching {} MMR...",
                resolved_playlist.short_label(),
                humans.len(),
                missing_count
            )
        } else {
            format!("Live {} ready.", resolved_playlist.short_label())
        },
    };

    if prev_match_changed {
        let summary: Vec<String> = snapshot
            .players
            .iter()
            .map(|p| {
                format!(
                    "{}:{}[{}]",
                    p.team,
                    p.lookup_name,
                    p.primary_id.as_deref().unwrap_or("?")
                )
            })
            .collect();
        append_diag_log(
            "info",
            "stats_api",
            &format!("Live match detected: {} ({})", resolved_playlist.label(), guid_key),
            Some(&json!({ "players": summary })),
        );
    }

    // Emit instant roster + custom club colors right away
    {
        let mut cfg = config.lock().unwrap_or_else(|e| e.into_inner());
        cfg.current_players = snapshot.players.clone();
        cfg.last_snapshot = Some(snapshot.clone());
    }
    let _ = app.emit("rl:scoreboard-update", &snapshot);

    if missing_count == 0 {
        return;
    }

    // Offload missing player MMR lookups to the dedicated background worker so the 30 Hz
    // TCP telemetry thread never blocks on external HTTP calls or disk writes.
    let targets: Vec<MmrLookupTarget> = snapshot
        .players
        .iter()
        .enumerate()
        .filter(|(_, p)| p.mmr.is_none())
        .map(|(i, p)| {
            let is_local = local_log_snapshot
                .matches_local_player(p.primary_id.as_deref().unwrap_or(""), &p.lookup_name);
            MmrLookupTarget {
                index: i,
                lookup_name: p.lookup_name.clone(),
                primary_id: p.primary_id.clone(),
                platform: p.platform.clone(),
                // Bypass 10-minute cache for the local player at match start to capture fresh pre-match MMR
                force_refresh: is_local && need_local_pre_match_refresh,
            }
        })
        .collect();

    let _ = mmr_tx.send(MmrLookupJob {
        generation: lookup_gen,
        lobby_signature: snapshot.lobby_signature,
        expected_match_guid: Some(guid_key),
        resolved_playlist,
        is_ocr: false,
        opts,
        targets,
    });
}

fn emit_and_merge_ocr_scoreboard(
    app: &AppHandle,
    config: &Arc<Mutex<WatcherConfig>>,
    mmr_tx: &mpsc::Sender<MmrLookupJob>,
    parsed: ParsedScoreboard,
    opts: LookupOptions,
    left_hex: Option<String>,
    right_hex: Option<String>,
) {
    let existing_by_name: HashMap<String, Option<PlayerMmrRecord>> = {
        let cfg = config.lock().unwrap_or_else(|e| e.into_inner());
        cfg.current_players
            .iter()
            .map(|p| (p.lookup_name.to_ascii_lowercase(), p.mmr.clone()))
            .collect()
    };

    let initial_players: Vec<PlayerLiveEntry> = parsed
        .players
        .iter()
        .map(|p| {
            let key = p.lookup_name.to_ascii_lowercase();
            let reused_mmr = existing_by_name.get(&key).cloned().flatten();
            let known_pid = crate::mmr::lookup_known_primary_id(&p.lookup_name);
            let plat = known_pid
                .as_deref()
                .and_then(crate::stats_api::parse_platform_from_primary_id);
            PlayerLiveEntry {
                raw_name: p.raw_name.clone(),
                lookup_name: p.lookup_name.clone(),
                primary_id: known_pid,
                platform: plat,
                clan_tag: p.clan_tag.clone(),
                team: match p.team {
                    TeamSide::Blue => "blue".into(),
                    TeamSide::Orange => "orange".into(),
                },
                confidence: p.confidence,
                mmr: reused_mmr,
            }
        })
        .collect();

    let mut left_team = default_left_theme();
    if let Some(hex) = left_hex {
        left_team.primary_color = hex;
    }
    let mut right_team = default_right_theme();
    if let Some(hex) = right_hex {
        right_team.primary_color = hex;
    }

    let snapshot = ScoreboardSnapshot {
        playlist: playlist_key_to_wire(parsed.playlist),
        playlist_label: parsed.playlist_label.clone(),
        playlist_source: parsed.playlist_source.clone(),
        header_text: parsed.header_text.clone(),
        lobby_signature: parsed.lobby_signature.clone(),
        match_guid: None,
        arena: None,
        left_team,
        right_team,
        in_match: true,
        scanned_at_ms: now_ms(),
        players: initial_players,
        status_note: format!(
            "Detected {} ({} players) — fetching missing MMR...",
            parsed.playlist_label,
            parsed.players.len()
        ),
    };

    let (lookup_gen, expected_guid) = {
        let mut cfg = config.lock().unwrap_or_else(|e| e.into_inner());
        cfg.lookup_generation = cfg.lookup_generation.wrapping_add(1);
        cfg.current_players = snapshot.players.clone();
        cfg.last_snapshot = Some(snapshot.clone());
        (cfg.lookup_generation, cfg.active_match_guid.clone())
    };
    let _ = app.emit("rl:scoreboard-update", &snapshot);

    let targets: Vec<MmrLookupTarget> = snapshot
        .players
        .iter()
        .enumerate()
        .filter(|(_, p)| p.mmr.is_none())
        .map(|(i, p)| MmrLookupTarget {
            index: i,
            lookup_name: p.lookup_name.clone(),
            primary_id: p.primary_id.clone(),
            platform: p.platform.clone(),
            force_refresh: false,
        })
        .collect();

    if targets.is_empty() {
        return;
    }

    let _ = mmr_tx.send(MmrLookupJob {
        generation: lookup_gen,
        lobby_signature: snapshot.lobby_signature,
        expected_match_guid: expected_guid,
        resolved_playlist: parsed.playlist,
        is_ocr: true,
        opts,
        targets,
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mmr::PlaylistRating;

    fn sample_mmr_record(name: &str, pid: &str, rating: i32) -> PlayerMmrRecord {
        PlayerMmrRecord {
            lookup_name: name.into(),
            primary_id: Some(pid.into()),
            platform: Some("steam".into()),
            status: "ok".into(),
            error: None,
            provider: Some("psynet_live".into()),
            playlists: vec![PlaylistRating {
                key: PlaylistKey::Ranked2v2,
                name: "Ranked Doubles 2v2".into(),
                rating,
                tier_name: "Champion II".into(),
                division_name: "Division I".into(),
                peak_rating: Some(rating),
                peak_source: Some("observed".into()),
                matches_played: None,
                win_streak: None,
            }],
            fetched_at_sec: 1000,
            from_cache: false,
        }
    }

    fn sample_snapshot(sig: &str, guid: Option<&str>) -> ScoreboardSnapshot {
        ScoreboardSnapshot {
            playlist: "ranked_2v2".into(),
            playlist_label: "Competitive 2v2".into(),
            playlist_source: "stats_api".into(),
            header_text: "Competitive 2v2".into(),
            lobby_signature: sig.into(),
            match_guid: guid.map(str::to_string),
            arena: Some("Mannfield".into()),
            left_team: default_left_theme(),
            right_team: default_right_theme(),
            in_match: true,
            scanned_at_ms: 1000,
            players: vec![PlayerLiveEntry {
                raw_name: "Soulzz".into(),
                lookup_name: "Soulzz".into(),
                primary_id: Some("Steam|76561198025202947|0".into()),
                platform: Some("steam".into()),
                clan_tag: None,
                team: "blue".into(),
                confidence: 1.0,
                mmr: None,
            }],
            status_note: "Fetching...".into(),
        }
    }

    #[test]
    fn discards_stale_background_mmr_results_when_lobby_or_guid_changes() {
        let mut cfg = WatcherConfig::default();
        cfg.local_log.local_primary_id = Some("Steam|76561198025202947|0".into());
        cfg.lookup_generation = 2;
        cfg.last_lobby_sig = "stats|GUID-2|11|0:steam|76561198025202947|0".into();
        cfg.active_match_guid = Some("GUID-2".into());
        cfg.last_snapshot = Some(sample_snapshot(&cfg.last_lobby_sig, Some("GUID-2")));

        // Stale job from GUID-1 / generation 1 must be discarded
        let stale_job = MmrLookupJob {
            generation: 1,
            lobby_signature: "stats|GUID-1|11|0:steam|76561198025202947|0".into(),
            expected_match_guid: Some("GUID-1".into()),
            resolved_playlist: PlaylistKey::Ranked2v2,
            is_ocr: false,
            opts: LookupOptions::default(),
            targets: vec![],
        };
        let rec = sample_mmr_record("Soulzz", "Steam|76561198025202947|0", 1200);
        assert!(apply_mmr_lookup_results(&mut cfg, &stale_job, vec![(0, rec.clone())]).is_none());
        assert_eq!(cfg.active_local_pre_match_mmr, None);

        // Current job for GUID-2 / generation 2 commits cleanly and preserves live score updates
        cfg.last_snapshot.as_mut().unwrap().left_team.score = Some(2);
        let current_job = MmrLookupJob {
            generation: 2,
            lobby_signature: cfg.last_lobby_sig.clone(),
            expected_match_guid: Some("GUID-2".into()),
            resolved_playlist: PlaylistKey::Ranked2v2,
            is_ocr: false,
            opts: LookupOptions::default(),
            targets: vec![],
        };
        let (committed, local_rating) =
            apply_mmr_lookup_results(&mut cfg, &current_job, vec![(0, rec)])
                .expect("current job should commit");
        assert_eq!(local_rating, Some(1200));
        assert_eq!(cfg.active_local_pre_match_mmr, Some(1200));
        assert_eq!(committed.left_team.score, Some(2));
        assert!(committed.players[0].mmr.is_some());
    }

    #[test]
    fn post_match_reconciliation_retries_past_8s_until_psynet_settles() {
        // Verify production schedule covers > 30 seconds
        let total_ms: u64 = POST_MATCH_MMR_RETRY_DELAYS_MS.iter().sum();
        assert!(
            total_ms >= 30_000,
            "Expected retry schedule >= 30s, got {total_ms}ms"
        );

        let session = Arc::new(Mutex::new(SessionState::default()));
        {
            let mut s = session.lock().unwrap();
            assert!(record_match_result_detailed(
                &mut s,
                PlaylistKey::Ranked2v2,
                true,
                Some("GUID-LAG-1"),
                Some(3),
                Some(2),
                Some("DFH"),
                false,
                vec![],
                false,
            ));
        }

        // Simulate PsyNet lagging for 4 attempts (returning stale pre-match MMR 1200),
        // then settling at 1209 on attempt 4 (5th check, corresponding to ~26s).
        let mut attempts_seen = 0usize;
        let mut emissions = 0usize;
        let zero_delays = [0u64; 6];
        let ok = reconcile_post_match_mmr(
            &session,
            PlaylistKey::Ranked2v2,
            Some("GUID-LAG-1"),
            Some(1200),
            &zero_delays,
            |attempt| {
                attempts_seen += 1;
                if attempt < 4 {
                    Some(1200)
                } else {
                    Some(1209)
                }
            },
            |_updated| {
                emissions += 1;
            },
        );

        assert!(ok);
        assert_eq!(attempts_seen, 5);
        assert_eq!(emissions, 1);
        let s = session.lock().unwrap();
        assert_eq!(s.records["ranked_2v2"].mmr_delta, 9);
        assert_eq!(s.recent_matches[0].mmr_delta, Some(9));
    }

    #[test]
    fn infers_early_leave_outcomes_accurately() {
        // Ahead on early leave -> local team wins
        assert_eq!(
            infer_early_leave_winner_team(true, false, 11, true, 0, (3, 1)),
            Some(0)
        );
        assert_eq!(
            infer_early_leave_winner_team(true, false, 11, true, 1, (2, 0)),
            Some(1)
        );
        // Behind on early leave -> opponent team wins
        assert_eq!(
            infer_early_leave_winner_team(true, false, 11, true, 0, (1, 4)),
            Some(1)
        );
        // Tied early leave after kickoff -> counts as loss (opponent wins)
        assert_eq!(
            infer_early_leave_winner_team(true, false, 11, true, 0, (1, 1)),
            Some(1)
        );
        // Cancelled pre-kickoff match -> ignored
        assert_eq!(
            infer_early_leave_winner_team(true, false, 11, false, 0, (0, 0)),
            None
        );
        // Replay / offline / private playlist -> ignored
        assert_eq!(
            infer_early_leave_winner_team(true, true, 11, true, 0, (2, 1)),
            None
        );
        assert_eq!(
            infer_early_leave_winner_team(false, false, 11, true, 0, (2, 1)),
            None
        );
        assert_eq!(
            infer_early_leave_winner_team(true, false, 6, true, 0, (2, 1)),
            None
        );
    }

    #[test]
    fn resolves_local_team_for_ocr_banner_attribution() {
        let mut cfg = WatcherConfig::default();
        cfg.local_log.local_player_name = Some("Space Pilot".into());
        cfg.current_players = vec![
            PlayerLiveEntry {
                raw_name: "BlueMate".into(),
                lookup_name: "BlueMate".into(),
                primary_id: None,
                platform: None,
                clan_tag: None,
                team: "blue".into(),
                confidence: 0.95,
                mmr: None,
            },
            PlayerLiveEntry {
                raw_name: "[KRZY] Space Pilot".into(),
                lookup_name: "Space Pilot".into(),
                primary_id: None,
                platform: None,
                clan_tag: Some("KRZY".into()),
                team: "orange".into(),
                confidence: 0.95,
                mmr: None,
            },
        ];
        assert_eq!(resolve_local_team(&cfg), Some(TeamSide::Orange));
    }
}
