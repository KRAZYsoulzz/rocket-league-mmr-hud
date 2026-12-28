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
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter};

const MMR_WORKER_POOL_SIZE: usize = 6;
const MMR_LOOKUP_QUEUE_CAPACITY: usize = 32;
/// Post-match PsyNet MMR reconciliation retry schedule (cumulative: 3.5s, 8s, 13s, 19s, 26s, 34s).
const POST_MATCH_MMR_RETRY_DELAYS_MS: [u64; 6] = [3500, 4500, 5000, 6000, 7000, 8000];

trait EventEmitter: Clone + Send + Sync + 'static {
    fn emit_event<S: Serialize + Clone>(&self, event: &str, payload: S);
}

impl EventEmitter for AppHandle {
    fn emit_event<S: Serialize + Clone>(&self, event: &str, payload: S) {
        let _ = self.emit(event, payload);
    }
}

struct MmrLookupJob {
    lobby_generation: u64,
    match_guid_key: String,
    in_flight_key: String,
    lookup_name: String,
    primary_id: String,
    platform: Option<String>,
    resolved_playlist: PlaylistKey,
    opts: LookupOptions,
    force_refresh: bool,
}

#[derive(Clone)]
struct MmrLookupDispatcher {
    tx: mpsc::SyncSender<MmrLookupJob>,
    in_flight: Arc<Mutex<HashSet<String>>>,
}

impl MmrLookupDispatcher {
    fn enqueue(&self, job: MmrLookupJob) -> bool {
        let key = job.in_flight_key.clone();
        {
            let mut inflight = self.in_flight.lock().unwrap_or_else(|e| e.into_inner());
            if !inflight.insert(key.clone()) {
                return false;
            }
        }
        if self.tx.try_send(job).is_err() {
            self.in_flight
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&key);
            return false;
        }
        true
    }
}

struct InFlightGuard {
    in_flight: Arc<Mutex<HashSet<String>>>,
    key: String,
}

impl Drop for InFlightGuard {
    fn drop(&mut self) {
        self.in_flight
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.key);
    }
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
    lobby_generation: u64,
    active_my_team_num: u8,
    active_my_team_name: String,
    active_opp_team_name: String,
    active_playlist_id: i64,
    active_is_online: bool,
    active_is_replay: bool,
    active_arena: String,
    active_overtime: bool,
    active_scores: (i32, i32),
    active_local_pre_match_mmr: Option<i32>,
    active_player_stats: Vec<MatchPlayerStats>,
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
            lobby_generation: 0,
            active_my_team_num: 0,
            active_my_team_name: String::new(),
            active_opp_team_name: String::new(),
            active_playlist_id: -1,
            active_is_online: false,
            active_is_replay: false,
            active_arena: String::new(),
            active_overtime: false,
            active_scores: (0, 0),
            active_local_pre_match_mmr: None,
            active_player_stats: Vec::new(),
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
    boost_enabled: Arc<AtomicBool>,
    config: Arc<Mutex<WatcherConfig>>,
    pub session: Arc<Mutex<SessionState>>,
    mmr_tx: Arc<Mutex<Option<mpsc::SyncSender<MmrLookupJob>>>>,
    mmr_in_flight: Arc<Mutex<HashSet<String>>>,
    mmr_workers: Arc<Mutex<Vec<std::thread::JoinHandle<()>>>>,
}

impl Default for WatcherController {
    fn default() -> Self {
        Self {
            running: Arc::new(AtomicBool::new(false)),
            monitor_index: Arc::new(AtomicI32::new(-1)), // -1 = Auto-follow Rocket League monitor
            manual_scan_flag: Arc::new(AtomicBool::new(false)),
            tab_hint_until_ms: Arc::new(AtomicU64::new(0)),
            stats_in_match: Arc::new(AtomicBool::new(false)),
            boost_enabled: Arc::new(AtomicBool::new(true)),
            config: Arc::new(Mutex::new(WatcherConfig::default())),
            session: Arc::new(Mutex::new(load_session())),
            mmr_tx: Arc::new(Mutex::new(None)),
            mmr_in_flight: Arc::new(Mutex::new(HashSet::new())),
            mmr_workers: Arc::new(Mutex::new(Vec::new())),
        }
    }
}

