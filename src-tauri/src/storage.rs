use serde::Serialize;
use serde_json::{json, Value};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const MAX_LOG_BYTES: u64 = 2 * 1024 * 1024;
const BOUNDS_DEBOUNCE: Duration = Duration::from_millis(250);

static TMP_SEQ: AtomicU64 = AtomicU64::new(0);
static BOUNDS_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
static PENDING_BOUNDS: OnceLock<Mutex<Option<(Value, Instant)>>> = OnceLock::new();
static BOUNDS_FLUSHER_STARTED: OnceLock<()> = OnceLock::new();

fn bounds_lock() -> &'static Mutex<()> {
    BOUNDS_LOCK.get_or_init(|| Mutex::new(()))
}

fn pending_bounds() -> &'static Mutex<Option<(Value, Instant)>> {
    PENDING_BOUNDS.get_or_init(|| Mutex::new(None))
}

/// App data directory under %APPDATA%\rocket-league-mmr-hud
pub fn data_dir() -> PathBuf {
    if let Ok(appdata) = std::env::var("APPDATA") {
        let dir = PathBuf::from(appdata).join("rocket-league-mmr-hud");
        let _ = fs::create_dir_all(&dir);
        return dir;
    }
    let dir = std::env::temp_dir().join("rocket-league-mmr-hud");
    let _ = fs::create_dir_all(&dir);
    dir
}

pub fn state_file() -> PathBuf {
    data_dir().join("rl-mmr-state.json")
}

pub fn mmr_cache_file() -> PathBuf {
    data_dir().join("mmr-cache.json")
}

pub fn player_peaks_file() -> PathBuf {
    data_dir().join("player-peaks.json")
}

pub fn known_players_file() -> PathBuf {
    data_dir().join("known-players.json")
}

pub fn bounds_file() -> PathBuf {
    data_dir().join("window-bounds.json")
}

pub fn templates_file() -> PathBuf {
    data_dir().join("anchor-templates.json")
}

pub fn logs_dir() -> PathBuf {
    let dir = data_dir().join("logs");
    let _ = fs::create_dir_all(&dir);
    dir
}

pub fn diag_log_file() -> PathBuf {
    logs_dir().join("diagnostic.log")
}

pub fn bug_reports_dir() -> PathBuf {
    let dir = data_dir().join("bug-reports");
    let _ = fs::create_dir_all(&dir);
    dir
}

pub fn read_json_file(path: &PathBuf) -> Option<Value> {
    let text = fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

pub fn write_json_atomic<T: Serialize + ?Sized>(path: &Path, value: &T) -> bool {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let Ok(serialized) = serde_json::to_string(value) else {
        return false;
    };
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let tmp = path.with_extension(format!("json.{pid}.{seq}.tmp"));
    if fs::write(&tmp, &serialized).is_ok() {
        if fs::rename(&tmp, path).is_ok() {
            return true;
        }
        let _ = fs::remove_file(&tmp);
    }
    fs::write(path, serialized).is_ok()
}

pub fn patch_bounds(patch: Value) {
    let _guard = bounds_lock().lock().unwrap_or_else(|e| e.into_inner());
    let mut cur = read_json_file(&bounds_file()).unwrap_or_else(|| json!({}));
    if let (Some(dst), Some(src)) = (cur.as_object_mut(), patch.as_object()) {
        for (k, v) in src {
            dst.insert(k.clone(), v.clone());
        }
    }
    let _ = write_json_atomic(&bounds_file(), &cur);
}

fn merge_json_object(target: &mut Value, patch: Value) {
    if let (Some(dst), Some(src)) = (target.as_object_mut(), patch.as_object()) {
        for (k, v) in src {
            dst.insert(k.clone(), v.clone());
        }
    }
}

pub fn patch_bounds_debounced(patch: Value) {
    {
        let mut pending = pending_bounds().lock().unwrap_or_else(|e| e.into_inner());
        let deadline = Instant::now() + BOUNDS_DEBOUNCE;
        match pending.as_mut() {
            Some((existing, ts)) => {
                merge_json_object(existing, patch);
                *ts = deadline;
            }
            None => {
                *pending = Some((patch, deadline));
            }
        }
    }
    BOUNDS_FLUSHER_STARTED.get_or_init(|| {
        std::thread::Builder::new()
            .name("bounds-flusher".into())
            .spawn(|| loop {
                std::thread::sleep(Duration::from_millis(80));
                let due = {
                    let mut pending = pending_bounds().lock().unwrap_or_else(|e| e.into_inner());
                    match pending.as_ref() {
                        Some((_, ts)) if Instant::now() >= *ts => pending.take().map(|(v, _)| v),
                        _ => None,
                    }
                };
                if let Some(patch) = due {
                    patch_bounds(patch);
                }
            })
            .ok();
    });
}

pub fn flush_pending_bounds() {
    let pending_patch = {
        let mut pending = pending_bounds().lock().unwrap_or_else(|e| e.into_inner());
        pending.take().map(|(v, _)| v)
    };
    if let Some(patch) = pending_patch {
        patch_bounds(patch);
    }
}

fn now_iso_utc() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    // Compact ISO-like timestamp (epoch-based UTC without pulling chrono)
    let ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.subsec_millis())
        .unwrap_or(0);
    format!("{secs}.{ms:03}Z")
}

pub fn append_diag_log(level: &str, category: &str, message: &str, data: Option<&Value>) {
    let log_path = diag_log_file();
    if let Ok(meta) = fs::metadata(&log_path) {
        if meta.len() > MAX_LOG_BYTES {
            let rotated = logs_dir().join("diagnostic.log.1");
            let _ = fs::remove_file(&rotated);
            let _ = fs::rename(&log_path, &rotated);
        }
    }
    let suffix = data
        .and_then(|d| serde_json::to_string(d).ok())
        .map(|s| format!(" {s}"))
        .unwrap_or_default();
    let line = format!(
        "[{}] [{}] [{}] {}{}\n",
        now_iso_utc(),
        level.to_uppercase(),
        category,
        message,
        suffix
    );
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&log_path) {
        let _ = file.write_all(line.as_bytes());
    }
}

pub fn export_bug_report(bundle: &Value) -> Result<(String, String), String> {
    let dir = bug_reports_dir();
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let file_path = dir.join(format!("bug-report-{ts}.json"));
    let pretty = serde_json::to_string_pretty(bundle).map_err(|e| e.to_string())?;
    fs::write(&file_path, pretty).map_err(|e| e.to_string())?;
    Ok((
        file_path.to_string_lossy().to_string(),
        dir.to_string_lossy().to_string(),
    ))
}
