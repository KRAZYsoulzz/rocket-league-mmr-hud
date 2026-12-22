use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, AtomicU64, Ordering};
use std::sync::{mpsc, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Manager};

#[cfg(windows)]
use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
#[cfg(windows)]
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetForegroundWindow, GetMessageW, PostThreadMessageW,
    SetWindowsHookExW, TranslateMessage, UnhookWindowsHookEx, HHOOK, KBDLLHOOKSTRUCT, MSG,
    WH_KEYBOARD_LL, WM_KEYDOWN, WM_QUIT, WM_SYSKEYDOWN,
};

const VK_TAB: u32 = 0x09;
const VK_F8: u32 = 0x77;
const VK_F9: u32 = 0x78;
const VK_F10: u32 = 0x79;

static HK_LOCK_VK: AtomicU32 = AtomicU32::new(VK_F8);
static HK_REALIGN_VK: AtomicU32 = AtomicU32::new(VK_F9);
static HK_DECK_VK: AtomicU32 = AtomicU32::new(VK_F10);
static HOOK_PAUSED: AtomicBool = AtomicBool::new(false);

pub fn key_name_to_vk(name: &str) -> Option<u32> {
    match name.trim().to_ascii_uppercase().as_str() {
        "F1" => Some(0x70),
        "F2" => Some(0x71),
        "F3" => Some(0x72),
        "F4" => Some(0x73),
        "F5" => Some(0x74),
        "F6" => Some(0x75),
        "F7" => Some(0x76),
        "F8" => Some(0x77),
        "F9" => Some(0x78),
        "F10" => Some(0x79),
        "F11" => Some(0x7A),
        "F12" => Some(0x7B),
        "INSERT" => Some(0x2D),
        "DELETE" => Some(0x2E),
        "HOME" => Some(0x24),
        "END" => Some(0x23),
        "PAGEUP" | "PGUP" => Some(0x21),
        "PAGEDOWN" | "PGDN" => Some(0x22),
        "PAUSE" => Some(0x13),
        "BACKQUOTE" | "`" | "~" => Some(0xC0),
        "NUMPAD0" => Some(0x60),
        "NUMPAD1" => Some(0x61),
        "NUMPAD2" => Some(0x62),
        "NUMPAD3" => Some(0x63),
        "NUMPAD4" => Some(0x64),
        "NUMPAD5" => Some(0x65),
        "NUMPAD6" => Some(0x66),
        "NUMPAD7" => Some(0x67),
        "NUMPAD8" => Some(0x68),
        "NUMPAD9" => Some(0x69),
        "NUMPADMULTIPLY" => Some(0x6A),
        "NUMPADADD" => Some(0x6B),
        "NUMPADSUBTRACT" => Some(0x6D),
        "NUMPADDECIMAL" => Some(0x6E),
        "NUMPADDIVIDE" => Some(0x6F),
        _ => None,
    }
}

pub fn set_hotkeys(lock: &str, realign: &str, deck: &str) {
    if let Some(vk) = key_name_to_vk(lock) {
        HK_LOCK_VK.store(vk, Ordering::Relaxed);
    }
    if let Some(vk) = key_name_to_vk(realign) {
        HK_REALIGN_VK.store(vk, Ordering::Relaxed);
    }
    if let Some(vk) = key_name_to_vk(deck) {
        HK_DECK_VK.store(vk, Ordering::Relaxed);
    }
}

pub fn set_hotkeys_paused(paused: bool) {
    HOOK_PAUSED.store(paused, Ordering::Relaxed);
}

pub fn is_hotkeys_paused() -> bool {
    HOOK_PAUSED.load(Ordering::Relaxed)
}