fn compute_boost_emit(
    cfg: &mut WatcherConfig,
    boost_enabled: bool,
    live_boost: HashMap<String, PlayerBoostTelemetry>,
    now: u64,
) -> Option<HashMap<String, PlayerBoostTelemetry>> {
    if !boost_enabled {
        cfg.last_boost_payload.clear();
        cfg.last_boost_emit_ms = 0;
        return None;
    }

    if live_boost != cfg.last_boost_payload && now.saturating_sub(cfg.last_boost_emit_ms) >= 70 {
        cfg.last_boost_emit_ms = now;
        cfg.last_boost_payload = live_boost.clone();
        Some(live_boost)
    } else {
        None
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

    pub fn is_boost_enabled(&self) -> bool {
        self.boost_enabled.load(Ordering::Relaxed)
    }

    /// Updates `boost_enabled` and clears cached boost state on any state transition.
    /// Returns `Some(json!({ "players": {} }))` when transitioning from enabled to disabled
    /// so the caller can emit one clear payload to the WebView.
    pub fn set_boost_enabled(&self, enabled: bool) -> Option<serde_json::Value> {
        let prev = self.boost_enabled.swap(enabled, Ordering::SeqCst);
        if prev != enabled {
            let mut cfg = self.config.lock().unwrap_or_else(|e| e.into_inner());
            cfg.last_boost_payload.clear();
            cfg.last_boost_emit_ms = 0;
        }
        if prev && !enabled {
            Some(json!({ "players": {} }))
        } else {
            None
        }
    }

    pub fn set_boost_enabled_and_emit(&self, app: &AppHandle, enabled: bool) {
        if let Some(clear_payload) = self.set_boost_enabled(enabled) {
            let _ = app.emit("rl:boost-update", clear_payload);
        }
    }

    pub fn next_boost_payload(
        &self,
        live_boost: HashMap<String, PlayerBoostTelemetry>,
        now: u64,
    ) -> Option<HashMap<String, PlayerBoostTelemetry>> {
        let enabled = self.boost_enabled.load(Ordering::Relaxed);
        let mut cfg = self.config.lock().unwrap_or_else(|e| e.into_inner());
        compute_boost_emit(&mut cfg, enabled, live_boost, now)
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
        cfg.last_lobby_sig.clear();
        cfg.current_players.clear();
        cfg.active_match_guid = None;
        cfg.lobby_generation = cfg.lobby_generation.wrapping_add(1);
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

        // Bounded background worker pool for non-blocking live MMR lookups
        let mmr_dispatcher = {
            let (tx, workers) = spawn_mmr_worker_pool(
                app.clone(),
                self.running.clone(),
                self.config.clone(),
                self.session.clone(),
                self.mmr_in_flight.clone(),
            );
            *self.mmr_tx.lock().unwrap_or_else(|e| e.into_inner()) = Some(tx.clone());
            *self.mmr_workers.lock().unwrap_or_else(|e| e.into_inner()) = workers;
            MmrLookupDispatcher {
                tx,
                in_flight: self.mmr_in_flight.clone(),
            }
        };

        // Thread 1: Official Rocket League Stats API TCP stream (zero injection, zero memory reading)
        {
            let running = self.running.clone();
            let config = self.config.clone();
            let session = self.session.clone();
            let stats_in_match = self.stats_in_match.clone();
            let boost_enabled = self.boost_enabled.clone();
            let monitor_index = self.monitor_index.clone();
            let app_stats = app.clone();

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
                            &boost_enabled,
                            &monitor_index,
                            &mmr_dispatcher,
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

            std::thread::Builder::new()
                .name("rl-visual-watcher".into())
                .spawn(move || {
                    let mut last_ocr_at = Instant::now() - Duration::from_secs(10);
                    let mut last_log_sync = Instant::now() - Duration::from_secs(10);
                    let mut last_rl_state: Option<bool> = None;
                    let mut last_attached_mon_id: Option<i64> = None;
                    let mut pending_result_votes: Option<(bool, u8)> = None;
                    let mut last_local_identity: Option<(String, String)> = None;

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
                            apply_launch_log_update(
                                &app,
                                &config,
                                &mut last_local_identity,
                                log_info,
                            );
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

                        let rl_alive = crate::capture::is_rocket_league_running();
                        crate::sync_window_with_rl_state(&app, rl_alive);

                        apply_rl_presence_update(
                            &app,
                            &config,
                            &mut last_rl_state,
                            vis.fortnite_found,
                            rl_active,
                            &mon.label,
                        );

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
                                                    &app, &config, parsed, opts, left_hex,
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
        *self.mmr_tx.lock().unwrap_or_else(|e| e.into_inner()) = None;
        self.mmr_workers.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }
}

fn spawn_mmr_worker_pool<E: EventEmitter>(
    app: E,
    running: Arc<AtomicBool>,
    config: Arc<Mutex<WatcherConfig>>,
    session: Arc<Mutex<SessionState>>,
    in_flight: Arc<Mutex<HashSet<String>>>,
) -> (
    mpsc::SyncSender<MmrLookupJob>,
    Vec<std::thread::JoinHandle<()>>,
) {
    let (tx, rx) = mpsc::sync_channel::<MmrLookupJob>(MMR_LOOKUP_QUEUE_CAPACITY);
    let shared_rx = Arc::new(Mutex::new(rx));
    let mut handles = Vec::with_capacity(MMR_WORKER_POOL_SIZE);

    for idx in 0..MMR_WORKER_POOL_SIZE {
        let rx_w = shared_rx.clone();
        let running_w = running.clone();
        let config_w = config.clone();
        let session_w = session.clone();
        let in_flight_w = in_flight.clone();
        let app_w = app.clone();

        if let Ok(handle) = std::thread::Builder::new()
            .name(format!("rl-mmr-worker-{idx}"))
            .spawn(move || {
                loop {
                    if !running_w.load(Ordering::Relaxed) {
                        break;
                    }
                    let next_job = {
                        let guard = rx_w.lock().unwrap_or_else(|e| e.into_inner());
                        guard.recv()
                    };
                    let Ok(job) = next_job else {
                        break;
                    };
                    let _guard = InFlightGuard {
                        in_flight: in_flight_w.clone(),
                        key: job.in_flight_key.clone(),
                    };
                    if !running_w.load(Ordering::Relaxed) {
                        break;
                    }

                    // Skip HTTP lookup if the match changed or ended while this job waited in queue
                    let still_current = {
                        let cfg = config_w.lock().unwrap_or_else(|e| e.into_inner());
                        cfg.lobby_generation == job.lobby_generation
                            && cfg.active_match_guid.as_deref()
                                == Some(job.match_guid_key.as_str())
                    };
                    if !still_current {
                        continue;
                    }

                    // Run blocking HTTP lookup without holding WatcherConfig or SessionState
                    let rec = lookup_player_mmr_with_id(
                        &job.lookup_name,
                        Some(&job.primary_id),
                        job.platform.as_deref(),
                        &job.opts,
                        job.force_refresh,
                    );

                    if !running_w.load(Ordering::Relaxed) {
                        break;
                    }

                    apply_resolved_player_mmr(&app_w, &config_w, &session_w, &job, rec);
                }
            })
        {
            handles.push(handle);
        }
    }

    (tx, handles)
}

fn apply_resolved_player_mmr<E: EventEmitter>(
    app: &E,
    config: &Arc<Mutex<WatcherConfig>>,
    session: &Arc<Mutex<SessionState>>,
    job: &MmrLookupJob,
    rec: PlayerMmrRecord,
) {
    let (updated_snapshot, local_rating) = {
        let mut cfg = config.lock().unwrap_or_else(|e| e.into_inner());
        if cfg.lobby_generation != job.lobby_generation
            || cfg.active_match_guid.as_deref() != Some(job.match_guid_key.as_str())
        {
            return;
        }

        let mut matched_any = false;
        for slot in cfg.current_players.iter_mut() {
            if slot
                .primary_id
                .as_deref()
                .is_some_and(|pid| pid.eq_ignore_ascii_case(&job.primary_id))
            {
                if slot.platform.is_none() {
                    slot.platform = rec.platform.clone();
                }
                slot.mmr = Some(rec.clone());
                matched_any = true;
            }
        }

        let snapshot_to_emit = if let Some(ref mut snap) = cfg.last_snapshot {
            let mut snap_matched = false;
            for slot in snap.players.iter_mut() {
                if slot
                    .primary_id
                    .as_deref()
                    .is_some_and(|pid| pid.eq_ignore_ascii_case(&job.primary_id))
                {
                    if slot.platform.is_none() {
                        slot.platform = rec.platform.clone();
                    }
                    slot.mmr = Some(rec.clone());
                    snap_matched = true;
                }
            }
            if snap_matched {
                matched_any = true;
                let total = snap.players.len();
                let resolved_count = snap.players.iter().filter(|p| p.mmr.is_some()).count();
                let ok_count = snap
                    .players
                    .iter()
                    .filter(|p| p.mmr.as_ref().is_some_and(|m| m.status == "ok"))
                    .count();
                snap.status_note = if resolved_count < total {
                    format!(
                        "Live MMR loaded for {}/{} players ({} pending)...",
                        ok_count,
                        total,
                        total - resolved_count
                    )
                } else if ok_count == total {
                    format!("Live MMR loaded for all {} players.", ok_count)
                } else {
                    format!("Live MMR loaded for {}/{} players.", ok_count, total)
                };
                snap.scanned_at_ms = now_ms();
                Some(snap.clone())
            } else {
                None
            }
        } else {
            None
        };

        if !matched_any {
            return;
        }

        let is_local = cfg
            .local_log
            .matches_local_player(&job.primary_id, &job.lookup_name);
        let local_rating = if is_local {
            let lr = rec
                .playlists
                .iter()
                .find(|pl| pl.key == job.resolved_playlist)
                .map(|pl| pl.rating);
            if let Some(r) = lr {
                if cfg.active_local_pre_match_mmr.is_none() {
                    cfg.active_local_pre_match_mmr = Some(r);
                }
            }
            lr
        } else {
            None
        };

        (snapshot_to_emit, local_rating)
    };

    if let Some(r) = local_rating {
        let session_to_emit = {
            let mut sess = session.lock().unwrap_or_else(|e| e.into_inner());
            if update_session_playlist_mmr(&mut sess, job.resolved_playlist, r, None, None) {
                Some(sess.clone())
            } else {
                None
            }
        };
        if let Some(sess_snap) = session_to_emit {
            app.emit_event("rl:session-update", sess_snap);
        }
    }

    if let Some(snap) = updated_snapshot {
        app.emit_event("rl:scoreboard-update", snap);
    }
}

fn emit_system_status<E: EventEmitter>(app: &E, config: &Arc<Mutex<WatcherConfig>>) {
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
    app.emit_event("rl:system-status", status);
}

fn handle_stats_event<E: EventEmitter>(
    app: &E,
    config: &Arc<Mutex<WatcherConfig>>,
    session: &Arc<Mutex<SessionState>>,
    stats_in_match: &Arc<AtomicBool>,
    boost_enabled: &Arc<AtomicBool>,
    monitor_index: &Arc<AtomicI32>,
    mmr_dispatcher: &MmrLookupDispatcher,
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
            }
            stats_in_match.store(true, Ordering::SeqCst);
            emit_system_status(app, config);
        }
        StatsEvent::MatchDestroyed => {
            stats_in_match.store(false, Ordering::SeqCst);
            let idle = empty_idle_snapshot("Match ended — ready for next match.");
            let should_clear_boost = {
                let mut cfg = config.lock().unwrap_or_else(|e| e.into_inner());
                cfg.stats_status.in_match = false;
                cfg.stats_status.last_event = Some("MatchDestroyed".into());
                cfg.active_match_guid = None;
                cfg.lobby_generation = cfg.lobby_generation.wrapping_add(1);
                cfg.last_lobby_sig.clear();
                cfg.current_players.clear();
                cfg.active_local_pre_match_mmr = None;
                cfg.active_player_stats.clear();
                let had_boost = !cfg.last_boost_payload.is_empty();
                cfg.last_boost_payload.clear();
                cfg.last_boost_emit_ms = 0;
                cfg.last_snapshot = Some(idle.clone());
                cfg.active_source = "idle".into();
                had_boost || boost_enabled.load(Ordering::Relaxed)
            };
            if should_clear_boost {
                app.emit_event("rl:boost-update", json!({ "players": {} }));
            }
            app.emit_event("rl:scoreboard-update", idle);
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
                boost_enabled,
                monitor_index,
                mmr_dispatcher,
                state,
            );
        }
    }
}

