pub mod capture;
pub mod input_hooks;
pub mod log_reader;
pub mod mmr;
pub mod ocr;
pub mod scoreboard;
pub mod session;
pub mod stats_api;
pub mod storage;
pub mod watcher;
pub mod window_mgr;

use capture::{list_monitors, resolve_monitor};
use mmr::{clear_cache, lookup_player_mmr_with_id, LookupOptions, PlayerMmrRecord};
use ocr::{get_status, init_engine, PaddleEngineStatus};
use scoreboard::PlaylistKey;
use serde_json::{json, Value};
use session::{adjust_playlist_record, record_match_result, reset_session, SessionState};
use std::path::PathBuf;
use std::sync::Mutex;
use storage::{append_diag_log, read_json_file, state_file, write_json_atomic};
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, State};
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Shortcut, ShortcutState};
use tauri_plugin_opener::OpenerExt;
use tauri_plugin_updater::UpdaterExt;
use watcher::{ScoreboardSnapshot, SystemTelemetryStatus, WatcherController};
use window_mgr::{
    apply_rounded_corners, set_window_click_through, set_window_non_activating,
    set_window_opacity, set_window_topmost, show_window_no_activate, HudMode, WindowManagerState,
};

pub struct AppState {
    pub win_mgr: Mutex<WindowManagerState>,
    pub watcher: WatcherController,
    pub pending_update: Mutex<Option<(tauri_plugin_updater::Update, Vec<u8>)>>,
}

fn resolve_models_dir(app: &AppHandle) -> PathBuf {
    if let Ok(res_dir) = app.path().resource_dir() {
        let bundled = res_dir.join("resources").join("models");
        if bundled.join("ch_PP-OCRv4_det_infer.onnx").exists() {
            return bundled;
        }
        let flat = res_dir.join("models");
        if flat.join("ch_PP-OCRv4_det_infer.onnx").exists() {
            return flat;
        }
    }
    let dev_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("resources")
        .join("models");
    if dev_path.join("ch_PP-OCRv4_det_infer.onnx").exists() {
        return dev_path;
    }
    PathBuf::from("src-tauri/resources/models")
}

static DASHBOARD_MODE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static DASHBOARD_MONITOR: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-1);
static LAUNCH_WITH_RL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static STANDBY_HIDDEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static RL_SEEN_ACTIVE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static RL_GONE_SINCE_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

const STARTUP_REG_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
const STARTUP_REG_VALUE: &str = "ScoreWings";
const RL_HIDE_GRACE_MS: u64 = 6_000;

