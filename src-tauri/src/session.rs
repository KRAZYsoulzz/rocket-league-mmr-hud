use crate::scoreboard::PlaylistKey;
#[cfg(not(test))]
use crate::storage::write_json_atomic;
use crate::storage::{data_dir, read_json_file};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_RECORDED_GUIDS: usize = 200;
const MAX_RECENT_MATCHES: usize = 100;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistRecord {
    pub wins: u32,
    pub losses: u32,
    /// Positive = win streak, negative = loss streak
    pub streak: i32,
    #[serde(default)]
    pub start_mmr: Option<i32>,
    #[serde(default)]
    pub current_mmr: Option<i32>,
    #[serde(default)]
    pub mmr_delta: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MatchPlayerStats {
    pub name: String,
    #[serde(default)]
    pub primary_id: Option<String>,
    #[serde(default)]
    pub platform: Option<String>,
    /// "blue" = local player's team, "orange" = opposing team
    pub team: String,
    #[serde(default)]
    pub is_local: bool,
    pub score: i32,
    pub goals: i32,
    pub assists: i32,
    pub saves: i32,
    pub shots: i32,
    #[serde(default)]
    pub demos: i32,
    #[serde(default)]
    pub touches: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionMatchSummary {
    pub match_guid: Option<String>,
    pub playlist: PlaylistKey,
    pub won: bool,
    pub my_score: Option<i32>,
    pub opp_score: Option<i32>,
    pub arena: Option<String>,
    pub overtime: bool,
    pub ended_at_sec: u64,
    #[serde(default)]
    pub mmr_delta: Option<i32>,
    #[serde(default)]
    pub players: Vec<MatchPlayerStats>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionState {
    pub started_at_sec: u64,
    pub last_result_at_sec: u64,
    pub records: HashMap<String, PlaylistRecord>,
    #[serde(default)]
    pub recorded_match_guids: Vec<String>,
    #[serde(default)]
    pub recent_matches: Vec<SessionMatchSummary>,
}

impl Default for SessionState {
    fn default() -> Self {
        Self {
            started_at_sec: now_sec(),
            last_result_at_sec: 0,
            records: HashMap::new(),
            recorded_match_guids: Vec::new(),
            recent_matches: Vec::new(),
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
    #[cfg(test)]
    {
        let _ = state;
        return;
    }
    #[cfg(not(test))]
    if let Ok(val) = serde_json::to_value(state) {
        let _ = write_json_atomic(&session_file(), &val);
    }
}

pub fn playlist_id_key(playlist: PlaylistKey) -> &'static str {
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

/// Records a match outcome with strict MatchGuid deduplication (and optional cooldown for OCR fallback).
#[allow(clippy::too_many_arguments)]
pub fn record_match_result_detailed(
    state: &mut SessionState,
    playlist: PlaylistKey,
    won: bool,
    match_guid: Option<&str>,
    my_score: Option<i32>,
    opp_score: Option<i32>,
    arena: Option<&str>,
    overtime: bool,
    players: Vec<MatchPlayerStats>,
    enforce_cooldown: bool,
) -> bool {
    let clean_guid = match_guid.map(str::trim).filter(|g| !g.is_empty());
    if let Some(guid) = clean_guid {
        if state
            .recorded_match_guids
            .iter()
            .any(|g| g.eq_ignore_ascii_case(guid))
        {
            return false;
        }
    }

    let now = now_sec();
    if enforce_cooldown && clean_guid.is_none() && now.saturating_sub(state.last_result_at_sec) < 40 {
        return false;
    }

    let key = playlist_id_key(playlist).to_string();
    let entry = state.records.entry(key).or_default();
    if won {
        entry.wins = entry.wins.saturating_add(1);
        entry.streak = if entry.streak >= 0 { entry.streak + 1 } else { 1 };
    } else {
        entry.losses = entry.losses.saturating_add(1);
        entry.streak = if entry.streak <= 0 { entry.streak - 1 } else { -1 };
    }

    if let Some(guid) = clean_guid {
        state.recorded_match_guids.push(guid.to_string());
        if state.recorded_match_guids.len() > MAX_RECORDED_GUIDS {
            let excess = state.recorded_match_guids.len() - MAX_RECORDED_GUIDS;
            state.recorded_match_guids.drain(..excess);
        }
    }

    state.recent_matches.insert(
        0,
        SessionMatchSummary {
            match_guid: clean_guid.map(|s| s.to_string()),
            playlist,
            won,
            my_score,
            opp_score,
            arena: arena.map(str::trim).filter(|s| !s.is_empty()).map(|s| s.to_string()),
            overtime,
            ended_at_sec: now,
            mmr_delta: None,
            players,
        },
    );
    if state.recent_matches.len() > MAX_RECENT_MATCHES {
        state.recent_matches.truncate(MAX_RECENT_MATCHES);
    }

    state.last_result_at_sec = now;
    save_session(state);
    true
}

pub fn record_match_result(
    state: &mut SessionState,
    playlist: PlaylistKey,
    won: bool,
    enforce_cooldown: bool,
) -> bool {
    record_match_result_detailed(
        state,
        playlist,
        won,
        None,
        None,
        None,
        None,
        false,
        Vec::new(),
        enforce_cooldown,
    )
}

/// Manual adjustment (+1 or -1 wins/losses) from the F10 Breakdown Record tab.
pub fn adjust_playlist_record(
    state: &mut SessionState,
    playlist: PlaylistKey,
    delta_wins: i32,
    delta_losses: i32,
) {
    let key = playlist_id_key(playlist).to_string();
    let entry = state.records.entry(key).or_default();
    if delta_wins > 0 {
        entry.wins = entry.wins.saturating_add(delta_wins as u32);
        entry.streak = if entry.streak >= 0 {
            entry.streak + delta_wins
        } else {
            delta_wins
        };
    } else if delta_wins < 0 {
        entry.wins = entry.wins.saturating_sub((-delta_wins) as u32);
        if entry.streak > 0 {
            entry.streak = (entry.streak + delta_wins).max(0);
        }
    }
    if delta_losses > 0 {
        entry.losses = entry.losses.saturating_add(delta_losses as u32);
        entry.streak = if entry.streak <= 0 {
            entry.streak - delta_losses
        } else {
            -delta_losses
        };
    } else if delta_losses < 0 {
        entry.losses = entry.losses.saturating_sub((-delta_losses) as u32);
        if entry.streak < 0 {
            entry.streak = (entry.streak - delta_losses).min(0);
        }
    }
    save_session(state);
}

pub fn update_session_playlist_mmr(
    state: &mut SessionState,
    playlist: PlaylistKey,
    new_mmr: i32,
    match_guid: Option<&str>,
    prev_match_mmr: Option<i32>,
) -> bool {
    if playlist == PlaylistKey::Unknown {
        return false;
    }
    let key = playlist_id_key(playlist).to_string();
    let entry = state.records.entry(key).or_default();
    let baseline = match entry.start_mmr {
        Some(s) => s,
        None => {
            let init = prev_match_mmr.unwrap_or(new_mmr);
            entry.start_mmr = Some(init);
            init
        }
    };
    let next_delta = new_mmr - baseline;
    let mut changed = entry.current_mmr != Some(new_mmr) || entry.mmr_delta != next_delta;
    entry.current_mmr = Some(new_mmr);
    entry.mmr_delta = next_delta;

    if let (Some(guid), Some(prev)) = (
        match_guid.map(str::trim).filter(|g| !g.is_empty()),
        prev_match_mmr,
    ) {
        let m_delta = new_mmr - prev;
        if let Some(m) = state.recent_matches.iter_mut().find(|m| {
            m.match_guid
                .as_deref()
                .map(|g| g.eq_ignore_ascii_case(guid))
                .unwrap_or(false)
        }) {
            if m.mmr_delta != Some(m_delta) {
                m.mmr_delta = Some(m_delta);
                changed = true;
            }
        }
    }

    if changed {
        save_session(state);
    }
    changed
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
    fn deduplicates_by_match_guid() {
        let mut s = SessionState::default();
        assert!(record_match_result_detailed(
            &mut s,
            PlaylistKey::Ranked2v2,
            true,
            Some("GUID-ABC-123"),
            Some(3),
            Some(1),
            Some("Mannfield"),
            false,
            vec![MatchPlayerStats {
                name: "Soulzz".into(),
                primary_id: Some("Steam|76561198025202947|0".into()),
                platform: Some("steam".into()),
                team: "blue".into(),
                is_local: true,
                score: 520,
                goals: 2,
                assists: 1,
                saves: 2,
                shots: 4,
                demos: 1,
                touches: 29,
            }],
            true
        ));
        assert!(!record_match_result_detailed(
            &mut s,
            PlaylistKey::Ranked2v2,
            true,
            Some("GUID-ABC-123"),
            Some(3),
            Some(1),
            Some("Mannfield"),
            false,
            Vec::new(),
            true
        ));
        assert_eq!(s.records["ranked_2v2"].wins, 1);
        assert_eq!(s.recent_matches.len(), 1);
        assert_eq!(s.recent_matches[0].players.len(), 1);
        assert_eq!(s.recent_matches[0].players[0].goals, 2);
    }

    #[test]
    fn supports_manual_adjustments() {
        let mut s = SessionState::default();
        adjust_playlist_record(&mut s, PlaylistKey::Ranked3v3, 2, 0);
        adjust_playlist_record(&mut s, PlaylistKey::Ranked3v3, -1, 1);
        let r3 = &s.records["ranked_3v3"];
        assert_eq!(r3.wins, 1);
        assert_eq!(r3.losses, 1);
        assert_eq!(r3.streak, -1);
    }

    #[test]
    fn tracks_session_and_per_match_mmr_deltas() {
        let mut s = SessionState::default();
        assert!(record_match_result_detailed(
            &mut s,
            PlaylistKey::Ranked2v2,
            true,
            Some("GUID-MMR-1"),
            Some(3),
            Some(1),
            Some("Mannfield"),
            false,
            Vec::new(),
            false
        ));
        assert!(update_session_playlist_mmr(
            &mut s,
            PlaylistKey::Ranked2v2,
            1209,
            Some("GUID-MMR-1"),
            Some(1200)
        ));
        assert_eq!(s.records["ranked_2v2"].start_mmr, Some(1200));
        assert_eq!(s.records["ranked_2v2"].current_mmr, Some(1209));
        assert_eq!(s.records["ranked_2v2"].mmr_delta, 9);
        assert_eq!(s.recent_matches[0].mmr_delta, Some(9));

        assert!(record_match_result_detailed(
            &mut s,
            PlaylistKey::Ranked2v2,
            false,
            Some("GUID-MMR-2"),
            Some(1),
            Some(2),
            Some("DFH"),
            false,
            Vec::new(),
            false
        ));
        assert!(update_session_playlist_mmr(
            &mut s,
            PlaylistKey::Ranked2v2,
            1201,
            Some("GUID-MMR-2"),
            Some(1209)
        ));
        assert_eq!(s.records["ranked_2v2"].mmr_delta, 1);
        assert_eq!(s.recent_matches[0].mmr_delta, Some(-8));
    }
}
