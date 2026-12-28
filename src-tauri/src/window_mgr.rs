use tauri::WebviewWindow;

#[cfg(windows)]
use windows::Win32::Foundation::{HWND, RECT};
#[cfg(windows)]
use windows::Win32::Graphics::Gdi::{CreateRoundRectRgn, SetWindowRgn};
#[cfg(windows)]
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowLongW, GetWindowRect, SetWindowLongW, SetWindowPos, ShowWindow, GWL_EXSTYLE,
    HWND_NOTOPMOST, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW,
    SW_SHOWNOACTIVATE, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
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
}

impl Default for WindowManagerState {
    fn default() -> Self {
        Self {
            mode: HudMode::Hud,
            click_through: true,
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