fn now_epoch_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(target_os = "windows")]
fn set_launch_with_rl_startup(enabled: bool) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let res = if enabled {
        let Ok(exe) = std::env::current_exe() else {
            return;
        };
        let cmd_val = format!("\"{}\" --watch-rl", exe.to_string_lossy());
        std::process::Command::new("reg")
            .args([
                "add",
                STARTUP_REG_KEY,
                "/v",
                STARTUP_REG_VALUE,
                "/t",
                "REG_SZ",
                "/d",
                &cmd_val,
                "/f",
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
    } else {
        std::process::Command::new("reg")
            .args(["delete", STARTUP_REG_KEY, "/v", STARTUP_REG_VALUE, "/f"])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
    };

    match res {
        Ok(out) => {
            if !out.status.success() && enabled {
                append_diag_log(
                    "warn",
                    "startup",
                    "Failed to update Windows startup Run key",
                    Some(&json!({ "stderr": String::from_utf8_lossy(&out.stderr).trim() })),
                );
            }
        }
        Err(e) => append_diag_log("warn", "startup", &format!("reg.exe failed: {e}"), None),
    }
}

#[cfg(not(target_os = "windows"))]
fn set_launch_with_rl_startup(_enabled: bool) {}

pub(crate) fn sync_window_with_rl_state(app: &AppHandle, rl_found: bool) {
    use std::sync::atomic::Ordering;

    if !LAUNCH_WITH_RL.load(Ordering::Relaxed) {
        RL_GONE_SINCE_MS.store(0, Ordering::Relaxed);
        return;
    }

    if rl_found {
        RL_GONE_SINCE_MS.store(0, Ordering::Relaxed);
        RL_SEEN_ACTIVE.store(true, Ordering::Relaxed);
        if STANDBY_HIDDEN.swap(false, Ordering::Relaxed) {
            let mon_idx = app
                .try_state::<AppState>()
                .map(|st| st.watcher.current_monitor_index())
                .unwrap_or(-1);
            append_diag_log(
                "info",
                "startup",
                "Rocket League detected — waking ScoreWings from standby",
                None,
            );
            apply_overlay_geometry(app, "hud", mon_idx);
        }
        return;
    }

    // Don't hide while the user is actively inside the Deck / Settings panel
    let in_deck = app
        .try_state::<AppState>()
        .map(|st| matches!(st.win_mgr.lock().unwrap_or_else(|e| e.into_inner()).mode, HudMode::Deck))
        .unwrap_or(false);
    if in_deck || STANDBY_HIDDEN.load(Ordering::Relaxed) || !RL_SEEN_ACTIVE.load(Ordering::Relaxed) {
        RL_GONE_SINCE_MS.store(0, Ordering::Relaxed);
        return;
    }

    let now = now_epoch_ms();
    let gone_since = RL_GONE_SINCE_MS.load(Ordering::Relaxed);
    if gone_since == 0 {
        RL_GONE_SINCE_MS.store(now, Ordering::Relaxed);
        return;
    }
    if now.saturating_sub(gone_since) >= RL_HIDE_GRACE_MS {
        RL_GONE_SINCE_MS.store(0, Ordering::Relaxed);
        RL_SEEN_ACTIVE.store(false, Ordering::Relaxed);
        STANDBY_HIDDEN.store(true, Ordering::Relaxed);
        if let Some(win) = app.get_webview_window("main") {
            let _ = win.hide();
        }
        append_diag_log(
            "info",
            "startup",
            "Rocket League closed — returning ScoreWings to silent standby",
            None,
        );
    }
}

fn resolve_secondary_monitor(explicit_idx: i32, rl_monitor_idx: i32) -> capture::MonitorInfo {
    if explicit_idx >= 0 {
        return resolve_monitor(explicit_idx);
    }
    let mons = capture::list_monitors();
    if mons.len() > 1 {
        let rl_mon = resolve_monitor(rl_monitor_idx);
        if let Some(other) = mons.into_iter().find(|m| m.index != rl_mon.index) {
            return other;
        }
    }
    resolve_monitor(rl_monitor_idx)
}

/// Positions and sizes the overlay window in exact Win32 physical pixels so dual-monitor
/// setups with negative coordinates (e.g. -2560x0 1440p + 0x0 1080p) and mixed DPI never drift.
pub(crate) fn apply_overlay_geometry(app: &AppHandle, mode: &str, monitor_index: i32) {
    let Some(win) = app.get_webview_window("main") else {
        return;
    };
    let is_dashboard = DASHBOARD_MODE.load(std::sync::atomic::Ordering::Relaxed);
    let mon = if mode == "deck" {
        resolve_monitor(monitor_index)
    } else if is_dashboard {
        let dash_idx = DASHBOARD_MONITOR.load(std::sync::atomic::Ordering::Relaxed);
        resolve_secondary_monitor(dash_idx, monitor_index)
    } else {
        resolve_monitor(monitor_index)
    };
    let scale = mon.scale_factor.max(1.0);

    if mode == "deck" {
        // Span the full monitor transparently so the live top-bar HUD wings remain visible
        // right over Rocket League's score bug while adjusting HUD Scale / Opacity in Settings!
        let full_w = mon.width.max(780) as u32;
        let full_h = mon.height.max(620) as u32;

        apply_rounded_corners(&win, true, 0);
        set_window_non_activating(&win, false);
        let _ = win.set_ignore_cursor_events(false);
        set_window_click_through(&win, false);
        let _ = win.set_size(PhysicalSize::new(full_w, full_h));
        let _ = win.set_position(PhysicalPosition::new(mon.x, mon.y));
        set_window_topmost(&win, true);
        let _ = win.show();
        let _ = win.set_focus();
    } else if is_dashboard {
        let target_w = ((1060.0 * scale).round() as i32).min(mon.width - 40).max(760) as u32;
        let target_h = ((525.0 * scale).round() as i32).min(mon.height - 60).max(440) as u32;
        let pos_x = mon.x + ((mon.width - target_w as i32) / 2).max(0);
        let pos_y = mon.y + ((mon.height - target_h as i32) / 2).max(0);

        apply_rounded_corners(&win, false, 14);
        set_window_non_activating(&win, false);
        let _ = win.set_ignore_cursor_events(false);
        set_window_click_through(&win, false);
        set_window_topmost(&win, false);
        let _ = win.set_size(PhysicalSize::new(target_w, target_h));
        let _ = win.set_position(PhysicalPosition::new(pos_x, pos_y));
        let _ = win.show();
    } else {
        // Tall enough for 3v3 / 4v4 wings cleanly flanking RL's top score bug without clipping
        let hud_h = ((176.0 * scale).round() as u32).min(mon.height.max(120) as u32);
        let hud_w = mon.width.max(640) as u32;

        apply_rounded_corners(&win, true, 0);
        set_window_non_activating(&win, true);
        let _ = win.set_size(PhysicalSize::new(hud_w, hud_h));
        let _ = win.set_position(PhysicalPosition::new(mon.x, mon.y));
        set_window_topmost(&win, true);
        show_window_no_activate(&win);

        let locked = app
            .try_state::<AppState>()
            .map(|st| st.win_mgr.lock().unwrap_or_else(|e| e.into_inner()).click_through)
            .unwrap_or(true);
        set_window_click_through(&win, locked);
    }
}

pub(crate) fn reposition_hud_if_in_hud_mode(app: &AppHandle, monitor_index: i32) {
    if STANDBY_HIDDEN.load(std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    let is_hud = app
        .try_state::<AppState>()
        .map(|st| !matches!(st.win_mgr.lock().unwrap_or_else(|e| e.into_inner()).mode, HudMode::Deck))
        .unwrap_or(true);
    if is_hud {
        apply_overlay_geometry(app, "hud", monitor_index);
    }
}

#[tauri::command]
fn state_load() -> Option<Value> {
    read_json_file(&state_file())
}

#[tauri::command]
fn state_save(app: AppHandle, state: Value, app_state: State<'_, AppState>) -> bool {
    if let Some(key) = state
        .get("rapidApiKey")
        .or_else(|| state.get("trnApiKey"))
        .and_then(|v| v.as_str())
    {
        app_state.watcher.set_api_key(Some(key.to_string()));
    }
    if let Some(base) = state.get("mmrApiBase").and_then(|v| v.as_str()) {
        app_state.watcher.set_mmr_api_base(Some(base.to_string()));
    }
    if let Some(auto) = state.get("autoScan").and_then(|v| v.as_bool()) {
        app_state.watcher.set_auto_scan(auto);
    }
    if let Some(show_boost) = state.get("showBoost").and_then(|v| v.as_bool()) {
        app_state.watcher.set_boost_enabled_and_emit(&app, show_boost);
    }
    let mut relayout = false;
    if let Some(dm) = state.get("displayMode").and_then(|v| v.as_str()) {
        let next_dash = dm == "dashboard";
        let prev_dash = DASHBOARD_MODE.swap(next_dash, std::sync::atomic::Ordering::Relaxed);
        if prev_dash != next_dash {
            relayout = true;
        }
    }
    if let Some(dmi) = state.get("dashboardMonitorIndex").and_then(|v| v.as_i64()) {
        let next_idx = dmi as i32;
        let prev_idx = DASHBOARD_MONITOR.swap(next_idx, std::sync::atomic::Ordering::Relaxed);
        if prev_idx != next_idx {
            relayout = true;
        }
    }
    if let Some(lwr) = state.get("launchWithRl").and_then(|v| v.as_bool()) {
        let prev = LAUNCH_WITH_RL.swap(lwr, std::sync::atomic::Ordering::Relaxed);
        if prev != lwr {
            set_launch_with_rl_startup(lwr);
            if !lwr && STANDBY_HIDDEN.swap(false, std::sync::atomic::Ordering::Relaxed) {
                relayout = true;
            }
        }
    }
    if let Some(idx) = state.get("monitorIndex").and_then(|v| v.as_i64()) {
        let prev = app_state.watcher.current_monitor_index();
        let next = idx as i32;
        app_state.watcher.set_monitor_index(next);
        if prev != next {
            relayout = true;
        }
    }
    if relayout {
        let mode = {
            let st = app_state.win_mgr.lock().unwrap_or_else(|e| e.into_inner());
            if matches!(st.mode, HudMode::Deck) {
                "deck"
            } else {
                "hud"
            }
        };
        let mon_idx = app_state.watcher.current_monitor_index();
        apply_overlay_geometry(&app, mode, mon_idx);
    }
    write_json_atomic(&state_file(), &state)
}

#[tauri::command]
fn window_set_mode(app: AppHandle, app_state: State<'_, AppState>, mode: String) {
    let next_mode = HudMode::from_str(&mode);
    {
        let mut st = app_state.win_mgr.lock().unwrap_or_else(|e| e.into_inner());
        st.mode = next_mode;
        // Always restore click-through lock when returning to HUD mode so the top strip never blocks Discord/browsers
        if !matches!(next_mode, HudMode::Deck) {
            st.click_through = true;
        }
    }
    if !matches!(next_mode, HudMode::Deck) {
        let _ = app.emit("hud:click-through-changed", true);
    }
    if STANDBY_HIDDEN.load(std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    let mon_idx = app_state.watcher.current_monitor_index();
    apply_overlay_geometry(&app, &mode, mon_idx);
}

#[tauri::command]
fn window_set_click_through(
    app: AppHandle,
    app_state: State<'_, AppState>,
    enabled: bool,
) -> bool {
    let is_deck = {
        let mut st = app_state.win_mgr.lock().unwrap_or_else(|e| e.into_inner());
        st.click_through = enabled;
        matches!(st.mode, HudMode::Deck)
    };
    if !is_deck {
        if let Some(win) = app.get_webview_window("main") {
            set_window_click_through(&win, enabled);
        }
    }
    let _ = app.emit("hud:click-through-changed", enabled);
    enabled
}

#[tauri::command]
fn window_set_always_on_top(app: AppHandle, enabled: bool) {
    if let Some(win) = app.get_webview_window("main") {
        set_window_topmost(&win, enabled);
    }
}

#[tauri::command]
fn window_set_opacity(app: AppHandle, app_state: State<'_, AppState>, opacity: f64) -> f64 {
    let clamped = opacity.clamp(0.4, 1.0);
    app_state
        .win_mgr
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .last_opacity = clamped;
    if let Some(win) = app.get_webview_window("main") {
        return set_window_opacity(&win, clamped);
    }
    clamped
}

#[tauri::command]
fn window_minimize(app: AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.minimize();
    }
}

#[tauri::command]
fn window_close(app: AppHandle, app_state: State<'_, AppState>) {
    storage::flush_pending_bounds();
    app_state.watcher.stop();
    input_hooks::stop_input_hooks();
    app.exit(0);
}

#[tauri::command]
fn rl_list_monitors() -> Vec<Value> {
    list_monitors()
        .into_iter()
        .map(|m| {
            json!({
                "index": m.index,
                "id": m.id,
                "label": m.label,
                "primary": m.primary,
                "bounds": { "x": m.x, "y": m.y, "width": m.width, "height": m.height }
            })
        })
        .collect()
}

#[tauri::command]
fn rl_ocr_status() -> PaddleEngineStatus {
    get_status()
}

#[tauri::command]
fn rl_get_system_status(app_state: State<'_, AppState>) -> SystemTelemetryStatus {
    app_state.watcher.system_status()
}

#[tauri::command]
fn rl_get_snapshot(app_state: State<'_, AppState>) -> Option<ScoreboardSnapshot> {
    app_state.watcher.current_snapshot()
}

#[tauri::command]
fn rl_set_auto_scan(
    app: AppHandle,
    app_state: State<'_, AppState>,
    enabled: bool,
    monitor_index: i32,
) -> Value {
    app_state.watcher.set_auto_scan(enabled);
    app_state.watcher.set_monitor_index(monitor_index);
    if !app_state.watcher.is_running() {
        app_state.watcher.start(app.clone(), monitor_index);
    }
    reposition_hud_if_in_hud_mode(&app, monitor_index);
    let mon = resolve_monitor(monitor_index);
    json!({ "ok": true, "autoScan": enabled, "monitorLabel": mon.label })
}

#[tauri::command]
fn rl_detect_hud_scale(
    app: AppHandle,
    app_state: State<'_, AppState>,
    monitor_index: i32,
) -> Value {
    let scale = app_state.watcher.detect_hud_scale_now(&app, monitor_index, true);
    json!({ "ok": scale.is_some(), "scale": scale })
}

#[tauri::command]
fn rl_trigger_scan(app_state: State<'_, AppState>, monitor_index: i32) -> Value {
    app_state.watcher.reset_lobby_memory();
    app_state.watcher.trigger_manual_scan(monitor_index);
    json!({ "ok": true })
}

#[tauri::command]
fn rl_set_api_key(app_state: State<'_, AppState>, api_key: Option<String>) -> Value {
    app_state.watcher.set_api_key(api_key);
    json!({ "ok": true })
}

#[tauri::command]
fn rl_set_mmr_server(app_state: State<'_, AppState>, base_url: Option<String>) -> Value {
    app_state.watcher.set_mmr_api_base(base_url);
    json!({ "ok": true })
}

#[tauri::command]
async fn rl_lookup_player(
    app_state: State<'_, AppState>,
    name: String,
    platform: Option<String>,
    api_key: Option<String>,
    force_refresh: Option<bool>,
) -> Result<PlayerMmrRecord, String> {
    let mut opts: LookupOptions = app_state.watcher.lookup_options();
    if let Some(k) = api_key.filter(|s| !s.trim().is_empty()) {
        opts.rapidapi_key = Some(k);
    }
    tauri::async_runtime::spawn_blocking(move || {
        lookup_player_mmr_with_id(
            &name,
            None,
            platform.as_deref(),
            &opts,
            force_refresh.unwrap_or(false),
        )
    })
    .await
    .map_err(|e| format!("Lookup worker failed: {e}"))
}

#[tauri::command]
fn rl_clear_cache(app_state: State<'_, AppState>) -> Value {
    clear_cache();
    app_state.watcher.reset_lobby_memory();
    json!({ "ok": true })
}

#[tauri::command]
fn rl_get_session(app_state: State<'_, AppState>) -> SessionState {
    app_state
        .watcher
        .session
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

#[tauri::command]
fn rl_record_result(
    app_state: State<'_, AppState>,
    playlist: PlaylistKey,
    won: bool,
) -> SessionState {
    let mut sess = app_state
        .watcher
        .session
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let _ = record_match_result(&mut sess, playlist, won, false);
    sess.clone()
}

#[tauri::command]
fn rl_adjust_record(
    app_state: State<'_, AppState>,
    playlist: PlaylistKey,
    delta_wins: i32,
    delta_losses: i32,
) -> SessionState {
    let mut sess = app_state
        .watcher
        .session
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    adjust_playlist_record(&mut sess, playlist, delta_wins, delta_losses);
    sess.clone()
}

#[tauri::command]
fn rl_reset_session(app_state: State<'_, AppState>) -> SessionState {
    let mut sess = app_state
        .watcher
        .session
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    reset_session(&mut sess);
    sess.clone()
}

#[tauri::command]
fn app_open_external(app: AppHandle, url: String) -> Value {
    let allowed = url.starts_with("https://") || url.starts_with("http://");
    if !allowed {
        return json!({ "ok": false, "error": "Unsupported protocol" });
    }
    match app.opener().open_url(&url, None::<&str>) {
        Ok(_) => json!({ "ok": true }),
        Err(e) => json!({ "ok": false, "error": e.to_string() }),
    }
}

#[tauri::command]
fn app_version(app: AppHandle) -> String {
    app.package_info().version.to_string()
}

async fn run_updater_check_internal(app: &AppHandle, silent_errors: bool) -> Value {
    let current_ver = app.package_info().version.to_string();
    if cfg!(debug_assertions) {
        let _ = app.emit(
            "updater:status",
            json!({ "state": "dev", "version": current_ver }),
        );
        return json!({ "ok": true, "version": current_ver });
    }

    let _ = app.emit(
        "updater:status",
        json!({ "state": "checking", "version": current_ver }),
    );
    let updater = match app.updater() {
        Ok(u) => u,
        Err(e) => {
            let msg = format!("Updater unavailable: {e}");
            append_diag_log("warn", "updater", &msg, None);
            if !silent_errors {
                let _ = app.emit("updater:status", json!({ "state": "error", "message": msg }));
            }
            return json!({ "ok": false, "error": msg });
        }
    };

    match updater.check().await {
        Ok(Some(update)) => {
            let next_ver = update.version.clone();
            let _ = app.emit(
                "updater:status",
                json!({ "state": "available", "version": next_ver }),
            );
            let mut downloaded: u64 = 0;
            let mut last_pct: i32 = -1;
            let app_prog = app.clone();
            let ver_prog = next_ver.clone();
            let res = update
                .download(
                    move |chunk_len, content_len| {
                        downloaded += chunk_len as u64;
                        if let Some(total) = content_len {
                            if total > 0 {
                                let pct =
                                    ((downloaded as f64 / total as f64) * 100.0).round() as i32;
                                let clamped = pct.clamp(0, 100);
                                if clamped != last_pct
                                    && (clamped == 100 || clamped - last_pct >= 5)
                                {
                                    last_pct = clamped;
                                    let _ = app_prog.emit(
                                        "updater:status",
                                        json!({
                                            "state": "downloading",
                                            "version": ver_prog,
                                            "progress": clamped
                                        }),
                                    );
                                }
                            }
                        }
                    },
                    || {},
                )
                .await;

            match res {
                Ok(bytes) => {
                    *app.state::<AppState>()
                        .pending_update
                        .lock()
                        .unwrap_or_else(|e| e.into_inner()) = Some((update, bytes));
                    let _ = app.emit(
                        "updater:status",
                        json!({ "state": "downloaded", "version": next_ver }),
                    );
                    append_diag_log(
                        "info",
                        "updater",
                        &format!("Downloaded update v{next_ver}"),
                        None,
                    );
                    json!({ "ok": true, "version": next_ver })
                }
                Err(e) => {
                    let msg = format!("Download failed: {e}");
                    append_diag_log("error", "updater", &msg, None);
                    if !silent_errors {
                        let _ = app.emit(
                            "updater:status",
                            json!({ "state": "error", "message": msg }),
                        );
                    }
                    json!({ "ok": false, "error": msg })
                }
            }
        }
        Ok(None) => {
            let _ = app.emit(
                "updater:status",
                json!({ "state": "up-to-date", "version": current_ver }),
            );
            json!({ "ok": true, "version": current_ver })
        }
        Err(e) => {
            let msg = format!("Update check failed: {e}");
            append_diag_log("warn", "updater", &msg, None);
            if !silent_errors {
                let _ = app.emit(
                    "updater:status",
                    json!({ "state": "error", "message": msg }),
                );
            }
            json!({ "ok": false, "error": msg })
        }
    }
}

#[tauri::command]
async fn updater_check(app: AppHandle) -> Value {
    run_updater_check_internal(&app, false).await
}

#[tauri::command]
async fn updater_install(app: AppHandle, app_state: State<'_, AppState>) -> Result<(), String> {
    let pending = app_state
        .pending_update
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take();
    let Some((update, bytes)) = pending else {
        return Err("No downloaded update is ready to install".into());
    };
    let was_watching = app_state.watcher.is_running();
    let last_monitor = app_state.watcher.current_monitor_index();
    storage::flush_pending_bounds();
    app_state.watcher.stop();
    input_hooks::stop_input_hooks();
    if let Err(e) = update.install(bytes) {
        input_hooks::start_input_hooks(app.clone());
        if was_watching {
            app_state.watcher.start(app.clone(), last_monitor);
        }
        let msg = format!("Install failed: {e}");
        let _ = app.emit(
            "updater:status",
            json!({ "state": "error", "message": msg }),
        );
        return Err(msg);
    }
    app.restart();
}

static LAST_F8_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static LAST_F9_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static LAST_F10_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub(crate) fn trigger_hotkey(app: &AppHandle, key: &str) {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let slot = match key {
        "F8" => &LAST_F8_MS,
        "F9" => &LAST_F9_MS,
        "F10" => &LAST_F10_MS,
        _ => return,
    };
    let prev = slot.load(std::sync::atomic::Ordering::Relaxed);
    if now.saturating_sub(prev) < 220 {
        return;
    }
    if slot
        .compare_exchange(
            prev,
            now,
            std::sync::atomic::Ordering::SeqCst,
            std::sync::atomic::Ordering::Relaxed,
        )
        .is_err()
    {
        return;
    }

    match key {
        "F8" => {
            let st_handle = app.state::<AppState>();
            let (next, is_deck) = {
                let mut st = st_handle.win_mgr.lock().unwrap_or_else(|e| e.into_inner());
                st.click_through = !st.click_through;
                (st.click_through, matches!(st.mode, HudMode::Deck))
            };
            if !is_deck {
                if let Some(win) = app.get_webview_window("main") {
                    set_window_click_through(&win, next);
                }
            }
            let _ = app.emit("hud:click-through-changed", next);
        }
        "F9" => {
            let app_c = app.clone();
            std::thread::Builder::new()
                .name("rl-f9-realign".into())
                .spawn(move || {
                    let st_handle = app_c.state::<AppState>();
                    let mon = st_handle.watcher.current_monitor_index();
                    reposition_hud_if_in_hud_mode(&app_c, mon);
                    if let Some(scale) = st_handle.watcher.detect_hud_scale_now(&app_c, mon, true) {
                        append_diag_log(
                            "info",
                            "hud_scale",
                            &format!("F9 realigned RL HUD scale to {}%", (scale * 100.0).round() as i32),
                            None,
                        );
                    } else {
                        let _ = app_c.emit(
                            "rl:scan-note",
                            json!({ "note": "F9 realign: no match score bug visible right now." }),
                        );
                    }
                    if !st_handle.watcher.system_status().stats_api.connected {
                        st_handle.watcher.reset_lobby_memory();
                        st_handle.watcher.trigger_manual_scan(mon);
                    }
                    let _ = app_c.emit("hud:trigger-scan", ());
                })
                .ok();
        }
        "F10" => {
            let st_handle = app.state::<AppState>();
            let next_mode = {
                let mut st = st_handle.win_mgr.lock().unwrap_or_else(|e| e.into_inner());
                let next = if matches!(st.mode, HudMode::Deck) {
                    HudMode::Hud
                } else {
                    HudMode::Deck
                };
                st.mode = next;
                if matches!(next, HudMode::Deck) {
                    "deck"
                } else {
                    st.click_through = true;
                    "hud"
                }
            };
            if next_mode == "hud" {
                let _ = app.emit("hud:click-through-changed", true);
            }
            let mon_idx = st_handle.watcher.current_monitor_index();
            apply_overlay_geometry(app, next_mode, mon_idx);
            let _ = app.emit("hud:mode-changed", next_mode);
        }
        _ => {}
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
fn key_name_to_code(name: &str) -> Option<Code> {
    match name.trim().to_ascii_uppercase().as_str() {
        "F1" => Some(Code::F1),
        "F2" => Some(Code::F2),
        "F3" => Some(Code::F3),
        "F4" => Some(Code::F4),
        "F5" => Some(Code::F5),
        "F6" => Some(Code::F6),
        "F7" => Some(Code::F7),
        "F8" => Some(Code::F8),
        "F9" => Some(Code::F9),
        "F10" => Some(Code::F10),
        "F11" => Some(Code::F11),
        "F12" => Some(Code::F12),
        "INSERT" => Some(Code::Insert),
        "DELETE" => Some(Code::Delete),
        "HOME" => Some(Code::Home),
        "END" => Some(Code::End),
        "PAGEUP" | "PGUP" => Some(Code::PageUp),
        "PAGEDOWN" | "PGDN" => Some(Code::PageDown),
        "PAUSE" => Some(Code::Pause),
        "BACKQUOTE" | "`" | "~" => Some(Code::Backquote),
        "NUMPAD0" => Some(Code::Numpad0),
        "NUMPAD1" => Some(Code::Numpad1),
        "NUMPAD2" => Some(Code::Numpad2),
        "NUMPAD3" => Some(Code::Numpad3),
        "NUMPAD4" => Some(Code::Numpad4),
        "NUMPAD5" => Some(Code::Numpad5),
        "NUMPAD6" => Some(Code::Numpad6),
        "NUMPAD7" => Some(Code::Numpad7),
        "NUMPAD8" => Some(Code::Numpad8),
        "NUMPAD9" => Some(Code::Numpad9),
        "NUMPADMULTIPLY" => Some(Code::NumpadMultiply),
        "NUMPADADD" => Some(Code::NumpadAdd),
        "NUMPADSUBTRACT" => Some(Code::NumpadSubtract),
        "NUMPADDECIMAL" => Some(Code::NumpadDecimal),
        "NUMPADDIVIDE" => Some(Code::NumpadDivide),
        _ => None,
    }
}

static GS_LOCK_SC: Mutex<Option<Shortcut>> = Mutex::new(None);
static GS_REALIGN_SC: Mutex<Option<Shortcut>> = Mutex::new(None);
static GS_DECK_SC: Mutex<Option<Shortcut>> = Mutex::new(None);

fn apply_global_shortcuts(app: &AppHandle, lock: &str, realign: &str, deck: &str) {
    let gs = app.global_shortcut();
    let _ = gs.unregister_all();
    let lock_sc = key_name_to_code(lock).map(|c| Shortcut::new(None, c));
    let realign_sc = key_name_to_code(realign).map(|c| Shortcut::new(None, c));
    let deck_sc = key_name_to_code(deck).map(|c| Shortcut::new(None, c));
    *GS_LOCK_SC.lock().unwrap_or_else(|e| e.into_inner()) = lock_sc;
    *GS_REALIGN_SC.lock().unwrap_or_else(|e| e.into_inner()) = realign_sc;
    *GS_DECK_SC.lock().unwrap_or_else(|e| e.into_inner()) = deck_sc;
    for (label, sc_opt) in [(lock, lock_sc), (realign, realign_sc), (deck, deck_sc)] {
        if let Some(sc) = sc_opt {
            if let Err(err) = gs.register(sc) {
                append_diag_log(
                    "warn",
                    "hotkey",
                    &format!("OS global_shortcut.register({label}) failed; hook backup active: {err}"),
                    None,
                );
            }
        }
    }
}

#[tauri::command]
fn rl_set_hotkeys(app: AppHandle, toggle_lock: String, realign: String, toggle_deck: String) -> bool {
    input_hooks::set_hotkeys(&toggle_lock, &realign, &toggle_deck);
    apply_global_shortcuts(&app, &toggle_lock, &realign, &toggle_deck);
    true
}

#[tauri::command]
fn rl_set_hotkeys_paused(paused: bool) -> bool {
    input_hooks::set_hotkeys_paused(paused);
    true
}

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            STANDBY_HIDDEN.store(false, std::sync::atomic::Ordering::Relaxed);
            let mon_idx = app
                .try_state::<AppState>()
                .map(|st| st.watcher.current_monitor_index())
                .unwrap_or(-1);
            apply_overlay_geometry(app, "hud", mon_idx);
            if let Some(win) = app.get_webview_window("main") {
                let _ = win.unminimize();
                let _ = win.show();
            }
        }))
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, shortcut, event| {
                    if event.state != ShortcutState::Pressed || input_hooks::is_hotkeys_paused() {
                        return;
                    }
                    let lock_sc = *GS_LOCK_SC.lock().unwrap_or_else(|e| e.into_inner());
                    let realign_sc = *GS_REALIGN_SC.lock().unwrap_or_else(|e| e.into_inner());
                    let deck_sc = *GS_DECK_SC.lock().unwrap_or_else(|e| e.into_inner());
                    if lock_sc.as_ref() == Some(shortcut) {
                        trigger_hotkey(app, "F8");
                    } else if realign_sc.as_ref() == Some(shortcut) {
                        trigger_hotkey(app, "F9");
                    } else if deck_sc.as_ref() == Some(shortcut) {
                        trigger_hotkey(app, "F10");
                    }
                })
                .build(),
        )
        .manage(AppState {
            win_mgr: Mutex::new(WindowManagerState {
                click_through: true,
                ..Default::default()
            }),
            watcher: WatcherController::default(),
            pending_update: Mutex::new(None),
        })
        .setup(|app| {
            let handle = app.handle().clone();

            // Default to -1 ("Auto — Follow Rocket League monitor") so 1080p + 1440p dual-monitor works automatically
            let mut initial_monitor = -1i32;
            if let Some(saved) = read_json_file(&state_file()) {
                let st_handle = handle.state::<AppState>();
                if let Some(key) = saved
                    .get("rapidApiKey")
                    .or_else(|| saved.get("trnApiKey"))
                    .and_then(|v| v.as_str())
                {
                    st_handle.watcher.set_api_key(Some(key.to_string()));
                }
                if let Some(base) = saved.get("mmrApiBase").and_then(|v| v.as_str()) {
                    st_handle.watcher.set_mmr_api_base(Some(base.to_string()));
                }
                if let Some(auto) = saved.get("autoScan").and_then(|v| v.as_bool()) {
                    st_handle.watcher.set_auto_scan(auto);
                }
                if let Some(show_boost) = saved.get("showBoost").and_then(|v| v.as_bool()) {
                    st_handle.watcher.set_boost_enabled(show_boost);
                }
                if let Some(idx) = saved.get("monitorIndex").and_then(|v| v.as_i64()) {
                    initial_monitor = idx as i32;
                }
                if let Some(dm) = saved.get("displayMode").and_then(|v| v.as_str()) {
                    DASHBOARD_MODE.store(dm == "dashboard", std::sync::atomic::Ordering::Relaxed);
                }
                if let Some(dmi) = saved.get("dashboardMonitorIndex").and_then(|v| v.as_i64()) {
                    DASHBOARD_MONITOR.store(dmi as i32, std::sync::atomic::Ordering::Relaxed);
                }
                if let Some(lwr) = saved.get("launchWithRl").and_then(|v| v.as_bool()) {
                    LAUNCH_WITH_RL.store(lwr, std::sync::atomic::Ordering::Relaxed);
                    // Keep the Windows Run key pointing at the current executable path after updates
                    if lwr && !cfg!(debug_assertions) {
                        set_launch_with_rl_startup(true);
                    }
                }
                // If user already has a saved HUD scale from a previous session, keep it rock-solid
                // instead of auto-overwriting it mid-session (user can press their realign hotkey anytime)
                if saved.get("hudScale").and_then(|v| v.as_f64()).is_some() {
                    st_handle.watcher.mark_hud_scale_calibrated();
                }
                if let Some(hk) = saved.get("hotkeys") {
                    let lock = hk.get("toggleLock").and_then(|v| v.as_str()).unwrap_or("F8");
                    let realign = hk.get("realign").and_then(|v| v.as_str()).unwrap_or("F9");
                    let deck = hk.get("toggleDeck").and_then(|v| v.as_str()).unwrap_or("F10");
                    input_hooks::set_hotkeys(lock, realign, deck);
                }
            }

            let watch_rl_arg = std::env::args().any(|a| a == "--watch-rl");
            if let Some(main_win) = app.get_webview_window("main") {
                set_window_topmost(&main_win, true);
                if watch_rl_arg && LAUNCH_WITH_RL.load(std::sync::atomic::Ordering::Relaxed) {
                    STANDBY_HIDDEN.store(true, std::sync::atomic::Ordering::Relaxed);
                    let _ = main_win.hide();
                    append_diag_log(
                        "info",
                        "startup",
                        "Started in silent --watch-rl standby mode",
                        None,
                    );
                } else {
                    apply_overlay_geometry(&handle, "hud", initial_monitor);
                }

                let app_for_ev = handle.clone();
                main_win.on_window_event(move |ev| match ev {
                    tauri::WindowEvent::CloseRequested { .. } => {
                        storage::flush_pending_bounds();
                        let st_handle = app_for_ev.state::<AppState>();
                        st_handle.watcher.stop();
                        input_hooks::stop_input_hooks();
                        app_for_ev.exit(0);
                    }
                    _ => {}
                });
            }

            let (init_lock, init_realign, init_deck) = read_json_file(&state_file())
                .and_then(|s| s.get("hotkeys").cloned())
                .map(|hk| {
                    (
                        hk.get("toggleLock").and_then(|v| v.as_str()).unwrap_or("F8").to_string(),
                        hk.get("realign").and_then(|v| v.as_str()).unwrap_or("F9").to_string(),
                        hk.get("toggleDeck").and_then(|v| v.as_str()).unwrap_or("F10").to_string(),
                    )
                })
                .unwrap_or_else(|| ("F8".to_string(), "F9".to_string(), "F10".to_string()));
            input_hooks::set_hotkeys(&init_lock, &init_realign, &init_deck);
            apply_global_shortcuts(&handle, &init_lock, &init_realign, &init_deck);

            // Start passive Tab + customizable hotkey hooks and zero-button StatsAPI + Visual fallback watcher
            input_hooks::start_input_hooks(handle.clone());
            handle
                .state::<AppState>()
                .watcher
                .start(handle.clone(), initial_monitor);

            // Warm up PaddleOCR ONNX fallback engine in background
            let models_dir = resolve_models_dir(&handle);
            let ocr_handle = handle.clone();
            std::thread::Builder::new()
                .name("rl-paddle-init".into())
                .spawn(move || {
                    match init_engine(&models_dir) {
                        Ok(ms) => append_diag_log(
                            "info",
                            "ocr",
                            &format!("PaddleOCR ONNX fallback ready in {ms}ms"),
                            Some(&json!({ "modelsDir": models_dir.to_string_lossy() })),
                        ),
                        Err(e) => append_diag_log(
                            "error",
                            "ocr",
                            "PaddleOCR fallback init failed",
                            Some(&json!({ "error": e })),
                        ),
                    }
                    let _ = ocr_handle.emit("rl:ocr-status", ocr::get_status());
                })
                .ok();

            // Background auto-update check (startup + every 4 hours in release builds)
            if !cfg!(debug_assertions) {
                let upd_handle = handle.clone();
                std::thread::Builder::new()
                    .name("rl-updater-loop".into())
                    .spawn(move || {
                        std::thread::sleep(std::time::Duration::from_secs(4));
                        loop {
                            tauri::async_runtime::block_on(run_updater_check_internal(
                                &upd_handle,
                                true,
                            ));
                            std::thread::sleep(std::time::Duration::from_secs(4 * 60 * 60));
                        }
                    })
                    .ok();
            }

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            state_load,
            state_save,
            window_set_mode,
            window_set_click_through,
            window_set_always_on_top,
            window_set_opacity,
            window_minimize,
            window_close,
            rl_list_monitors,
            rl_ocr_status,
            rl_get_system_status,
            rl_get_snapshot,
            rl_set_auto_scan,
            rl_detect_hud_scale,
            rl_trigger_scan,
            rl_set_api_key,
            rl_set_mmr_server,
            rl_set_hotkeys,
            rl_set_hotkeys_paused,
            rl_lookup_player,
            rl_clear_cache,
            rl_get_session,
            rl_record_result,
            rl_adjust_record,
            rl_reset_session,
            app_open_external,
            app_version,
            updater_check,
            updater_install,
        ])
        .run(tauri::generate_context!())
        .expect("error while running ScoreWings");
}
