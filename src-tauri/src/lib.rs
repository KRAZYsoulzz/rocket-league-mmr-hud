pub mod capture;
pub mod input_hooks;
pub mod mmr;
pub mod ocr;
pub mod scoreboard;
pub mod session;
pub mod storage;
pub mod watcher;
pub mod window_mgr;

use capture::{list_monitors, resolve_monitor};
use mmr::{clear_cache, lookup_player_mmr, PlayerMmrRecord};
use ocr::{get_status, init_engine, PaddleEngineStatus};
use scoreboard::PlaylistKey;
use serde_json::{json, Value};
use session::{record_match_result, reset_session, SessionState};
use std::path::PathBuf;
use std::sync::Mutex;
use storage::{append_diag_log, read_json_file, state_file, write_json_atomic};
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Shortcut, ShortcutState};
use tauri_plugin_opener::OpenerExt;
use watcher::WatcherController;
use window_mgr::{
    apply_rounded_corners_for_size, find_monitor_for_point, resize_hud, set_mode,
    set_window_click_through, set_window_opacity, set_window_topmost, HudMode, WindowManagerState,
};

pub struct AppState {
    pub win_mgr: Mutex<WindowManagerState>,
    pub watcher: WatcherController,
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

#[tauri::command]
fn state_load() -> Option<Value> {
    read_json_file(&state_file())
}

#[tauri::command]
fn state_save(state: Value, app_state: State<'_, AppState>) -> bool {
    if let Some(key) = state.get("trnApiKey").and_then(|v| v.as_str()) {
        app_state.watcher.set_api_key(Some(key.to_string()));
    }
    if let Some(auto) = state.get("autoScan").and_then(|v| v.as_bool()) {
        app_state.watcher.set_auto_scan(auto);
    }
    if let Some(idx) = state.get("monitorIndex").and_then(|v| v.as_i64()) {
        app_state.watcher.set_monitor_index(idx as i32);
    }
    write_json_atomic(&state_file(), &state)
}

fn apply_overlay_geometry(app: &AppHandle, mode: &str, monitor_index: i32) {
    let Some(win) = app.get_webview_window("main") else {
        return;
    };
    let mon = resolve_monitor(monitor_index);
    let scale = mon.scale_factor.max(1.0);
    if mode == "deck" {
        let w = 420.0_f64;
        let h = 560.0_f64;
        let x = mon.x as f64 / scale + ((mon.width as f64 / scale) - w) * 0.5;
        let y = mon.y as f64 / scale + ((mon.height as f64 / scale) - h) * 0.5;
        let _ = win.set_size(tauri::LogicalSize::new(w, h));
        let _ = win.set_position(tauri::LogicalPosition::new(x, y));
        let _ = win.set_ignore_cursor_events(false);
        let _ = win.show();
        let _ = win.set_focus();
    } else {
        let w = mon.width as f64 / scale;
        let h = 148.0_f64;
        let x = mon.x as f64 / scale;
        let y = mon.y as f64 / scale;
        let _ = win.set_size(tauri::LogicalSize::new(w, h));
        let _ = win.set_position(tauri::LogicalPosition::new(x, y));
        window_mgr::apply_rounded_corners(&win, true, 0);
        set_window_topmost(&win, true);
        let _ = win.show();
        let _ = win.set_ignore_cursor_events(true);
    }
}

#[tauri::command]
fn window_set_mode(app: AppHandle, app_state: State<'_, AppState>, mode: String) {
    set_mode(&app, &app_state.win_mgr, &mode);
    let mon_idx = app_state.watcher.current_monitor_index();
    apply_overlay_geometry(&app, &mode, mon_idx);
}

#[tauri::command]
fn window_resize_hud(
    app: AppHandle,
    app_state: State<'_, AppState>,
    width: f64,
    height: f64,
    finalize: bool,
    x: Option<f64>,
    y: Option<f64>,
) -> bool {
    resize_hud(&app, &app_state.win_mgr, width, height, finalize, x, y)
}

#[tauri::command]
fn window_set_click_through(app: AppHandle, app_state: State<'_, AppState>, enabled: bool) -> bool {
    let opacity = {
        let mut st = app_state.win_mgr.lock().unwrap();
        st.click_through = enabled;
        st.last_opacity
    };
    if let Some(win) = app.get_webview_window("main") {
        set_window_click_through(&win, enabled);
        set_window_opacity(&win, opacity);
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
    app_state.win_mgr.lock().unwrap().last_opacity = clamped;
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
fn rl_set_auto_scan(app: AppHandle, app_state: State<'_, AppState>, enabled: bool, monitor_index: i32) -> Value {
    app_state.watcher.set_auto_scan(enabled);
    app_state.watcher.set_monitor_index(monitor_index);
    if enabled && !app_state.watcher.is_running() {
        app_state.watcher.start(app, monitor_index);
    }
    let mon = resolve_monitor(monitor_index);
    json!({ "ok": true, "autoScan": enabled, "monitorLabel": mon.label })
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
async fn rl_lookup_player(
    name: String,
    platform: Option<String>,
    api_key: Option<String>,
    force_refresh: Option<bool>,
) -> Result<PlayerMmrRecord, String> {
    tauri::async_runtime::spawn_blocking(move || {
        lookup_player_mmr(
            &name,
            platform.as_deref(),
            api_key.as_deref(),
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
    app_state.watcher.session.lock().unwrap().clone()
}

#[tauri::command]
fn rl_record_result(app_state: State<'_, AppState>, playlist: PlaylistKey, won: bool) -> SessionState {
    let mut sess = app_state.watcher.session.lock().unwrap();
    let _ = record_match_result(&mut sess, playlist, won, false);
    sess.clone()
}

#[tauri::command]
fn rl_reset_session(app_state: State<'_, AppState>) -> SessionState {
    let mut sess = app_state.watcher.session.lock().unwrap();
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
            let (next, opacity) = {
                let mut st = st_handle.win_mgr.lock().unwrap();
                st.click_through = !st.click_through;
                (st.click_through, st.last_opacity)
            };
            if let Some(win) = app.get_webview_window("main") {
                set_window_click_through(&win, next);
                set_window_opacity(&win, opacity);
            }
            let _ = app.emit("hud:click-through-changed", next);
        }
        "F9" => {
            let st_handle = app.state::<AppState>();
            let mon = st_handle.watcher.current_monitor_index();
            st_handle.watcher.reset_lobby_memory();
            st_handle.watcher.trigger_manual_scan(mon);
            let _ = app.emit("hud:trigger-scan", ());
        }
        "F10" => {
            let _ = app.emit("hud:toggle-mode", ());
        }
        _ => {}
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(win) = app.get_webview_window("main") {
                let _ = win.unminimize();
                let _ = win.show();
                let _ = win.set_focus();
            }
        }))
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, shortcut, event| {
                    if event.state != ShortcutState::Pressed {
                        return;
                    }
                    let f8 = Shortcut::new(None, Code::F8);
                    let f9 = Shortcut::new(None, Code::F9);
                    let f10 = Shortcut::new(None, Code::F10);
                    if shortcut == &f8 {
                        trigger_hotkey(app, "F8");
                    } else if shortcut == &f9 {
                        trigger_hotkey(app, "F9");
                    } else if shortcut == &f10 {
                        trigger_hotkey(app, "F10");
                    }
                })
                .build(),
        )
        .manage(AppState {
            win_mgr: Mutex::new(WindowManagerState::default()),
            watcher: WatcherController::default(),
        })
        .setup(|app| {
            let handle = app.handle().clone();

            // Load persisted settings so watcher starts with user's API key & auto-scan preference
            let mut initial_monitor = 0i32;
            if let Some(saved) = read_json_file(&state_file()) {
                let st_handle = handle.state::<AppState>();
                if let Some(key) = saved.get("trnApiKey").and_then(|v| v.as_str()) {
                    st_handle.watcher.set_api_key(Some(key.to_string()));
                }
                if let Some(auto) = saved.get("autoScan").and_then(|v| v.as_bool()) {
                    st_handle.watcher.set_auto_scan(auto);
                }
                if let Some(idx) = saved.get("monitorIndex").and_then(|v| v.as_i64()) {
                    initial_monitor = idx as i32;
                }
            }

            if let Some(main_win) = app.get_webview_window("main") {
                set_window_topmost(&main_win, true);
                apply_overlay_geometry(&handle, "hud", initial_monitor);
                let win_for_ev = main_win.clone();
                let app_for_ev = handle.clone();
                main_win.on_window_event(move |ev| match ev {
                    tauri::WindowEvent::Moved(pos) => {
                        if pos.x <= -10000 || pos.y <= -10000 {
                            return;
                        }
                        let st_handle = app_for_ev.state::<AppState>();
                        let mut st = st_handle.win_mgr.lock().unwrap();
                        let mode = st.mode;
                        if matches!(mode, HudMode::Hud | HudMode::Mini) {
                            st.last_hud_pos = Some((pos.x, pos.y));
                        }
                        drop(st);
                        let mon = find_monitor_for_point(pos.x + 20, pos.y + 20);
                        let scale = mon.scale_factor.max(0.5);
                        let dip_x = (pos.x as f64 / scale).round() as i32;
                        let dip_y = (pos.y as f64 / scale).round() as i32;
                        match mode {
                            HudMode::Hud | HudMode::Mini => {
                                storage::patch_bounds_debounced(json!({
                                    "x": dip_x, "y": dip_y,
                                    "physX": pos.x, "physY": pos.y,
                                    "monitorId": mon.id, "monitorIndex": mon.index,
                                }));
                            }
                            HudMode::Bar => {
                                storage::patch_bounds_debounced(json!({
                                    "barX": dip_x, "barY": dip_y,
                                    "barPhysX": pos.x, "barPhysY": pos.y,
                                    "barMonitorId": mon.id, "barMonitorIndex": mon.index,
                                }));
                            }
                            HudMode::Deck => {
                                storage::patch_bounds_debounced(json!({
                                    "deckX": dip_x, "deckY": dip_y,
                                    "deckPhysX": pos.x, "deckPhysY": pos.y,
                                    "deckMonitorId": mon.id, "deckMonitorIndex": mon.index,
                                }));
                            }
                        }
                    }
                    tauri::WindowEvent::Resized(size) => {
                        let st_handle = app_for_ev.state::<AppState>();
                        let mode = st_handle.win_mgr.lock().unwrap().mode;
                        if matches!(mode, HudMode::Deck) && size.width > 0 && size.height > 0 {
                            apply_rounded_corners_for_size(
                                &win_for_ev,
                                size.width as i32,
                                size.height as i32,
                                16,
                            );
                        }
                    }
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

            // Start passive Tab + hotkey hooks and zero-button auto-watcher right away
            input_hooks::start_input_hooks(handle.clone());
            handle.state::<AppState>().watcher.start(handle.clone(), initial_monitor);

            let gs = app.global_shortcut();
            for (label, sc) in [
                ("F8", Shortcut::new(None, Code::F8)),
                ("F9", Shortcut::new(None, Code::F9)),
                ("F10", Shortcut::new(None, Code::F10)),
            ] {
                if let Err(err) = gs.register(sc) {
                    append_diag_log(
                        "warn",
                        "hotkey",
                        &format!("OS global_shortcut.register({label}) failed; hook backup active: {err}"),
                        None,
                    );
                }
            }

            // Warm up PaddleOCR ONNX engine in background
            let models_dir = resolve_models_dir(&handle);
            std::thread::Builder::new()
                .name("rl-paddle-init".into())
                .spawn(move || {
                    match init_engine(&models_dir) {
                        Ok(ms) => append_diag_log(
                            "info",
                            "ocr",
                            &format!("PaddleOCR ONNX ready in {ms}ms"),
                            Some(&json!({ "modelsDir": models_dir.to_string_lossy() })),
                        ),
                        Err(e) => append_diag_log(
                            "error",
                            "ocr",
                            "PaddleOCR init failed",
                            Some(&json!({ "error": e })),
                        ),
                    }
                })
                .ok();

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            state_load,
            state_save,
            window_set_mode,
            window_resize_hud,
            window_set_click_through,
            window_set_always_on_top,
            window_set_opacity,
            window_minimize,
            window_close,
            rl_list_monitors,
            rl_ocr_status,
            rl_set_auto_scan,
            rl_trigger_scan,
            rl_set_api_key,
            rl_lookup_player,
            rl_clear_cache,
            rl_get_session,
            rl_record_result,
            rl_reset_session,
            app_open_external,
        ])
        .run(tauri::generate_context!())
        .expect("error while running BoostRead RL MMR HUD");
}
