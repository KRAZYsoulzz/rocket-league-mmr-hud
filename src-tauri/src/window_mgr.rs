use crate::capture::{list_monitors, resolve_monitor, MonitorInfo};
use crate::storage::{append_diag_log, bounds_file, patch_bounds, read_json_file};
use serde_json::{json, Value};
use std::sync::Mutex;
use tauri::{
    window::Color, AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, WebviewUrl,
    WebviewWindow, WebviewWindowBuilder,
};

#[cfg(windows)]
use windows::Win32::Foundation::{HWND, RECT};
#[cfg(windows)]
use windows::Win32::Graphics::Gdi::{CreateRoundRectRgn, SetWindowRgn};
#[cfg(windows)]
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowLongW, GetWindowRect, SetWindowDisplayAffinity,
    SetWindowLongW, SetWindowPos, ShowWindow, GWL_EXSTYLE, HWND_NOTOPMOST, HWND_TOPMOST,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SW_HIDE, SW_SHOWNOACTIVATE,
    WDA_EXCLUDEFROMCAPTURE, WDA_NONE, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TRANSPARENT,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HudMode {
    Hud,
    Mini,
    Bar,
    Deck,
}

impl HudMode {
    pub fn from_str(s: &str) -> Self {
        match s {
            "deck" => HudMode::Deck,
            "mini" => HudMode::Mini,
            "bar" => HudMode::Bar,
            _ => HudMode::Hud,
        }
    }
}

pub struct WindowManagerState {
    pub mode: HudMode,
    pub click_through: bool,
    pub capture_protected: bool,
    pub last_opacity: f64,
    pub last_hud_pos: Option<(i32, i32)>,
    pub last_toast_height: i32,
    pub last_toast_monitor: i32,
    pub pending_toast_payload: Option<Value>,
    pub toast_ready: bool,
    pub pending_buddy_payload: Option<Value>,
    pub buddy_ready: bool,
}

impl Default for WindowManagerState {
    fn default() -> Self {
        Self {
            mode: HudMode::Hud,
            click_through: true,
            capture_protected: true,
            last_opacity: 0.92,
            last_hud_pos: None,
            last_toast_height: 140,
            last_toast_monitor: -1,
            pending_toast_payload: None,
            toast_ready: false,
            pending_buddy_payload: None,
            buddy_ready: false,
        }
    }
}

#[cfg(windows)]
fn get_hwnd(win: &WebviewWindow) -> Option<HWND> {
    win.hwnd().ok().map(|h| HWND(h.0 as *mut std::ffi::c_void))
}

#[cfg(windows)]
pub fn apply_rounded_corners_for_size(win: &WebviewWindow, w: i32, h: i32, radius_px: i32) -> bool {
    let Some(hwnd) = get_hwnd(win) else {
        return false;
    };
    if w <= 0 || h <= 0 {
        return false;
    }
    unsafe {
        let scale = win.scale_factor().unwrap_or(1.0);
        let d = ((radius_px as f64) * 2.0 * scale).round().max(2.0) as i32;
        let rgn = CreateRoundRectRgn(0, 0, w + 1, h + 1, d, d);
        if rgn.is_invalid() {
            return false;
        }
        SetWindowRgn(hwnd, rgn, true) != 0
    }
}

#[cfg(not(windows))]
pub fn apply_rounded_corners_for_size(_win: &WebviewWindow, _w: i32, _h: i32, _radius_px: i32) -> bool {
    true
}

#[cfg(windows)]
pub fn apply_rounded_corners(win: &WebviewWindow, clear: bool, radius_px: i32) -> bool {
    let Some(hwnd) = get_hwnd(win) else {
        return false;
    };
    unsafe {
        if clear {
            let _ = SetWindowRgn(hwnd, None, false);
            return true;
        }
        let mut rect = RECT::default();
        if GetWindowRect(hwnd, &mut rect).is_err() {
            return false;
        }
        apply_rounded_corners_for_size(win, rect.right - rect.left, rect.bottom - rect.top, radius_px)
    }
}

#[cfg(not(windows))]
pub fn apply_rounded_corners(_win: &WebviewWindow, _clear: bool, _radius_px: i32) -> bool {
    true
}

#[cfg(windows)]
pub fn set_window_opacity(_win: &WebviewWindow, opacity: f64) -> f64 {
    // Opacity is rendered via CSS inside the transparent DirectComposition WebView2 surface
    // to avoid WS_EX_LAYERED / SetLayeredWindowAttributes breaking per-pixel alpha.
    opacity.clamp(0.4, 1.0)
}

#[cfg(not(windows))]
pub fn set_window_opacity(_win: &WebviewWindow, opacity: f64) -> f64 {
    opacity.clamp(0.4, 1.0)
}

#[cfg(windows)]
pub fn set_window_non_activating(win: &WebviewWindow, non_activating: bool) {
    if let Some(hwnd) = get_hwnd(win) {
        unsafe {
            let ex = GetWindowLongW(hwnd, GWL_EXSTYLE);
            let flags = (WS_EX_NOACTIVATE.0 | WS_EX_TOOLWINDOW.0) as i32;
            let next = if non_activating {
                ex | flags
            } else {
                ex & !((WS_EX_NOACTIVATE.0) as i32)
            };
            if next != ex {
                let _ = SetWindowLongW(hwnd, GWL_EXSTYLE, next);
            }
        }
    }
}

#[cfg(not(windows))]
pub fn set_window_non_activating(_win: &WebviewWindow, _non_activating: bool) {}

#[cfg(windows)]
pub fn set_window_click_through(win: &WebviewWindow, enabled: bool) {
    // Tauri v2 / Wry handles WebView2 hit-testing, and we set/clear WS_EX_TRANSPARENT
    // directly WITHOUT SWP_FRAMECHANGED (calling SWP_FRAMECHANGED on a frameless Tauri v2
    // window causes Windows 11 DWM to repaint a white Win32 titlebar + border!).
    let _ = win.set_ignore_cursor_events(enabled);
    if let Some(hwnd) = get_hwnd(win) {
        unsafe {
            let ex = GetWindowLongW(hwnd, GWL_EXSTYLE);
            let trans = WS_EX_TRANSPARENT.0 as i32;
            let next = if enabled { ex | trans } else { ex & !trans };
            if next != ex {
                let _ = SetWindowLongW(hwnd, GWL_EXSTYLE, next);
            }
        }
    }
}