/// Records a completed online match once (deduplicated strictly by MatchGuid) from either
/// `UpdateState { bHasWinner: true, Winner }` or `MatchEnded`, capturing the full final
/// scoreboard and scheduling a post-match PsyNet MMR refresh for exact +/- MMR delta.
fn try_record_stats_match_outcome<E: EventEmitter>(
    app: &E,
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

    let (recorded, session_to_emit) = {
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
        let snap = if ok {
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
            Some(sess.clone())
        } else {
            None
        };
        (ok, snap)
    };
    if let Some(sess_snap) = session_to_emit {
        app.emit_event("rl:session-update", sess_snap);
    }

    // Fetch updated live PsyNet MMR across a 34s retry schedule to capture exact +/- MMR delta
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
                        |snap| {
                            app_m.emit_event("rl:session-update", snap);
                        },
                    );
                })
                .ok();
        }
    }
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

fn remember_local_identity_if_changed(
    last_identity: &mut Option<(String, String)>,
    name: Option<&str>,
    primary_id: Option<&str>,
) -> bool {
    if let (Some(name), Some(pid)) = (name, primary_id) {
        let changed = match last_identity {
            Some((prev_name, prev_pid)) => prev_name != name || prev_pid != pid,
            None => true,
        };
        if changed {
            remember_player_identity(name, pid);
            *last_identity = Some((name.to_string(), pid.to_string()));
            return true;
        }
    }
    false
}

fn apply_launch_log_update<E: EventEmitter>(
    app: &E,
    config: &Arc<Mutex<WatcherConfig>>,
    last_local_identity: &mut Option<(String, String)>,
    log_info: LocalLogInfo,
) -> bool {
    remember_local_identity_if_changed(
        last_local_identity,
        log_info.local_player_name.as_deref(),
        log_info.local_primary_id.as_deref(),
    );
    let identity_changed = {
        let mut cfg = config.lock().unwrap_or_else(|e| e.into_inner());
        let changed = cfg.local_log.local_player_name != log_info.local_player_name
            || cfg.local_log.local_primary_id != log_info.local_primary_id;
        cfg.local_log = log_info;
        changed
    };
    if identity_changed {
        emit_system_status(app, config);
    }
    identity_changed
}

fn apply_rl_presence_update<E: EventEmitter>(
    app: &E,
    config: &Arc<Mutex<WatcherConfig>>,
    last_rl_state: &mut Option<bool>,
    rl_running: bool,
    rl_active: bool,
    monitor_label: &str,
) -> bool {
    let presence_changed = {
        let mut cfg = config.lock().unwrap_or_else(|e| e.into_inner());
        let changed = cfg.rl_running != rl_running || cfg.rl_monitor_label != monitor_label;
        cfg.rl_running = rl_running;
        cfg.rl_monitor_label = monitor_label.to_string();
        changed
    };
    let fg_changed = *last_rl_state != Some(rl_active);
    if fg_changed {
        *last_rl_state = Some(rl_active);
        app.emit_event(
            "rl:game-status",
            json!({
                "present": rl_running,
                "foreground": rl_active,
                "monitorLabel": monitor_label,
            }),
        );
    }
    if fg_changed || presence_changed {
        emit_system_status(app, config);
        true
    } else {
        false
    }
}

