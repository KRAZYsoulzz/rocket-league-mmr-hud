use crate::scoreboard::PlaylistKey;
use crate::storage::{data_dir, read_json_file, write_json_atomic};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistRecord {
    pub wins: u32,
    pub losses: u32,
    /// Positive = win streak, negative = loss streak
    pub streak: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionState {
    pub started_at_sec: u64,
    pub last_result_at_sec: u64,
    pub records: HashMap<String, PlaylistRecord>,
}

impl Default for SessionState {
    fn default() -> Self {
        Self {
            started_at_sec: now_sec(),
            last_result_at_sec: 0,
            records: HashMap::new(),
        }
    }
}

fn now_sec() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn session_file() -> PathBuf {
    data_dir().join("session-record.json")
}

pub fn load_session() -> SessionState {
    read_json_file(&session_file())
        .and_then(|v| serde_json::from_value::<SessionState>(v).ok())
        .unwrap_or_default()
}

pub fn save_session(state: &SessionState) {
    if let Ok(val) = serde_json::to_value(state) {
        let _ = write_json_atomic(&session_file(), &val);
    }
}

fn playlist_id(playlist: PlaylistKey) -> &'static str {
    match playlist {
        PlaylistKey::Ranked1v1 => "ranked_1v1",
        PlaylistKey::Ranked2v2 => "ranked_2v2",
        PlaylistKey::Ranked3v3 => "ranked_3v3",
        PlaylistKey::Rumble => "rumble",
        PlaylistKey::Dropshot => "dropshot",
        PlaylistKey::Hoops => "hoops",
        PlaylistKey::SnowDay => "snow_day",
        PlaylistKey::Tournament => "tournament",
        PlaylistKey::Casual => "casual",
        PlaylistKey::Unknown => "unknown",
    }
}

pub fn record_match_result(
    state: &mut SessionState,
    playlist: PlaylistKey,
    won: bool,
    enforce_cooldown: bool,
) -> bool {
    let now = now_sec();
    if enforce_cooldown && now.saturating_sub(state.last_result_at_sec) < 25 {
        return false;
    }

    let key = playlist_id(playlist).to_string();
    let entry = state.records.entry(key).or_default();
    if won {
        entry.wins = entry.wins.saturating_add(1);
        entry.streak = if entry.streak >= 0 { entry.streak + 1 } else { 1 };
    } else {
        entry.losses = entry.losses.saturating_add(1);
        entry.streak = if entry.streak <= 0 { entry.streak - 1 } else { -1 };
    }
    state.last_result_at_sec = now;
    save_session(state);
    true
}

pub fn reset_session(state: &mut SessionState) {
    *state = SessionState::default();
    save_session(state);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracks_wins_losses_and_streaks_per_mode() {
        let mut s = SessionState::default();
        assert!(record_match_result(&mut s, PlaylistKey::Ranked2v2, true, false));
        assert!(record_match_result(&mut s, PlaylistKey::Ranked2v2, true, false));
        assert!(record_match_result(&mut s, PlaylistKey::Ranked2v2, false, false));
        assert!(record_match_result(&mut s, PlaylistKey::Hoops, true, false));

        let r2 = s.records.get("ranked_2v2").unwrap();
        assert_eq!(r2.wins, 2);
        assert_eq!(r2.losses, 1);
        assert_eq!(r2.streak, -1);

        let rh = s.records.get("hoops").unwrap();
        assert_eq!(rh.wins, 1);
        assert_eq!(rh.losses, 0);
        assert_eq!(rh.streak, 1);
    }

    #[test]
    fn enforces_duplicate_result_cooldown() {
        let mut s = SessionState::default();
        assert!(record_match_result(&mut s, PlaylistKey::Ranked3v3, true, true));
        assert!(!record_match_result(&mut s, PlaylistKey::Ranked3v3, true, true));
    }
}