#[cfg(not(windows))]
pub fn set_window_click_through(win: &WebviewWindow, enabled: bool) {
    let _ = win.set_ignore_cursor_events(enabled);
}

#[cfg(windows)]
pub fn set_window_capture_protection(win: &WebviewWindow, enabled: bool) -> bool {
    let Some(hwnd) = get_hwnd(win) else {
        return false;
    };
    unsafe {
        let affinity = if enabled {
            WDA_EXCLUDEFROMCAPTURE
        } else {
            WDA_NONE
        };
        SetWindowDisplayAffinity(hwnd, affinity).is_ok()
    }
}

#[cfg(not(windows))]
pub fn set_window_capture_protection(_win: &WebviewWindow, _enabled: bool) -> bool {
    false
}

#[cfg(windows)]
pub fn set_window_topmost(win: &WebviewWindow, enabled: bool) {
    let _ = win.set_always_on_top(enabled);
    if let Some(hwnd) = get_hwnd(win) {
        unsafe {
            let insert_after = if enabled { HWND_TOPMOST } else { HWND_NOTOPMOST };
            let _ = SetWindowPos(
                hwnd,
                insert_after,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
    }
}

#[cfg(not(windows))]
pub fn set_window_topmost(win: &WebviewWindow, enabled: bool) {
    let _ = win.set_always_on_top(enabled);
}

#[cfg(windows)]
pub fn make_toast_non_activating(win: &WebviewWindow) {
    let _ = win.set_ignore_cursor_events(true);
    if let Some(hwnd) = get_hwnd(win) {
        unsafe {
            let ex = GetWindowLongW(hwnd, GWL_EXSTYLE);
            let _ = SetWindowLongW(
                hwnd,
                GWL_EXSTYLE,
                ex | (WS_EX_NOACTIVATE.0 as i32)
                    | (WS_EX_TRANSPARENT.0 as i32)
                    | (WS_EX_LAYERED.0 as i32)
                    | (WS_EX_TOOLWINDOW.0 as i32),
            );
        }
    }
}

#[cfg(not(windows))]
pub fn make_toast_non_activating(win: &WebviewWindow) {
    let _ = win.set_ignore_cursor_events(true);
}

#[cfg(windows)]
pub fn show_window_no_activate(win: &WebviewWindow) {
    if let Some(hwnd) = get_hwnd(win) {
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            let _ = SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        }
    } else {
        let _ = win.show();
    }
}

#[cfg(not(windows))]
pub fn show_window_no_activate(win: &WebviewWindow) {
    let _ = win.show();
}

#[cfg(windows)]
fn hide_window_direct(win: &WebviewWindow) {
    if let Some(hwnd) = get_hwnd(win) {
        unsafe {
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
    }
    let _ = win.hide();
}

#[cfg(not(windows))]
fn hide_window_direct(win: &WebviewWindow) {
    let _ = win.hide();
}

pub fn find_monitor_for_point(x: i32, y: i32) -> MonitorInfo {
    let mons = list_monitors();
    for m in &mons {
        if x >= m.x && x < m.x + m.width && y >= m.y && y < m.y + m.height {
            return m.clone();
        }
    }
    mons.into_iter()
        .find(|m| m.primary)
        .unwrap_or_else(|| resolve_monitor(-1))
}

fn saved_i32(bounds: &Option<Value>, key: &str) -> Option<i32> {
    bounds.as_ref()?.get(key)?.as_f64().map(|v| v.round() as i32)
}

fn saved_i64(bounds: &Option<Value>, key: &str) -> Option<i64> {
    bounds.as_ref()?.get(key)?.as_i64()
}

fn resolve_monitor_for_phys_in(
    mons: &[MonitorInfo],
    px: i32,
    py: i32,
    mon_id: Option<i64>,
    mon_idx: Option<i32>,
) -> MonitorInfo {
    if let Some(m) = mons
        .iter()
        .find(|m| px + 20 >= m.x && px + 20 < m.x + m.width && py + 20 >= m.y && py + 20 < m.y + m.height)
    {
        return m.clone();
    }
    if let Some(mid) = mon_id {
        if let Some(m) = mons.iter().find(|m| m.id == mid) {
            return m.clone();
        }
    }
    if let Some(idx) = mon_idx {
        if idx >= 0 {
            if let Some(m) = mons.iter().find(|m| m.index == idx as usize) {
                return m.clone();
            }
        }
    }
    mons.iter()
        .find(|m| m.primary)
        .or_else(|| mons.first())
        .cloned()
        .unwrap_or_else(|| resolve_monitor(-1))
}

fn resolve_saved_dip_point(sx: i32, sy: i32, fallback_scale: f64) -> (i32, i32, MonitorInfo) {
    let mons = list_monitors();
    // Test each monitor with its own real DPI scale first so mixed-DPI dual setups match accurately
    for m in &mons {
        let ms = m.scale_factor.max(0.5);
        let px = ((sx as f64) * ms).round() as i32;
        let py = ((sy as f64) * ms).round() as i32;
        if px + 40 >= m.x && px + 40 < m.x + m.width && py + 40 >= m.y && py + 40 < m.y + m.height {
            return (px, py, m.clone());
        }
    }
    let fb = fallback_scale.max(0.5);
    let px = ((sx as f64) * fb).round() as i32;
    let py = ((sy as f64) * fb).round() as i32;
    let m = find_monitor_for_point(px + 40, py + 40);
    let ms = m.scale_factor.max(0.5);
    (
        ((sx as f64) * ms).round() as i32,
        ((sy as f64) * ms).round() as i32,
        m,
    )
}

fn resolve_saved_point(
    saved: &Option<Value>,
    phys_x_key: &str,
    phys_y_key: &str,
    dip_x_key: &str,
    dip_y_key: &str,
    mon_id_key: &str,
    mon_idx_key: &str,
    fallback_scale: f64,
) -> Option<(i32, i32, MonitorInfo)> {
    if let (Some(px), Some(py)) = (saved_i32(saved, phys_x_key), saved_i32(saved, phys_y_key)) {
        let mons = list_monitors();
        let m = resolve_monitor_for_phys_in(
            &mons,
            px,
            py,
            saved_i64(saved, mon_id_key),
            saved_i32(saved, mon_idx_key),
        );
        return Some((px, py, m));
    }
    if let (Some(sx), Some(sy)) = (saved_i32(saved, dip_x_key), saved_i32(saved, dip_y_key)) {
        return Some(resolve_saved_dip_point(sx, sy, fallback_scale));
    }
    None
}

pub fn init_main_window(win: &WebviewWindow) {
    let saved = read_json_file(&bounds_file());
    let primary = resolve_monitor(-1);
    let raw_w = saved_i32(&saved, "hudWidth").filter(|&v| v >= 280).unwrap_or(412);
    let raw_h = saved_i32(&saved, "hudHeight").filter(|&v| v >= 360).unwrap_or(700);
    let win_scale = win.scale_factor().unwrap_or(primary.scale_factor.max(1.0));

    let (x, y, w, h) = if let Some((sx_p, sy_p, m)) = resolve_saved_point(
        &saved,
        "physX",
        "physY",
        "x",
        "y",
        "monitorId",
        "monitorIndex",
        win_scale,
    ) {
        let scale = m.scale_factor.max(0.5);
        let w_phys = ((raw_w as f64) * scale).round() as i32;
        let h_phys = ((raw_h as f64) * scale).round() as i32;
        let cw = w_phys.min((m.work_width - 16).max(280));
        let ch = h_phys.min((m.work_height - 16).max(360));
        let cx = sx_p.clamp(m.work_x, (m.work_x + m.work_width - cw).max(m.work_x));
        let cy = sy_p.clamp(m.work_y, (m.work_y + m.work_height - ch).max(m.work_y));
        (cx, cy, cw, ch)
    } else {
        let scale = primary.scale_factor.max(0.5);
        let w_phys = ((raw_w as f64) * scale).round() as i32;
        let h_phys = ((raw_h as f64) * scale).round() as i32;
        let cw = w_phys.min((primary.work_width - 16).max(280));
        let ch = h_phys.min((primary.work_height - 16).max(360));
        let cx = primary.work_x + (primary.work_width - cw - 20).max(16);
        let cy = primary.work_y + 24;
        (cx, cy, cw, ch)
    };

    let _ = win.set_size(PhysicalSize::new(w as u32, h as u32));
    let _ = win.set_position(PhysicalPosition::new(x, y));
    set_window_topmost(win, true);
    let ok = apply_rounded_corners(win, false, 18);
    append_diag_log(
        "info",
        "window",
        "Initialized native Tauri HUD window",
        Some(&json!({ "x": x, "y": y, "w": w, "h": h, "rounded": ok })),
    );
    let _ = win.show();
    let _ = apply_rounded_corners(win, false, 18);
}

pub fn set_mode(app: &AppHandle, state: &Mutex<WindowManagerState>, mode_str: &str) {
    let Some(win) = app.get_webview_window("main") else {
        return;
    };
    let next_mode = HudMode::from_str(mode_str);
    let saved = read_json_file(&bounds_file());
    let cur_pos = win.outer_position().unwrap_or(PhysicalPosition::new(0, 0));
    let cur_mon = find_monitor_for_point(cur_pos.x + 20, cur_pos.y + 20);
    let cur_scale = cur_mon.scale_factor.max(0.5);

    let mut st = state.lock().unwrap();
    let prev_mode = st.mode;
    st.mode = next_mode;

    if prev_mode == HudMode::Hud
        || (prev_mode == HudMode::Mini && matches!(next_mode, HudMode::Bar | HudMode::Deck))
    {
        st.last_hud_pos = Some((cur_pos.x, cur_pos.y));
    }

    let (x, y, w, h) = match next_mode {
        HudMode::Deck => {
            let (pref_x, pref_y, m) = resolve_saved_point(
                &saved,
                "deckPhysX",
                "deckPhysY",
                "deckX",
                "deckY",
                "deckMonitorId",
                "deckMonitorIndex",
                cur_scale,
            )
            .unwrap_or((cur_pos.x, cur_pos.y, cur_mon));
            let s = m.scale_factor.max(0.5);
            let pad12 = (12.0 * s).round() as i32;
            let pad24 = (24.0 * s).round() as i32;
            let dw = ((saved_i32(&saved, "deckWidth").unwrap_or(1220) as f64) * s).round() as i32;
            let dh = ((saved_i32(&saved, "deckHeight").unwrap_or(780) as f64) * s).round() as i32;
            let min_w = (780.0 * s).round() as i32;
            let min_h = (520.0 * s).round() as i32;
            let w = dw.clamp(min_w, (m.work_width - pad24).max(min_w));
            let h = dh.clamp(min_h, (m.work_height - pad24).max(min_h));
            let x = pref_x.clamp(m.work_x + pad12, (m.work_x + m.work_width - w - pad12).max(m.work_x + pad12));
            let y = pref_y.clamp(m.work_y + pad12, (m.work_y + m.work_height - h - pad12).max(m.work_y + pad12));
            if st.click_through {
                st.click_through = false;
                set_window_click_through(&win, false);
                let _ = app.emit("hud:click-through-changed", false);
            }
            (x, y, w, h)
        }
        HudMode::Bar => {
            let saved_pt = resolve_saved_point(
                &saved,
                "barPhysX",
                "barPhysY",
                "barX",
                "barY",
                "barMonitorId",
                "barMonitorIndex",
                cur_scale,
            );
            let m = saved_pt.as_ref().map(|(_, _, mon)| mon.clone()).unwrap_or(cur_mon);
            let s = m.scale_factor.max(0.5);
            let pad12 = (12.0 * s).round() as i32;
            let pad16 = (16.0 * s).round() as i32;
            let pad32 = (32.0 * s).round() as i32;
            let default_w = (m.work_width - pad32).max((640.0 * s).round() as i32);
            let bw = saved_i32(&saved, "barWidth")
                .map(|v| ((v as f64) * s).round() as i32)
                .unwrap_or(default_w);
            let bh = ((saved_i32(&saved, "barHeight").unwrap_or(68) as f64) * s).round() as i32;
            let min_w = (560.0 * s).round() as i32;
            let max_w = (m.work_width - pad16).max(min_w);
            let min_h = (52.0 * s).round() as i32;
            let max_h = (220.0 * s).round() as i32;
            let w = bw.clamp(min_w, max_w);
            let h = bh.clamp(min_h, max_h);
            let (pref_x, pref_y) = saved_pt
                .map(|(px, py, _)| (px, py))
                .unwrap_or((m.work_x + (m.work_width - w) / 2, m.work_y + pad12));
            let x = pref_x.clamp(m.work_x + 8, (m.work_x + m.work_width - w - 8).max(m.work_x + 8));
            let y = pref_y.clamp(m.work_y + 8, (m.work_y + m.work_height - h - 8).max(m.work_y + 8));
            (x, y, w, h)
        }
        HudMode::Mini => {
            let base = st.last_hud_pos.unwrap_or((cur_pos.x, cur_pos.y));
            let m = find_monitor_for_point(base.0 + 20, base.1 + 20);
            let s = m.scale_factor.max(0.5);
            let pad16 = (16.0 * s).round() as i32;
            let mw = ((saved_i32(&saved, "miniWidth").unwrap_or(236) as f64) * s).round() as i32;
            let mh = ((saved_i32(&saved, "miniHeight").unwrap_or(360) as f64) * s).round() as i32;
            let min_w = (200.0 * s).round() as i32;
            let max_w = (520.0 * s).round() as i32;
            let min_h = (220.0 * s).round() as i32;
            let max_h = (m.work_height - pad16).max(min_h);
            let w = mw.clamp(min_w, max_w.min((m.work_width - pad16).max(min_w)));
            let h = mh.clamp(min_h, max_h);
            let x = base.0.clamp(m.work_x, (m.work_x + m.work_width - w).max(m.work_x));
            let y = base.1.clamp(m.work_y, (m.work_y + m.work_height - h).max(m.work_y));
            (x, y, w, h)
        }
        HudMode::Hud => {
            let base = st.last_hud_pos.unwrap_or((cur_pos.x, cur_pos.y));
            let m = find_monitor_for_point(base.0 + 20, base.1 + 20);
            let s = m.scale_factor.max(0.5);
            let pad16 = (16.0 * s).round() as i32;
            let hw = ((saved_i32(&saved, "hudWidth").unwrap_or(412) as f64) * s).round() as i32;
            let hh = ((saved_i32(&saved, "hudHeight").unwrap_or(700) as f64) * s).round() as i32;
            let min_w = (280.0 * s).round() as i32;
            let max_w = (720.0 * s).round() as i32;
            let min_h = (360.0 * s).round() as i32;
            let max_h = (m.work_height - pad16).max(min_h);
            let w = hw.clamp(min_w, max_w.min((m.work_width - pad16).max(min_w)));
            let h = hh.clamp(min_h, max_h);
            let x = base.0.clamp(m.work_x, (m.work_x + m.work_width - w).max(m.work_x));
            let y = base.1.clamp(m.work_y, (m.work_y + m.work_height - h).max(m.work_y));
            (x, y, w, h)
        }
    };
    drop(st);

    // Clear stale HRGN before resizing so DWM never clips the expanding window to old bounds
    apply_rounded_corners(&win, true, 18);
    let cur_size = win.outer_size().ok();
    let _ = win.set_size(PhysicalSize::new(w as u32, h as u32));
    let _ = win.set_position(PhysicalPosition::new(x, y));
    if cur_size.map(|s| s.width as i32 == w && s.height as i32 == h).unwrap_or(false) {
        apply_rounded_corners_for_size(&win, w, h, 18);
    }
    append_diag_log(
        "info",
        "window",
        &format!("Mode -> {mode_str}"),
        Some(&json!({ "x": x, "y": y, "w": w, "h": h })),
    );
}

pub fn resize_hud(
    app: &AppHandle,
    state: &Mutex<WindowManagerState>,
    width_dip: f64,
    height_dip: f64,
    finalize: bool,
    x_dip: Option<f64>,
    y_dip: Option<f64>,
) -> bool {
    let Some(win) = app.get_webview_window("main") else {
        return false;
    };
    let mode = state.lock().unwrap().mode;
    let scale = win.scale_factor().unwrap_or(1.0);
    let cur_pos = win.outer_position().unwrap_or(PhysicalPosition::new(0, 0));
    let mon = find_monitor_for_point(cur_pos.x + 20, cur_pos.y + 20);
    let pad16 = (16.0 * scale).round() as i32;
    let (min_w, max_w, min_h, max_h) = match mode {
        HudMode::Deck => {
            let min_w = (780.0 * scale).round() as i32;
            let min_h = (520.0 * scale).round() as i32;
            (min_w, (mon.work_width - pad16).max(min_w), min_h, (mon.work_height - pad16).max(min_h))
        }
        HudMode::Bar => {
            let min_w = (560.0 * scale).round() as i32;
            (min_w, (mon.work_width - pad16).max(min_w), (52.0 * scale).round() as i32, (220.0 * scale).round() as i32)
        }
        HudMode::Mini => {
            let min_w = (200.0 * scale).round() as i32;
            let min_h = (220.0 * scale).round() as i32;
            (min_w, ((520.0 * scale).round() as i32).min((mon.work_width - pad16).max(min_w)), min_h, (mon.work_height - pad16).max(min_h))
        }
        HudMode::Hud => {
            let min_w = (280.0 * scale).round() as i32;
            let min_h = (360.0 * scale).round() as i32;
            (min_w, ((720.0 * scale).round() as i32).min((mon.work_width - pad16).max(min_w)), min_h, (mon.work_height - pad16).max(min_h))
        }
    };
    let w = ((width_dip * scale).round() as i32).clamp(min_w, max_w.max(min_w));
    let h = ((height_dip * scale).round() as i32).clamp(min_h, max_h.max(min_h));
    let target_x = x_dip.map(|v| (v * scale).round() as i32).unwrap_or(cur_pos.x);
    let target_y = y_dip.map(|v| (v * scale).round() as i32).unwrap_or(cur_pos.y);
    let x = target_x.clamp(mon.work_x, (mon.work_x + mon.work_width - w).max(mon.work_x));
    let y = target_y.clamp(mon.work_y, (mon.work_y + mon.work_height - h).max(mon.work_y));

    let _ = win.set_size(PhysicalSize::new(w as u32, h as u32));
    let _ = win.set_position(PhysicalPosition::new(x, y));
    apply_rounded_corners_for_size(&win, w, h, 18);
    if matches!(mode, HudMode::Hud | HudMode::Mini) {
        state.lock().unwrap().last_hud_pos = Some((x, y));
    }
    if finalize {
        let save_mon = find_monitor_for_point(x + 20, y + 20);
        let save_scale = save_mon.scale_factor.max(0.5);
        let dip_w = (w as f64 / save_scale).round() as i32;
        let dip_h = (h as f64 / save_scale).round() as i32;
        let dip_x = (x as f64 / save_scale).round() as i32;
        let dip_y = (y as f64 / save_scale).round() as i32;
        match mode {
            HudMode::Deck => patch_bounds(json!({
                "deckWidth": dip_w, "deckHeight": dip_h,
                "deckX": dip_x, "deckY": dip_y,
                "deckPhysX": x, "deckPhysY": y,
                "deckMonitorId": save_mon.id, "deckMonitorIndex": save_mon.index,
            })),
            HudMode::Bar => patch_bounds(json!({
                "barWidth": dip_w, "barHeight": dip_h,
                "barX": dip_x, "barY": dip_y,
                "barPhysX": x, "barPhysY": y,
                "barMonitorId": save_mon.id, "barMonitorIndex": save_mon.index,
            })),
            HudMode::Mini => patch_bounds(json!({
                "miniWidth": dip_w, "miniHeight": dip_h,
                "x": dip_x, "y": dip_y,
                "physX": x, "physY": y,
                "monitorId": save_mon.id, "monitorIndex": save_mon.index,
            })),
            HudMode::Hud => patch_bounds(json!({
                "hudWidth": dip_w, "hudHeight": dip_h,
                "x": dip_x, "y": dip_y,
                "physX": x, "physY": y,
                "monitorId": save_mon.id, "monitorIndex": save_mon.index,
            })),
        }
    }
    true
}

fn compute_toast_bounds(
    app: &AppHandle,
    state: &Mutex<WindowManagerState>,
    monitor_index: i32,
    height_px: i32,
    scale: f64,
) -> (i32, i32, i32, i32) {
    let mon = resolve_monitor(monitor_index);
    let safe_scale = scale.max(1.0);
    let aspect = (mon.width as f64) / (mon.height.max(1) as f64);
    let safe_w = if aspect > 1.85 {
        ((mon.height as f64) * (16.0 / 9.0)).round() as i32
    } else {
        mon.width
    };
    let safe_h = mon.height;
    let safe_x = if aspect > 1.85 {
        mon.x + (mon.width - safe_w) / 2
    } else {
        mon.x
    };
    let safe_y = mon.y;
    let safe_w_dip = (safe_w as f64) / safe_scale;
    let w_dip = (safe_w_dip * 0.27).round().clamp(300.0, 390.0);
    let w = (w_dip * safe_scale).round() as i32;
    let min_h = (44.0 * safe_scale).round() as i32;
    let max_h = (360.0 * safe_scale).round() as i32;
    let h = height_px.clamp(min_h, max_h);
    let margin = (8.0 * safe_scale).round() as i32;
    let button_center_x = (safe_x as f64) + (safe_w as f64) * 0.71;
    let x = (button_center_x - (w as f64) / 2.0)
        .round()
        .clamp((mon.work_x + margin) as f64, (mon.work_x + mon.work_width - w - margin).max(mon.work_x + margin) as f64) as i32;
    let mut y = (safe_y + (((safe_h as f64) * 0.04).round() as i32).max(margin)).max(mon.work_y + margin);

    // Clear Top Bar mode if it's on the same monitor
    let is_bar = state.lock().unwrap().mode == HudMode::Bar;
    if is_bar {
        if let Some(main_win) = app.get_webview_window("main") {
            if main_win.is_visible().unwrap_or(false) {
                if let (Ok(bp), Ok(bs)) = (main_win.outer_position(), main_win.outer_size()) {
                    let same = bp.x < mon.x + mon.width
                        && bp.x + (bs.width as i32) > mon.x
                        && bp.y < mon.y + mon.height
                        && bp.y + (bs.height as i32) > mon.y;
                    if same {
                        y = y.max(bp.y + (bs.height as i32) + (6.0 * safe_scale).round() as i32);
                    }
                }
            }
        }
    }
    (x, y, w, h)
}

pub fn init_toast_window(app: &AppHandle, state: &Mutex<WindowManagerState>) -> Option<WebviewWindow> {
    if let Some(existing) = app.get_webview_window("toast") {
        return Some(existing);
    }
    let mon_idx = state.lock().unwrap().last_toast_monitor;
    let win = WebviewWindowBuilder::new(app, "toast", WebviewUrl::App("index.html?window=toast".into()))
        .title("")
        .decorations(false)
        .transparent(false)
        .always_on_top(true)
        .resizable(false)
        .maximizable(false)
        .minimizable(false)
        .skip_taskbar(true)
        .shadow(false)
        .focused(false)
        .visible(false)
        .background_color(Color(5, 11, 16, 255))
        .inner_size(360.0, 140.0)
        .build()
        .ok()?;
    let scale = win.scale_factor().unwrap_or(1.0);
    let (last_h, capture_protected) = {
        let st = state.lock().unwrap();
        (st.last_toast_height, st.capture_protected)
    };
    let (x, y, w, h) = compute_toast_bounds(app, state, mon_idx, last_h, scale);
    set_window_topmost(&win, true);
    make_toast_non_activating(&win);
    set_window_opacity(&win, 0.96);
    set_window_capture_protection(&win, capture_protected);
    let _ = win.set_size(PhysicalSize::new(w as u32, h as u32));
    let _ = win.set_position(PhysicalPosition::new(x, y));
    apply_rounded_corners_for_size(&win, w, h, 16);
    let toast_for_ev = win.clone();
    win.on_window_event(move |ev| {
        if let tauri::WindowEvent::Resized(sz) = ev {
            if sz.width > 0 && sz.height > 0 {
                apply_rounded_corners_for_size(&toast_for_ev, sz.width as i32, sz.height as i32, 16);
            }
        }
    });
    Some(win)
}

pub fn show_card_toast(app: &AppHandle, state: &Mutex<WindowManagerState>, payload: Value, monitor_index: i32) -> bool {
    let has_card = payload.get("card").map(|v| !v.is_null()).unwrap_or(false);
    let has_flash = payload.get("flash").map(|v| !v.is_null()).unwrap_or(false);
    if !has_card && !has_flash {
        return hide_card_toast(app, state);
    }
    let (h, ready) = {
        let mut st = state.lock().unwrap();
        st.pending_toast_payload = Some(payload.clone());
        st.last_toast_monitor = monitor_index;
        (st.last_toast_height, st.toast_ready)
    };
    let Some(win) = init_toast_window(app, state) else {
        return false;
    };
    let scale = win.scale_factor().unwrap_or(1.0);
    let (x, y, w, hh) = compute_toast_bounds(app, state, monitor_index, h, scale);
    let _ = win.emit("toast:data", payload);
    if !ready {
        return true;
    }
    let cur_pos = win.outer_position().unwrap_or(PhysicalPosition::new(0, 0));
    let cur_size = win.outer_size().unwrap_or(PhysicalSize::new(0, 0));
    let moved_or_resized = cur_pos.x != x || cur_pos.y != y || cur_size.width as i32 != w || cur_size.height as i32 != hh;
    if moved_or_resized {
        apply_rounded_corners(&win, true, 16);
        let _ = win.set_size(PhysicalSize::new(w as u32, hh as u32));
        let _ = win.set_position(PhysicalPosition::new(x, y));
        apply_rounded_corners_for_size(&win, w, hh, 16);
    }
    let was_vis = win.is_visible().unwrap_or(false);
    if !was_vis {
        make_toast_non_activating(&win);
        show_window_no_activate(&win);
        apply_rounded_corners_for_size(&win, w, hh, 16);
    }
    true
}

pub fn mark_toast_ready(app: &AppHandle, state: &Mutex<WindowManagerState>) -> Option<Value> {
    let (payload, mon_idx, h) = {
        let mut st = state.lock().unwrap();
        st.toast_ready = true;
        (st.pending_toast_payload.clone(), st.last_toast_monitor, st.last_toast_height)
    };
    if payload.is_some() {
        if let Some(win) = app.get_webview_window("toast") {
            let scale = win.scale_factor().unwrap_or(1.0);
            let (x, y, w, hh) = compute_toast_bounds(app, state, mon_idx, h, scale);
            apply_rounded_corners(&win, true, 16);
            let _ = win.set_size(PhysicalSize::new(w as u32, hh as u32));
            let _ = win.set_position(PhysicalPosition::new(x, y));
            make_toast_non_activating(&win);
            show_window_no_activate(&win);
            apply_rounded_corners_for_size(&win, w, hh, 16);
        }
    }
    payload
}

pub fn resize_card_toast(app: &AppHandle, state: &Mutex<WindowManagerState>, height_dip: f64, monitor_index: i32) -> i32 {
    let Some(win) = app.get_webview_window("toast") else {
        return state.lock().unwrap().last_toast_height;
    };
    let scale = win.scale_factor().unwrap_or(1.0);
    let min_h = (44.0 * scale).round() as i32;
    let max_h = (360.0 * scale).round() as i32;
    let next_h = ((height_dip * scale).round() as i32).clamp(min_h, max_h);
    {
        let mut st = state.lock().unwrap();
        if (next_h - st.last_toast_height).abs() < 2 {
            return st.last_toast_height;
        }
        st.last_toast_height = next_h;
    }
    let (x, y, w, h) = compute_toast_bounds(app, state, monitor_index, next_h, scale);
    apply_rounded_corners(&win, true, 16);
    let _ = win.set_size(PhysicalSize::new(w as u32, h as u32));
    let _ = win.set_position(PhysicalPosition::new(x, y));
    apply_rounded_corners_for_size(&win, w, h, 16);
    next_h
}

pub fn hide_card_toast(app: &AppHandle, state: &Mutex<WindowManagerState>) -> bool {
    state.lock().unwrap().pending_toast_payload = None;
    if let Some(win) = app.get_webview_window("toast") {
        hide_window_direct(&win);
        let _ = win.emit("toast:data", json!({ "card": null, "flash": null }));
    }
    true
}

fn compute_buddy_bounds(app: &AppHandle, scale: f64) -> (i32, i32, i32, i32) {
    let saved = read_json_file(&bounds_file());
    let safe_scale = scale.max(1.0);
    let raw_w = saved_i32(&saved, "buddyWidth").unwrap_or(320).clamp(250, 720);
    let raw_h = saved_i32(&saved, "buddyHeight").unwrap_or(460).clamp(220, 1200);
    let w_phys = ((raw_w as f64) * safe_scale).round() as i32;
    let h_phys = ((raw_h as f64) * safe_scale).round() as i32;
    let min_w = (250.0 * safe_scale).round() as i32;
    let min_h = (220.0 * safe_scale).round() as i32;
    let pad12 = (12.0 * safe_scale).round() as i32;
    let pad16 = (16.0 * safe_scale).round() as i32;

    if let Some((sx_p, sy_p, mon)) = resolve_saved_point(
        &saved,
        "buddyPhysX",
        "buddyPhysY",
        "buddyX",
        "buddyY",
        "buddyMonitorId",
        "buddyMonitorIndex",
        safe_scale,
    ) {
        let m_scale = mon.scale_factor.max(1.0);
        let mw_phys = ((raw_w as f64) * m_scale).round() as i32;
        let mh_phys = ((raw_h as f64) * m_scale).round() as i32;
        let m_min_w = (250.0 * m_scale).round() as i32;
        let m_min_h = (220.0 * m_scale).round() as i32;
        let m_pad16 = (16.0 * m_scale).round() as i32;
        let cw = mw_phys.clamp(m_min_w, (mon.work_width - m_pad16).max(m_min_w));
        let ch = mh_phys.clamp(m_min_h, (mon.work_height - m_pad16).max(m_min_h));
        let cx = sx_p.clamp(mon.work_x, (mon.work_x + mon.work_width - cw).max(mon.work_x));
        let cy = sy_p.clamp(mon.work_y, (mon.work_y + mon.work_height - ch).max(mon.work_y));
        return (cx, cy, cw, ch);
    }

    let (anchor_x, anchor_y, anchor_w, mon) = if let Some(main_win) = app.get_webview_window("main") {
        let pos = main_win.outer_position().unwrap_or(PhysicalPosition::new(0, 0));
        let sz = main_win.outer_size().unwrap_or(PhysicalSize::new(412, 700));
        let m = find_monitor_for_point(pos.x + 20, pos.y + 20);
        (pos.x, pos.y, sz.width as i32, m)
    } else {
        let m = resolve_monitor(-1);
        (m.work_x + m.work_width - 440, m.work_y + 24, 412, m)
    };

    let cw = w_phys.clamp(min_w, (mon.work_width - pad16).max(min_w));
    let ch = h_phys.clamp(min_h, (mon.work_height - pad16).max(min_h));
    let left_candidate = anchor_x - cw - pad12;
    let preferred_x = if left_candidate >= mon.work_x + 8 {
        left_candidate
    } else {
        anchor_x + anchor_w + pad12
    };
    let cx = preferred_x.clamp(mon.work_x + 8, (mon.work_x + mon.work_width - cw - 8).max(mon.work_x + 8));
    let cy = anchor_y.clamp(mon.work_y + 8, (mon.work_y + mon.work_height - ch - 8).max(mon.work_y + 8));
    (cx, cy, cw, ch)
}

pub fn save_buddy_bounds(app: &AppHandle) {
    let Some(win) = app.get_webview_window("buddy") else {
        return;
    };
    if !win.is_visible().unwrap_or(false) {
        return;
    }
    if let (Ok(pos), Ok(sz)) = (win.outer_position(), win.outer_size()) {
        if sz.width >= 200 && sz.height >= 180 {
            let mon = find_monitor_for_point(pos.x + 20, pos.y + 20);
            let mon_scale = mon.scale_factor.max(0.5);
            let dip_x = (pos.x as f64 / mon_scale).round() as i32;
            let dip_y = (pos.y as f64 / mon_scale).round() as i32;
            let dip_w = (sz.width as f64 / mon_scale).round() as i32;
            let dip_h = (sz.height as f64 / mon_scale).round() as i32;
            patch_bounds(json!({
                "buddyX": dip_x,
                "buddyY": dip_y,
                "buddyPhysX": pos.x,
                "buddyPhysY": pos.y,
                "buddyMonitorId": mon.id,
                "buddyMonitorIndex": mon.index,
                "buddyWidth": dip_w,
                "buddyHeight": dip_h,
            }));
        }
    }
}

pub fn init_buddy_window(app: &AppHandle, _state: &Mutex<WindowManagerState>) -> Option<WebviewWindow> {
    if let Some(existing) = app.get_webview_window("buddy") {
        return Some(existing);
    }
    let win = WebviewWindowBuilder::new(app, "buddy", WebviewUrl::App("index.html?window=buddy".into()))
        .title("Droid Tycoon — Buddy")
        .decorations(false)
        .transparent(false)
        .always_on_top(true)
        .resizable(true)
        .maximizable(false)
        .minimizable(false)
        .skip_taskbar(true)
        .shadow(false)
        .focused(false)
        .visible(false)
        .background_color(Color(9, 13, 20, 255))
        .min_inner_size(250.0, 220.0)
        .inner_size(320.0, 460.0)
        .build()
        .ok()?;

    let scale = win.scale_factor().unwrap_or(1.0);
    let (x, y, w, h) = compute_buddy_bounds(app, scale);
    let capture_protected = _state.lock().unwrap().capture_protected;
    set_window_topmost(&win, true);
    set_window_capture_protection(&win, capture_protected);
    let _ = win.set_size(PhysicalSize::new(w as u32, h as u32));
    let _ = win.set_position(PhysicalPosition::new(x, y));
    apply_rounded_corners_for_size(&win, w, h, 18);

    let buddy_for_ev = win.clone();
    let app_for_ev = app.clone();
    win.on_window_event(move |ev| match ev {
        tauri::WindowEvent::Resized(sz) => {
            if sz.width > 0 && sz.height > 0 {
                apply_rounded_corners_for_size(&buddy_for_ev, sz.width as i32, sz.height as i32, 18);
            }
        }
        tauri::WindowEvent::CloseRequested { api, .. } => {
            api.prevent_close();
            save_buddy_bounds(&app_for_ev);
            hide_window_direct(&buddy_for_ev);
            let _ = app_for_ev.emit("hud:buddy-window-closed", ());
        }
        _ => {}
    });
    Some(win)
}

pub fn open_buddy_window(app: &AppHandle, state: &Mutex<WindowManagerState>, payload: Value) -> bool {
    {
        let mut st = state.lock().unwrap();
        st.pending_buddy_payload = Some(payload.clone());
    }
    let Some(win) = init_buddy_window(app, state) else {
        return false;
    };
    let was_vis = win.is_visible().unwrap_or(false);
    if !was_vis {
        let scale = win.scale_factor().unwrap_or(1.0);
        let (x, y, w, h) = compute_buddy_bounds(app, scale);
        apply_rounded_corners(&win, true, 18);
        let _ = win.set_size(PhysicalSize::new(w as u32, h as u32));
        let _ = win.set_position(PhysicalPosition::new(x, y));
        let _ = win.show();
        set_window_topmost(&win, true);
        apply_rounded_corners_for_size(&win, w, h, 18);
    }
    let _ = win.emit("buddy:data", payload);
    let _ = win.set_focus();
    true
}

pub fn update_buddy_window(app: &AppHandle, state: &Mutex<WindowManagerState>, payload: Value) -> bool {
    state.lock().unwrap().pending_buddy_payload = Some(payload.clone());
    if let Some(win) = app.get_webview_window("buddy") {
        let _ = win.emit("buddy:data", payload);
    }
    true
}

pub fn close_buddy_window(app: &AppHandle) -> bool {
    save_buddy_bounds(app);
    if let Some(win) = app.get_webview_window("buddy") {
        hide_window_direct(&win);
    }
    let _ = app.emit("hud:buddy-window-closed", ());
    true
}

pub fn resize_buddy_window(
    app: &AppHandle,
    width_dip: f64,
    height_dip: f64,
    finalize: bool,
    x_dip: Option<f64>,
    y_dip: Option<f64>,
) -> bool {
    let Some(win) = app.get_webview_window("buddy") else {
        return false;
    };
    let scale = win.scale_factor().unwrap_or(1.0).max(1.0);
    let cur_pos = win.outer_position().unwrap_or(PhysicalPosition::new(0, 0));
    let mon = find_monitor_for_point(cur_pos.x + 20, cur_pos.y + 20);
    let pad16 = (16.0 * scale).round() as i32;
    let min_w = (250.0 * scale).round() as i32;
    let min_h = (220.0 * scale).round() as i32;
    let max_w = ((720.0 * scale).round() as i32).min((mon.work_width - pad16).max(min_w));
    let max_h = (mon.work_height - pad16).max(min_h);
    let w = ((width_dip * scale).round() as i32).clamp(min_w, max_w.max(min_w));
    let h = ((height_dip * scale).round() as i32).clamp(min_h, max_h.max(min_h));
    let target_x = x_dip.map(|v| (v * scale).round() as i32).unwrap_or(cur_pos.x);
    let target_y = y_dip.map(|v| (v * scale).round() as i32).unwrap_or(cur_pos.y);
    let x = target_x.clamp(mon.work_x, (mon.work_x + mon.work_width - w).max(mon.work_x));
    let y = target_y.clamp(mon.work_y, (mon.work_y + mon.work_height - h).max(mon.work_y));

    let _ = win.set_size(PhysicalSize::new(w as u32, h as u32));
    let _ = win.set_position(PhysicalPosition::new(x, y));
    apply_rounded_corners_for_size(&win, w, h, 18);
    if finalize {
        let save_mon = find_monitor_for_point(x + 20, y + 20);
        let save_scale = save_mon.scale_factor.max(0.5);
        let dip_x = (x as f64 / save_scale).round() as i32;
        let dip_y = (y as f64 / save_scale).round() as i32;
        let dip_w = (w as f64 / save_scale).round() as i32;
        let dip_h = (h as f64 / save_scale).round() as i32;
        patch_bounds(json!({
            "buddyX": dip_x,
            "buddyY": dip_y,
            "buddyPhysX": x,
            "buddyPhysY": y,
            "buddyMonitorId": save_mon.id,
            "buddyMonitorIndex": save_mon.index,
            "buddyWidth": dip_w,
            "buddyHeight": dip_h,
        }));
    }
    true
}

pub fn mark_buddy_ready(app: &AppHandle, state: &Mutex<WindowManagerState>) -> Option<Value> {
    let mut st = state.lock().unwrap();
    st.buddy_ready = true;
    let payload = st.pending_buddy_payload.clone();
    drop(st);
    if let Some(win) = app.get_webview_window("buddy") {
        if win.is_visible().unwrap_or(false) {
            set_window_topmost(&win, true);
        }
    }
    payload
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_mon(index: usize, id: i64, x: i32, y: i32, w: i32, h: i32, scale: f64, primary: bool) -> MonitorInfo {
        MonitorInfo {
            index,
            id,
            label: format!("Display {}", index + 1),
            primary,
            x,
            y,
            width: w,
            height: h,
            work_x: x,
            work_y: y,
            work_width: w,
            work_height: h,
            scale_factor: scale,
        }
    }

    #[test]
    fn mixed_dpi_monitor_lookup_prefers_physical_bounds_then_saved_id_then_index() {
        let mons = vec![
            mk_mon(0, 101, 0, 0, 2560, 1440, 1.0, true),
            mk_mon(1, 202, 2560, 0, 1920, 1080, 1.5, false),
        ];
        // Physical point inside scaled secondary display matches display 1 even though scale != primary
        assert_eq!(resolve_monitor_for_phys_in(&mons, 2700, 100, Some(101), Some(0)).index, 1);
        // Off-screen point falls back to saved monitor id first, then index, then primary
        assert_eq!(resolve_monitor_for_phys_in(&mons, -5000, 0, Some(202), Some(0)).index, 1);
        assert_eq!(resolve_monitor_for_phys_in(&mons, -5000, 0, Some(999), Some(1)).index, 1);
        assert_eq!(resolve_monitor_for_phys_in(&mons, -5000, 0, None, None).index, 0);
    }
}