fn process_stats_update_state<E: EventEmitter>(
    app: &E,
    config: &Arc<Mutex<WatcherConfig>>,
    session: &Arc<Mutex<SessionState>>,
    stats_in_match: &Arc<AtomicBool>,
    boost_enabled: &Arc<AtomicBool>,
    monitor_index: &Arc<AtomicI32>,
    mmr_dispatcher: &MmrLookupDispatcher,
    state: LiveMatchState,
) {
    // Ignore practice/training/offline/workshop completely
    if is_ignored_practice_playlist(state.playlist_id) {
        stats_in_match.store(false, Ordering::SeqCst);
        return;
    }

    stats_in_match.store(true, Ordering::SeqCst);

    // Filter out AI bots (identities are recorded only when lobby_sig or active_match_guid changes)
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
        lobby_generation,
        boost_emit_later,
        need_local_pre_match_refresh,
        local_log_snapshot,
    ) = {
        let mut cfg = config.lock().unwrap_or_else(|e| e.into_inner());
        let match_changed = cfg.active_match_guid.as_deref() != Some(guid_key.as_str());
        if match_changed {
            cfg.current_players.clear();
            cfg.active_local_pre_match_mmr = None;
            cfg.active_player_stats.clear();
            cfg.last_boost_payload.clear();
            cfg.active_match_guid = Some(guid_key.clone());
            cfg.lobby_generation = cfg.lobby_generation.wrapping_add(1);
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
                                        app_c.emit_event("rl:hud-scale-detected", json!({ "scale": locked }));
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
        cfg.last_playlist = Some(state.playlist);
        cfg.stats_status.in_match = true;
        cfg.stats_status.last_event = Some("UpdateState".into());
        cfg.active_source = "stats_api".into();

        // Snapshot latest human scoreboard stats for MatchEnded history (preserves score/goals/assists/saves/shots/demos)
        let emit_boost_active = boost_enabled.load(Ordering::Relaxed);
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
                if emit_boost_active {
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

        // Throttled lightweight boost telemetry emit (~14 Hz max, only when enabled and values actually change)
        let now = now_ms();
        let boost_to_emit = compute_boost_emit(&mut cfg, emit_boost_active, live_boost, now);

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
                app.emit_event("rl:boost-update", json!({ "players": bm }));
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
                    app.emit_event("rl:boost-update", json!({ "players": bm }));
                }
                app.emit_event("rl:scoreboard-update", updated);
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
        let gen = cfg.lobby_generation;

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
        let need_local_pre_match_refresh = cfg.active_local_pre_match_mmr.is_none();
        let local_log_snapshot = cfg.local_log.clone();
        (
            true,
            opts,
            existing,
            match_changed,
            gen,
            boost_emit_later,
            need_local_pre_match_refresh,
            local_log_snapshot,
        )
    };

    // Lobby signature or match GUID changed: record verified human identities once per lobby change
    for p in &humans {
        let (_tag, clean) = split_clan_tag(&p.name);
        remember_player_identity(&clean, &p.primary_id);
        if clean != p.name {
            remember_player_identity(&p.name, &p.primary_id);
        }
    }

    if let Some(bm) = boost_emit_later {
        app.emit_event("rl:boost-update", json!({ "players": bm }));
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
    let mut snapshot = ScoreboardSnapshot {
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

    // Emit instant roster + custom club colors right away and merge any MMR that
    // finished resolving while this snapshot was being constructed.
    {
        let mut cfg = config.lock().unwrap_or_else(|e| e.into_inner());
        if cfg.lobby_generation != lobby_generation
            || cfg.active_match_guid.as_deref() != Some(guid_key.as_str())
        {
            return;
        }
        for slot in snapshot.players.iter_mut() {
            if slot.mmr.is_none() {
                if let Some(ref pid) = slot.primary_id {
                    if let Some(prev) = cfg.current_players.iter().find(|p| {
                        p.primary_id
                            .as_deref()
                            .is_some_and(|existing_pid| existing_pid.eq_ignore_ascii_case(pid))
                    }) {
                        if let Some(ref rec) = prev.mmr {
                            if slot.platform.is_none() {
                                slot.platform = prev.platform.clone().or_else(|| rec.platform.clone());
                            }
                            slot.mmr = Some(rec.clone());
                        }
                    }
                }
            }
        }
        let updated_missing = snapshot.players.iter().filter(|e| e.mmr.is_none()).count();
        snapshot.status_note = if updated_missing > 0 {
            format!(
                "Live {} ({} players) — fetching {} MMR...",
                resolved_playlist.short_label(),
                humans.len(),
                updated_missing
            )
        } else {
            format!("Live {} ready.", resolved_playlist.short_label())
        };
        cfg.current_players = snapshot.players.clone();
        cfg.last_snapshot = Some(snapshot.clone());
    }
    app.emit_event("rl:scoreboard-update", snapshot.clone());

    // Enqueue ONLY unresolved players onto the bounded background worker pool and return immediately.
    for player in snapshot.players.into_iter().filter(|p| p.mmr.is_none()) {
        let Some(pid) = player.primary_id else {
            continue;
        };
        let is_local = local_log_snapshot.matches_local_player(&pid, &player.lookup_name)
            || local_log_snapshot.matches_local_player(&pid, &player.raw_name);
        let in_flight_key = format!("{}:{}", lobby_generation, pid.to_ascii_lowercase());
        let job = MmrLookupJob {
            lobby_generation,
            match_guid_key: guid_key.clone(),
            in_flight_key,
            lookup_name: player.lookup_name,
            primary_id: pid,
            platform: player.platform,
            resolved_playlist,
            opts: opts.clone(),
            // Bypass 10-minute cache for the local player at match start to capture fresh pre-match MMR
            force_refresh: is_local && need_local_pre_match_refresh,
        };
        mmr_dispatcher.enqueue(job);
    }
}

fn emit_and_merge_ocr_scoreboard(
    app: &AppHandle,
    config: &Arc<Mutex<WatcherConfig>>,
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

    let mut snapshot = ScoreboardSnapshot {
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
    let _ = app.emit("rl:scoreboard-update", &snapshot);

    let to_fetch: Vec<(usize, String, Option<String>, Option<String>)> = snapshot
        .players
        .iter()
        .enumerate()
        .filter(|(_, p)| p.mmr.is_none())
        .map(|(i, p)| {
            (
                i,
                p.lookup_name.clone(),
                p.primary_id.clone(),
                p.platform.clone(),
            )
        })
        .collect();

    let results: Vec<(usize, PlayerMmrRecord)> = std::thread::scope(|s| {
        let handles: Vec<_> = to_fetch
            .into_iter()
            .map(|(idx, name, pid, plat)| {
                let opts_ref = &opts;
                s.spawn(move || {
                    let rec = lookup_player_mmr_with_id(
                        &name,
                        pid.as_deref(),
                        plat.as_deref(),
                        opts_ref,
                        false,
                    );
                    (idx, rec)
                })
            })
            .collect();
        handles
            .into_iter()
            .filter_map(|h| h.join().ok())
            .collect()
    });

    for (idx, rec) in results {
        if let Some(slot) = snapshot.players.get_mut(idx) {
            if slot.platform.is_none() {
                slot.platform = rec.platform.clone();
            }
            if slot.primary_id.is_none() {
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
    } else {
        format!("Loaded {}/{} players (enable Stats API for instant 100% IDs).", ok_count, snapshot.players.len())
    };
    snapshot.scanned_at_ms = now_ms();

    {
        let mut cfg = config.lock().unwrap_or_else(|e| e.into_inner());
        cfg.current_players = snapshot.players.clone();
        cfg.last_snapshot = Some(snapshot.clone());
    }
    let _ = app.emit("rl:scoreboard-update", &snapshot);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stats_api::{StatsPlayerInfo, StatsTeamInfo};
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::atomic::AtomicUsize;

    #[derive(Clone, Default)]
    struct TestEmitter {
        events: Arc<Mutex<Vec<(String, serde_json::Value)>>>,
    }

    impl TestEmitter {
        fn snapshot(&self) -> Vec<(String, serde_json::Value)> {
            self.events
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone()
        }
    }

    impl EventEmitter for TestEmitter {
        fn emit_event<S: Serialize + Clone>(&self, event: &str, payload: S) {
            if let Ok(val) = serde_json::to_value(&payload) {
                self.events
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .push((event.to_string(), val));
            }
        }
    }

    fn unique_pid(tag: u64) -> String {
        static SEQ: AtomicU64 = AtomicU64::new(1);
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0);
        let id = 76561198000000000u64 + ((ts ^ (tag << 20) ^ n) % 999_999_999);
        format!("Steam|{id}|0")
    }

    struct MockMmrServer {
        base_url: String,
        request_count: Arc<AtomicUsize>,
        stop: Arc<AtomicBool>,
    }

    impl Drop for MockMmrServer {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::SeqCst);
        }
    }

    fn start_mock_mmr_server(
        delay: Duration,
        local_pid_for_1420: Option<String>,
    ) -> MockMmrServer {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock MMR server");
        let addr = listener.local_addr().expect("mock local_addr");
        listener
            .set_nonblocking(true)
            .expect("set_nonblocking mock server");
        let request_count = Arc::new(AtomicUsize::new(0));
        let stop = Arc::new(AtomicBool::new(false));

        let req_count_t = request_count.clone();
        let stop_t = stop.clone();
        std::thread::spawn(move || {
            while !stop_t.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let req_count_c = req_count_t.clone();
                        let local_pid_c = local_pid_for_1420.clone();
                        std::thread::spawn(move || {
                            let _ = stream.set_nonblocking(false);
                            let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                            let mut buf = [0u8; 2048];
                            let n = stream.read(&mut buf).unwrap_or(0);
                            let req = String::from_utf8_lossy(&buf[..n]);
                            req_count_c.fetch_add(1, Ordering::SeqCst);

                            if !delay.is_zero() {
                                std::thread::sleep(delay);
                            }

                            let is_local = local_pid_c.as_deref().is_some_and(|pid| {
                                let encoded = pid.replace('|', "%7C");
                                req.contains(pid) || req.contains(&encoded)
                            });
                            let mmr = if is_local { 1420 } else { 1380 };
                            let body = format!(
                                r#"{{"playlists":[{{"id":11,"mmr":{mmr},"tier":18,"division":2}}]}}"#
                            );
                            let resp = format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                                body.len(),
                                body
                            );
                            let _ = stream.write_all(resp.as_bytes());
                            let _ = stream.flush();
                        });
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });

        MockMmrServer {
            base_url: format!("http://{addr}"),
            request_count,
            stop,
        }
    }

    fn make_player(name: &str, pid: &str, team_num: u8, boost: u8) -> StatsPlayerInfo {
        StatsPlayerInfo {
            name: name.into(),
            primary_id: pid.into(),
            platform: Some("steam".into()),
            team_num,
            shortcut: team_num,
            score: 100,
            goals: 0,
            assists: 0,
            saves: 0,
            shots: 1,
            demos: 0,
            touches: 5,
            boost: Some(boost),
            boosting: boost > 50,
            demolished: false,
            is_bot: false,
        }
    }

    fn make_match_state(
        guid: &str,
        players: Vec<StatsPlayerInfo>,
        scores: (i32, i32),
        left_color: Option<&str>,
    ) -> LiveMatchState {
        LiveMatchState {
            match_guid: guid.into(),
            playlist_id: 11,
            playlist: PlaylistKey::Ranked2v2,
            arena: "DFH Stadium".into(),
            is_online: true,
            is_replay: false,
            is_overtime: false,
            has_winner: false,
            winner_name: None,
            time_seconds: 295,
            teams: [
                StatsTeamInfo {
                    team_num: 0,
                    name: "BLUE".into(),
                    score: scores.0,
                    color_primary: left_color.map(str::to_string),
                    color_secondary: None,
                },
                StatsTeamInfo {
                    team_num: 1,
                    name: "ORANGE".into(),
                    score: scores.1,
                    color_primary: None,
                    color_secondary: None,
                },
            ],
            players,
            target_shortcut: Some(0),
        }
    }

    fn setup_test_harness(
        base_url: &str,
        local_pid: Option<&str>,
    ) -> (
        TestEmitter,
        Arc<AtomicBool>,
        Arc<Mutex<WatcherConfig>>,
        Arc<Mutex<SessionState>>,
        Arc<AtomicBool>,
        Arc<AtomicBool>,
        Arc<AtomicI32>,
        MmrLookupDispatcher,
        Vec<std::thread::JoinHandle<()>>,
    ) {
        let emitter = TestEmitter::default();
        let running = Arc::new(AtomicBool::new(true));
        let mut cfg = WatcherConfig::default();
        cfg.mmr_api_base = Some(base_url.to_string());
        cfg.rapidapi_key = None;
        cfg.hud_scale_auto_done = true;
        cfg.local_log = LocalLogInfo {
            local_primary_id: local_pid.map(str::to_string),
            local_player_name: local_pid.map(|_| "LocalHero".to_string()),
            ..LocalLogInfo::default()
        };
        let config = Arc::new(Mutex::new(cfg));
        let session = Arc::new(Mutex::new(SessionState::default()));
        let stats_in_match = Arc::new(AtomicBool::new(false));
        let boost_enabled = Arc::new(AtomicBool::new(true));
        let monitor_index = Arc::new(AtomicI32::new(0));
        let in_flight = Arc::new(Mutex::new(HashSet::new()));

        let (tx, workers) = spawn_mmr_worker_pool(
            emitter.clone(),
            running.clone(),
            config.clone(),
            session.clone(),
            in_flight.clone(),
        );
        let dispatcher = MmrLookupDispatcher { tx, in_flight };
        (
            emitter,
            running,
            config,
            session,
            stats_in_match,
            boost_enabled,
            monitor_index,
            dispatcher,
            workers,
        )
    }

    fn shutdown_test_harness(
        running: Arc<AtomicBool>,
        dispatcher: MmrLookupDispatcher,
        workers: Vec<std::thread::JoinHandle<()>>,
    ) {
        running.store(false, Ordering::SeqCst);
        drop(dispatcher);
        for h in workers {
            let _ = h.join();
        }
    }

    #[test]
    fn in_flight_deduplication_skips_duplicate_player_enqueues() {
        let _store_guard = crate::mmr::TEST_STORE_MUTEX
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let server = start_mock_mmr_server(Duration::from_millis(250), None);
        let (emitter, running, config, session, stats_in_match, boost_enabled, monitor_index, dispatcher, workers) =
            setup_test_harness(&server.base_url, None);

        let p1 = unique_pid(101);
        let p2 = unique_pid(102);
        let p3 = unique_pid(103);
        let p4 = unique_pid(104);

        // Initial 2-player lobby
        let s1 = make_match_state(
            "guid-dedup-1",
            vec![
                make_player("Alpha", &p1, 0, 33),
                make_player("Bravo", &p2, 1, 33),
            ],
            (0, 0),
            None,
        );
        process_stats_update_state(
            &emitter,
            &config,
            &session,
            &stats_in_match,
            &boost_enabled,
            &monitor_index,
            &dispatcher,
            s1,
        );

        // Rapid backfill frames while p1 & p2 are still in flight
        std::thread::sleep(Duration::from_millis(20));
        let s2 = make_match_state(
            "guid-dedup-1",
            vec![
                make_player("Alpha", &p1, 0, 44),
                make_player("Bravo", &p2, 1, 44),
                make_player("Charlie", &p3, 0, 33),
            ],
            (0, 0),
            None,
        );
        process_stats_update_state(
            &emitter,
            &config,
            &session,
            &stats_in_match,
            &boost_enabled,
            &monitor_index,
            &dispatcher,
            s2,
        );

        std::thread::sleep(Duration::from_millis(20));
        let s3 = make_match_state(
            "guid-dedup-1",
            vec![
                make_player("Alpha", &p1, 0, 55),
                make_player("Bravo", &p2, 1, 55),
                make_player("Charlie", &p3, 0, 40),
                make_player("Delta", &p4, 1, 33),
            ],
            (0, 0),
            None,
        );
        process_stats_update_state(
            &emitter,
            &config,
            &session,
            &stats_in_match,
            &boost_enabled,
            &monitor_index,
            &dispatcher,
            s3,
        );

        // Wait for all 4 players to resolve
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            let resolved = {
                let cfg = config.lock().unwrap();
                cfg.last_snapshot
                    .as_ref()
                    .map(|s| s.players.iter().filter(|p| p.mmr.is_some()).count())
                    .unwrap_or(0)
            };
            if resolved == 4 {
                break;
            }
            assert!(Instant::now() < deadline, "Timed out waiting for 4 players to resolve");
            std::thread::sleep(Duration::from_millis(20));
        }

        // Allow any stray duplicate request a brief window to arrive if there were a bug
        std::thread::sleep(Duration::from_millis(80));
        assert_eq!(
            server.request_count.load(Ordering::SeqCst),
            4,
            "Each unique player must trigger exactly 1 HTTP request despite rapid roster changes"
        );

        shutdown_test_harness(running, dispatcher, workers);
        crate::mmr::flush_all_stores();
    }

    #[test]
    fn stale_results_after_match_destroyed_are_ignored() {
        let _store_guard = crate::mmr::TEST_STORE_MUTEX
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let p1 = unique_pid(201);
        let p2 = unique_pid(202);
        let server = start_mock_mmr_server(Duration::from_millis(300), Some(p1.clone()));
        let (emitter, running, config, session, stats_in_match, boost_enabled, monitor_index, dispatcher, workers) =
            setup_test_harness(&server.base_url, Some(&p1));

        let s1 = make_match_state(
            "guid-stale-1",
            vec![
                make_player("LocalHero", &p1, 0, 33),
                make_player("Opponent", &p2, 1, 33),
            ],
            (0, 0),
            None,
        );
        handle_stats_event(
            &emitter,
            &config,
            &session,
            &stats_in_match,
            &boost_enabled,
            &monitor_index,
            &dispatcher,
            StatsEvent::UpdateState(s1),
        );

        let gen_during_match = config.lock().unwrap().lobby_generation;
        assert!(gen_during_match >= 1);

        // Destroy the match before the 300ms HTTP lookup finishes
        std::thread::sleep(Duration::from_millis(30));
        handle_stats_event(
            &emitter,
            &config,
            &session,
            &stats_in_match,
            &boost_enabled,
            &monitor_index,
            &dispatcher,
            StatsEvent::MatchDestroyed,
        );

        let gen_after_destroy = config.lock().unwrap().lobby_generation;
        assert_eq!(gen_after_destroy, gen_during_match + 1);
        let events_after_destroy = emitter.snapshot().len();

        // Wait past the 300ms HTTP delay for workers to complete and discard stale results
        std::thread::sleep(Duration::from_millis(500));

        {
            let cfg = config.lock().unwrap();
            let snap = cfg.last_snapshot.as_ref().expect("idle snapshot present");
            assert!(!snap.in_match, "Stale lookup must not overwrite idle snapshot");
            assert!(snap.players.is_empty(), "Idle snapshot must remain empty");
            assert!(cfg.current_players.is_empty(), "current_players must stay empty");
            assert!(
                cfg.active_local_pre_match_mmr.is_none(),
                "Stale local MMR must not populate active_local_pre_match_mmr"
            );
        }

        let events_later = emitter.snapshot();
        let trailing_updates: Vec<_> = events_later[events_after_destroy..]
            .iter()
            .filter(|(name, _)| name == "rl:scoreboard-update" || name == "rl:session-update")
            .collect();
        assert!(
            trailing_updates.is_empty(),
            "No stale scoreboard or session events should be emitted after MatchDestroyed, got: {:?}",
            trailing_updates
        );

        shutdown_test_harness(running, dispatcher, workers);
        crate::mmr::flush_all_stores();
    }

    #[test]
    fn thirty_hz_stream_stays_unblocked_under_two_second_http_delay() {
        let _store_guard = crate::mmr::TEST_STORE_MUTEX
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let p1 = unique_pid(301);
        let p2 = unique_pid(302);
        let p3 = unique_pid(303);
        let p4 = unique_pid(304);
        let server = start_mock_mmr_server(Duration::from_secs(2), Some(p1.clone()));
        let (emitter, running, config, session, stats_in_match, boost_enabled, monitor_index, dispatcher, workers) =
            setup_test_harness(&server.base_url, Some(&p1));

        // Feed 15 frames at 30 Hz (~33ms apart = ~500ms total) while 2-second HTTP lookups are in flight
        let mut max_frame_ms: f64 = 0.0;
        for frame in 0..15u8 {
            let scores = if frame >= 6 { (2, 1) } else { (0, 0) };
            let left_color = if frame >= 6 { Some("#00FFAA") } else { None };
            let boost_val = (frame * 6) % 100;
            let state = make_match_state(
                "guid-30hz-bench",
                vec![
                    make_player("LocalHero", &p1, 0, boost_val),
                    make_player("Teammate", &p2, 0, 50),
                    make_player("OppOne", &p3, 1, 75),
                    make_player("OppTwo", &p4, 1, 100),
                ],
                scores,
                left_color,
            );

            let t0 = Instant::now();
            process_stats_update_state(
                &emitter,
                &config,
                &session,
                &stats_in_match,
                &boost_enabled,
                &monitor_index,
                &dispatcher,
                state,
            );
            let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;
            if elapsed_ms > max_frame_ms {
                max_frame_ms = elapsed_ms;
            }
            assert!(
                elapsed_ms < 5.0,
                "Regression: process_stats_update_state blocked for {:.2} ms on frame {} (must be < 5 ms)",
                elapsed_ms,
                frame
            );

            std::thread::sleep(Duration::from_millis(33));
        }

        // While 2-second HTTP lookups are STILL in flight (~500ms elapsed), verify live telemetry flowed
        let mid_events = emitter.snapshot();
        let boost_count = mid_events
            .iter()
            .filter(|(name, _)| name == "rl:boost-update")
            .count();
        assert!(
            boost_count >= 3,
            "Expected continuous rl:boost-update emissions while MMR HTTP requests are in flight, got {}",
            boost_count
        );
        let saw_score_change_during_flight = mid_events.iter().any(|(name, val)| {
            name == "rl:scoreboard-update"
                && val.pointer("/leftTeam/score").and_then(|v| v.as_i64()) == Some(2)
                && val.pointer("/rightTeam/score").and_then(|v| v.as_i64()) == Some(1)
        });
        assert!(
            saw_score_change_during_flight,
            "Expected score-change rl:scoreboard-update (2-1) while MMR HTTP requests are in flight"
        );

        // Wait for the 2-second delayed HTTP lookups to complete and merge progressively
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let ok_count = {
                let cfg = config.lock().unwrap();
                cfg.last_snapshot
                    .as_ref()
                    .map(|s| {
                        s.players
                            .iter()
                            .filter(|p| p.mmr.as_ref().is_some_and(|m| m.status == "ok"))
                            .count()
                    })
                    .unwrap_or(0)
            };
            if ok_count == 4 {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "Timed out waiting for delayed MMR lookups to resolve"
            );
            std::thread::sleep(Duration::from_millis(50));
        }

        // Verify newer score & team color were preserved across every MMR merge and local MMR updated
        {
            let cfg = config.lock().unwrap();
            let snap = cfg.last_snapshot.as_ref().unwrap();
            assert_eq!(snap.left_team.score, Some(2));
            assert_eq!(snap.right_team.score, Some(1));
            assert_eq!(snap.left_team.primary_color, "#00FFAA");
            assert_eq!(cfg.current_players.len(), 4);
            assert!(cfg.current_players.iter().all(|p| p.mmr.is_some()));
            assert_eq!(cfg.active_local_pre_match_mmr, Some(1420));
        }

        let all_events = emitter.snapshot();
        let saw_session_update = all_events.iter().any(|(name, _)| name == "rl:session-update");
        assert!(
            saw_session_update,
            "Expected rl:session-update when local player MMR resolved"
        );
        let sess = session.lock().unwrap();
        let r2_entry = sess.records.get("ranked_2v2").expect("ranked_2v2 session record");
        assert_eq!(r2_entry.current_mmr, Some(1420));

        shutdown_test_harness(running, dispatcher, workers);
        crate::mmr::flush_all_stores();
    }

    #[test]
    fn worker_pool_stops_cleanly_when_stopped() {
        let server = start_mock_mmr_server(Duration::from_millis(10), None);
        let (_emitter, running, _config, _session, _stats_in_match, _boost_enabled, _monitor_index, dispatcher, workers) =
            setup_test_harness(&server.base_url, None);

        assert_eq!(workers.len(), MMR_WORKER_POOL_SIZE);

        let t0 = Instant::now();
        shutdown_test_harness(running, dispatcher, workers);
        assert!(
            t0.elapsed() < Duration::from_secs(1),
            "Worker pool should exit promptly when running becomes false and sender closes"
        );
    }

    #[test]
    fn process_stats_update_state_30_unchanged_ticks_zero_known_players_locks() {
        let _guard = crate::mmr::TEST_STORE_MUTEX
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        crate::mmr::flush_all_stores();
        crate::mmr::clear_cache();
        crate::mmr::reset_test_counters();

        let server = start_mock_mmr_server(Duration::from_millis(10), None);
        let (emitter, running, config, session, stats_in_match, boost_enabled, monitor_index, dispatcher, workers) =
            setup_test_harness(&server.base_url, None);

        let mut bot = make_player("Bot1", "Bot|0|0", 1, 50);
        bot.is_bot = true;
        let players = vec![
            make_player("[RL] Alpha", "Steam|76561198000010001|0", 0, 50),
            make_player("Bravo", "Steam|76561198000010002|0", 0, 50),
            make_player("Charlie", "Steam|76561198000010003|0", 1, 50),
            make_player("Delta", "Steam|76561198000010004|0", 1, 50),
            bot,
        ];
        let state = make_match_state("MATCH-GUID-001", players.clone(), (0, 0), None);

        // Initial lobby tick should acquire KNOWN_PLAYERS lock to record identities
        process_stats_update_state(
            &emitter,
            &config,
            &session,
            &stats_in_match,
            &boost_enabled,
            &monitor_index,
            &dispatcher,
            state.clone(),
        );
        assert!(
            crate::mmr::known_players_lock_count() > 0,
            "Initial lobby tick should record player identities"
        );

        // Wait for initial 4 background worker lookups to complete before counting unchanged ticks
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            let resolved = {
                let cfg = config.lock().unwrap();
                cfg.last_snapshot
                    .as_ref()
                    .map(|s| s.players.iter().filter(|p| p.mmr.is_some()).count())
                    .unwrap_or(0)
            };
            if resolved == 4 {
                break;
            }
            assert!(Instant::now() < deadline, "Timed out waiting for initial lobby lookups");
            std::thread::sleep(Duration::from_millis(20));
        }

        // Next 30 ticks with unchanged lobby (including score change on tick 15) must perform ZERO KNOWN_PLAYERS locks
        crate::mmr::reset_test_counters();
        for tick in 0..30 {
            let mut tick_state = state.clone();
            if tick >= 15 {
                tick_state.teams[0].score = 1;
            }
            process_stats_update_state(
                &emitter,
                &config,
                &session,
                &stats_in_match,
                &boost_enabled,
                &monitor_index,
                &dispatcher,
                tick_state,
            );
        }
        assert_eq!(
            crate::mmr::known_players_lock_count(),
            0,
            "30 unchanged UpdateState ticks must produce zero KNOWN_PLAYERS lock acquisitions"
        );

        // When lobby changes (new player joins), KNOWN_PLAYERS lock is acquired again
        let mut changed_players = players;
        changed_players.push(make_player(
            "Echo",
            "Steam|76561198000010005|0",
            0,
            50,
        ));
        let changed_state = make_match_state("MATCH-GUID-001", changed_players, (1, 0), None);
        process_stats_update_state(
            &emitter,
            &config,
            &session,
            &stats_in_match,
            &boost_enabled,
            &monitor_index,
            &dispatcher,
            changed_state,
        );
        assert!(
            crate::mmr::known_players_lock_count() > 0,
            "Lobby change should trigger identity recording"
        );

        shutdown_test_harness(running, dispatcher, workers);
        crate::mmr::flush_all_stores();
    }

    #[test]
    fn local_identity_gating_only_locks_when_identity_changes() {
        let _guard = crate::mmr::TEST_STORE_MUTEX
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        crate::mmr::flush_all_stores();
        crate::mmr::reset_test_counters();

        let mut last_identity: Option<(String, String)> = None;
        assert!(remember_local_identity_if_changed(
            &mut last_identity,
            Some("LocalPlayer"),
            Some("Steam|76561198000020001|0"),
        ));
        assert_eq!(crate::mmr::known_players_lock_count(), 1);

        // Repeated 4s sync ticks with unchanged identity must not lock KNOWN_PLAYERS
        for _ in 0..10 {
            assert!(!remember_local_identity_if_changed(
                &mut last_identity,
                Some("LocalPlayer"),
                Some("Steam|76561198000020001|0"),
            ));
        }
        assert_eq!(crate::mmr::known_players_lock_count(), 1);

        // Changed display name triggers update
        assert!(remember_local_identity_if_changed(
            &mut last_identity,
            Some("LocalPlayerRenamed"),
            Some("Steam|76561198000020001|0"),
        ));
        assert_eq!(crate::mmr::known_players_lock_count(), 2);

        crate::mmr::flush_all_stores();
    }

    #[test]
    fn visual_watcher_emits_system_status_on_identity_and_presence_changes() {
        let _guard = crate::mmr::TEST_STORE_MUTEX
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        crate::mmr::flush_all_stores();

        let emitter = TestEmitter::default();
        let config = Arc::new(Mutex::new(WatcherConfig::default()));
        let mut last_local_identity: Option<(String, String)> = None;
        let mut last_rl_state: Option<bool> = None;

        // 1. Launch.log discovers local identity in standby before any match starts
        let mut log_info = LocalLogInfo::default();
        log_info.local_player_name = Some("Gage".into());
        log_info.local_primary_id = Some("Steam|76561198000030001|0".into());
        assert!(apply_launch_log_update(
            &emitter,
            &config,
            &mut last_local_identity,
            log_info.clone(),
        ));
        let events = emitter.snapshot();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].0, "rl:system-status");
        assert_eq!(events[0].1["localPlayerName"], "Gage");
        assert_eq!(events[0].1["localPrimaryId"], "Steam|76561198000030001|0");

        // Unchanged Launch.log poll emits zero redundant events
        assert!(!apply_launch_log_update(
            &emitter,
            &config,
            &mut last_local_identity,
            log_info,
        ));
        assert_eq!(emitter.snapshot().len(), 1);

        // 2. Initial presence tick (RL not running, background) emits game-status + system-status
        assert!(apply_rl_presence_update(
            &emitter,
            &config,
            &mut last_rl_state,
            false,
            false,
            "Monitor 1",
        ));
        assert_eq!(
            emitter
                .snapshot()
                .iter()
                .filter(|(ev, _)| ev == "rl:system-status")
                .count(),
            2
        );

        // 3. RL launches minimized/backgrounded (rl_running false -> true, rl_active stays false!)
        // Must STILL emit rl:system-status so standby/menu UI updates without 3s polling
        assert!(apply_rl_presence_update(
            &emitter,
            &config,
            &mut last_rl_state,
            true,
            false,
            "Monitor 1",
        ));
        let sys_events: Vec<_> = emitter
            .snapshot()
            .into_iter()
            .filter(|(ev, _)| ev == "rl:system-status")
            .collect();
        assert_eq!(sys_events.len(), 3);
        assert_eq!(sys_events.last().unwrap().1["rlRunning"], true);

        // 4. RL moves to Monitor 2 while still backgrounded -> emits rl:system-status
        assert!(apply_rl_presence_update(
            &emitter,
            &config,
            &mut last_rl_state,
            true,
            false,
            "Monitor 2",
        ));
        let sys_events: Vec<_> = emitter
            .snapshot()
            .into_iter()
            .filter(|(ev, _)| ev == "rl:system-status")
            .collect();
        assert_eq!(sys_events.len(), 4);
        assert_eq!(sys_events.last().unwrap().1["rlMonitorLabel"], "Monitor 2");

        // 5. Unchanged presence tick emits zero redundant events
        assert!(!apply_rl_presence_update(
            &emitter,
            &config,
            &mut last_rl_state,
            true,
            false,
            "Monitor 2",
        ));
        assert_eq!(
            emitter
                .snapshot()
                .iter()
                .filter(|(ev, _)| ev == "rl:system-status")
                .count(),
            4
        );
        crate::mmr::flush_all_stores();
    }

    fn sample_boost(val: u8, boosting: bool) -> HashMap<String, PlayerBoostTelemetry> {
        let mut map = HashMap::new();
        map.insert(
            "steam|76561198025202947|0".to_string(),
            PlayerBoostTelemetry {
                boost: val,
                boosting,
                demolished: false,
            },
        );
        map
    }

    #[test]
    fn boost_gating_suppresses_when_disabled_and_clears_on_transition() {
        let controller = WatcherController::default();
        assert!(controller.is_boost_enabled());

        // Enabled: emits on first tick, enforces 70ms throttle, skips identical values
        let emitted = controller.next_boost_payload(sample_boost(80, true), 1_000);
        assert!(emitted.is_some());

        // Within 70ms throttle -> suppressed
        let throttled = controller.next_boost_payload(sample_boost(75, true), 1_050);
        assert!(throttled.is_none());

        // After 70ms but identical values -> suppressed
        let unchanged = controller.next_boost_payload(sample_boost(80, true), 1_100);
        assert!(unchanged.is_none());

        // After 70ms with changed value -> emitted
        let changed = controller.next_boost_payload(sample_boost(65, false), 1_100);
        assert!(changed.is_some());

        // Transition true -> false emits one empty clear payload
        let clear = controller.set_boost_enabled(false);
        assert_eq!(clear, Some(json!({ "players": {} })));
        assert!(!controller.is_boost_enabled());

        // Redundant false -> false does not emit another clear payload
        assert_eq!(controller.set_boost_enabled(false), None);

        // While disabled, all boost ticks are suppressed (0 emissions)
        assert!(controller.next_boost_payload(sample_boost(50, true), 2_000).is_none());
        assert!(controller.next_boost_payload(sample_boost(25, false), 3_000).is_none());

        // Re-enabling clears cached state and resumes immediate emission on next tick
        assert_eq!(controller.set_boost_enabled(true), None);
        assert!(controller.is_boost_enabled());
        let resumed = controller.next_boost_payload(sample_boost(65, false), 3_010);
        assert!(resumed.is_some());
    }

    #[test]
    fn resolve_local_team_identifies_blue_and_orange_local_player() {
        let mut cfg = WatcherConfig::default();
        cfg.local_log.local_primary_id = Some("Steam|76561198000040001|0".into());
        cfg.local_log.local_player_name = Some("Soulzz".into());
        cfg.current_players = vec![
            PlayerLiveEntry {
                raw_name: "BlueMate".into(),
                lookup_name: "BlueMate".into(),
                primary_id: Some("Steam|76561198000040002|0".into()),
                platform: Some("steam".into()),
                clan_tag: None,
                team: "blue".into(),
                confidence: 1.0,
                mmr: None,
            },
            PlayerLiveEntry {
                raw_name: "[KRZY] Soulzz".into(),
                lookup_name: "Soulzz".into(),
                primary_id: Some("Steam|76561198000040001|0".into()),
                platform: Some("steam".into()),
                clan_tag: Some("KRZY".into()),
                team: "orange".into(),
                confidence: 1.0,
                mmr: None,
            },
        ];
        assert_eq!(resolve_local_team(&cfg), Some(TeamSide::Orange));

        cfg.current_players[1].team = "blue".into();
        assert_eq!(resolve_local_team(&cfg), Some(TeamSide::Blue));

        cfg.current_players.clear();
        assert_eq!(resolve_local_team(&cfg), None);
    }

    #[test]
    fn post_match_reconciliation_retries_past_8s_until_psynet_settles() {
        let total_ms: u64 = POST_MATCH_MMR_RETRY_DELAYS_MS.iter().sum();
        assert!(
            total_ms >= 30_000,
            "Expected retry schedule >= 30s, got {total_ms}ms"
        );
        assert_eq!(total_ms, 34_000);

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
        let sess = session.lock().unwrap();
        let rec = sess.records.get("ranked_2v2").expect("ranked_2v2 record");
        assert_eq!(rec.current_mmr, Some(1209));
        assert_eq!(rec.mmr_delta, 9);
        assert_eq!(sess.recent_matches[0].mmr_delta, Some(9));
    }

    #[test]
    fn local_player_pre_match_lookup_forces_cache_refresh_while_others_use_cache() {
        let _guard = crate::mmr::TEST_STORE_MUTEX
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        crate::mmr::clear_cache();

        let local_pid = unique_pid(401);
        let opp_pid = unique_pid(402);

        // First server returns 1380 for everyone (seed cache for both local and opponent)
        let seed_server = start_mock_mmr_server(Duration::from_millis(5), None);
        let seed_opts = LookupOptions {
            mmr_api_base: Some(seed_server.base_url.clone()),
            rapidapi_key: None,
        };
        let seeded_local = lookup_player_mmr_with_id(
            "LocalHero",
            Some(&local_pid),
            Some("steam"),
            &seed_opts,
            true,
        );
        let seeded_opp = lookup_player_mmr_with_id(
            "OppCached",
            Some(&opp_pid),
            Some("steam"),
            &seed_opts,
            true,
        );
        assert_eq!(seeded_local.playlists[0].rating, 1380);
        assert_eq!(seeded_opp.playlists[0].rating, 1380);

        // Second server returns fresh 1420 for local player, 1380 for opponent
        let live_server = start_mock_mmr_server(Duration::from_millis(10), Some(local_pid.clone()));
        let (emitter, running, config, session, stats_in_match, boost_enabled, monitor_index, dispatcher, workers) =
            setup_test_harness(&live_server.base_url, Some(&local_pid));

        let state = make_match_state(
            "guid-force-refresh-1",
            vec![
                make_player("LocalHero", &local_pid, 0, 33),
                make_player("OppCached", &opp_pid, 1, 33),
            ],
            (0, 0),
            None,
        );
        process_stats_update_state(
            &emitter,
            &config,
            &session,
            &stats_in_match,
            &boost_enabled,
            &monitor_index,
            &dispatcher,
            state,
        );

        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            let resolved = {
                let cfg = config.lock().unwrap();
                cfg.last_snapshot
                    .as_ref()
                    .map(|s| s.players.iter().filter(|p| p.mmr.is_some()).count())
                    .unwrap_or(0)
            };
            if resolved == 2 {
                break;
            }
            assert!(Instant::now() < deadline, "Timed out waiting for match-start lookups");
            std::thread::sleep(Duration::from_millis(20));
        }

        // Local player bypassed stale 1380 cache -> fetched fresh 1420 (1 HTTP hit);
        // Opponent hit warm 1380 cache without making a network request!
        assert_eq!(
            live_server.request_count.load(Ordering::SeqCst),
            1,
            "Only local player should force_refresh against live server; opponent should reuse warm cache"
        );
        let cfg = config.lock().unwrap();
        assert_eq!(cfg.active_local_pre_match_mmr, Some(1420));

        drop(cfg);
        shutdown_test_harness(running, dispatcher, workers);
        crate::mmr::flush_all_stores();
    }
}
