use serde::Serialize;
use serde_json::Value;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_LOG_BYTES: u64 = 2 * 1024 * 1024;

static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// App data directory under %APPDATA%\rocket-league-mmr-hud
pub fn data_dir() -> PathBuf {
    #[cfg(test)]
    {
        let dir = std::env::temp_dir()
            .join(format!("rocket-league-mmr-hud-test-{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        return dir;
    }
    #[cfg(not(test))]
    {
        if let Ok(appdata) = std::env::var("APPDATA") {
            let dir = PathBuf::from(appdata).join("rocket-league-mmr-hud");
            let _ = fs::create_dir_all(&dir);
            return dir;
        }
        let dir = std::env::temp_dir().join("rocket-league-mmr-hud");
        let _ = fs::create_dir_all(&dir);
        dir
    }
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

pub fn logs_dir() -> PathBuf {
    let dir = data_dir().join("logs");
    let _ = fs::create_dir_all(&dir);
    dir
}

pub fn diag_log_file() -> PathBuf {
    logs_dir().join("diagnostic.log")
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_dir_is_isolated_from_real_appdata_in_tests() {
        let dir = data_dir();
        assert!(
            dir.starts_with(std::env::temp_dir()),
            "expected test data_dir {} to live under temp_dir {}",
            dir.display(),
            std::env::temp_dir().display()
        );
        if let Ok(appdata) = std::env::var("APPDATA") {
            let real_dir = PathBuf::from(appdata).join("rocket-league-mmr-hud");
            assert_ne!(
                dir, real_dir,
                "tests must never resolve to real %APPDATA% data directory"
            );
        }
    }
}
