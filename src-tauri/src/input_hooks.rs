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
                match vk {
                    VK_F8 => {
                        let _ = tx.try_send(HookEvent::Hotkey("F8"));
                    }
                    VK_F9 => {
                        let _ = tx.try_send(HookEvent::Hotkey("F9"));
                    }
                    VK_F10 => {
                        let _ = tx.try_send(HookEvent::Hotkey("F10"));
                    }
                    VK_TAB => {
                        let now = now_ms();
                        let prev = LAST_TAB_MS.load(Ordering::Relaxed);
                        if now.saturating_sub(prev) > 350 && is_rl_foreground() {
                            LAST_TAB_MS.store(now, Ordering::Relaxed);
                            let _ = tx.try_send(HookEvent::TabScoreboard);
                        }
                    }
                    _ => {}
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