enum HookEvent {
    Hotkey(&'static str),
    TabScoreboard,
}

static HOOK_APP: OnceLock<AppHandle> = OnceLock::new();
static HOOK_TX: OnceLock<mpsc::SyncSender<HookEvent>> = OnceLock::new();
static HOOK_RUNNING: AtomicBool = AtomicBool::new(false);
static HOOK_THREAD_ID: AtomicU32 = AtomicU32::new(0);
static LAST_FG_HWND: AtomicIsize = AtomicIsize::new(0);
static LAST_FG_IS_RL: AtomicBool = AtomicBool::new(false);
static LAST_FG_CHECK_MS: AtomicU64 = AtomicU64::new(0);
static LAST_TAB_MS: AtomicU64 = AtomicU64::new(0);

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(windows)]
fn is_rl_foreground() -> bool {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.0.is_null() {
            return false;
        }
        let raw = fg.0 as isize;
        let now = now_ms();
        if raw == LAST_FG_HWND.load(Ordering::Relaxed)
            && now.saturating_sub(LAST_FG_CHECK_MS.load(Ordering::Relaxed)) < 450
        {
            return LAST_FG_IS_RL.load(Ordering::Relaxed);
        }
        let is_rl = crate::capture::is_fortnite_hwnd(fg);
        LAST_FG_HWND.store(raw, Ordering::Relaxed);
        LAST_FG_IS_RL.store(is_rl, Ordering::Relaxed);
        LAST_FG_CHECK_MS.store(now, Ordering::Relaxed);
        is_rl
    }
}

#[cfg(not(windows))]
fn is_rl_foreground() -> bool {
    false
}

#[cfg(windows)]
unsafe extern "system" fn keyboard_hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 {
        let msg = wparam.0 as u32;
        if msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN {
            let info = &*(lparam.0 as *const KBDLLHOOKSTRUCT);
            let vk = info.vkCode;
            if let Some(tx) = HOOK_TX.get() {
                if !HOOK_PAUSED.load(Ordering::Relaxed) {
                    if vk == HK_LOCK_VK.load(Ordering::Relaxed) {
                        let _ = tx.try_send(HookEvent::Hotkey("F8"));
                    } else if vk == HK_REALIGN_VK.load(Ordering::Relaxed) {
                        let _ = tx.try_send(HookEvent::Hotkey("F9"));
                    } else if vk == HK_DECK_VK.load(Ordering::Relaxed) {
                        let _ = tx.try_send(HookEvent::Hotkey("F10"));
                    }
                }
                if vk == VK_TAB {
                    let now = now_ms();
                    let prev = LAST_TAB_MS.load(Ordering::Relaxed);
                    if now.saturating_sub(prev) > 350 && is_rl_foreground() {
                        LAST_TAB_MS.store(now, Ordering::Relaxed);
                        let _ = tx.try_send(HookEvent::TabScoreboard);
                    }
                }
            }
        }
    }
    CallNextHookEx(HHOOK::default(), code, wparam, lparam)
}

pub fn start_input_hooks(app: AppHandle) -> bool {
    if HOOK_RUNNING.swap(true, Ordering::SeqCst) {
        return true;
    }
    let _ = HOOK_APP.set(app.clone());
    let (tx, rx) = mpsc::sync_channel::<HookEvent>(64);
    let _ = HOOK_TX.set(tx);

    std::thread::Builder::new()
        .name("rl-hook-dispatch".into())
        .spawn(move || {
            for ev in rx {
                if !HOOK_RUNNING.load(Ordering::Relaxed) {
                    break;
                }
                match ev {
                    HookEvent::Hotkey(k) => {
                        crate::trigger_hotkey(&app, k);
                    }
                    HookEvent::TabScoreboard => {
                        if let Some(st) = app.try_state::<crate::AppState>() {
                            st.watcher.notify_scoreboard_hint(140);
                        }
                    }
                }
            }
        })
        .ok();

    #[cfg(windows)]
    {
        std::thread::Builder::new()
            .name("rl-win32-hooks".into())
            .spawn(|| unsafe {
                let tid = windows::Win32::System::Threading::GetCurrentThreadId();
                HOOK_THREAD_ID.store(tid, Ordering::SeqCst);
                let hhook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_hook_proc), None, 0);
                let Ok(hook) = hhook else {
                    HOOK_RUNNING.store(false, Ordering::SeqCst);
                    return;
                };
                let mut msg = MSG::default();
                while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                    if msg.message == WM_QUIT {
                        break;
                    }
                }
                let _ = UnhookWindowsHookEx(hook);
                HOOK_RUNNING.store(false, Ordering::SeqCst);
            })
            .ok();
    }

    true
}

pub fn stop_input_hooks() {
    if !HOOK_RUNNING.swap(false, Ordering::SeqCst) {
        return;
    }
    #[cfg(windows)]
    unsafe {
        let tid = HOOK_THREAD_ID.swap(0, Ordering::SeqCst);
        if tid != 0 {
            let _ = PostThreadMessageW(tid, WM_QUIT, WPARAM(0), LPARAM(0));
        }
    }
}
