use crate::scoreboard::PlaylistKey;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs;
use std::io::Read;
use std::net::{SocketAddr, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

pub const DEFAULT_STATS_API_PORT: u16 = 49123;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StatsApiStatus {
    pub ini_found: bool,
    pub enabled_in_ini: bool,
    pub configured_port: u16,
    pub connected: bool,
    pub in_match: bool,
    pub last_event: Option<String>,
}

impl Default for StatsApiStatus {
    fn default() -> Self {
        Self {
            ini_found: false,
            enabled_in_ini: false,
            configured_port: DEFAULT_STATS_API_PORT,
            connected: false,
            in_match: false,
            last_event: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StatsTeamInfo {
    pub team_num: u8,
    pub name: String,
    pub score: i32,
    pub color_primary: Option<String>,
    pub color_secondary: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StatsPlayerInfo {
    pub name: String,
    pub primary_id: String,
    pub platform: Option<String>,
    pub team_num: u8,
    pub shortcut: u8,
    pub score: i32,
    pub goals: i32,
    pub assists: i32,
    pub saves: i32,
    pub shots: i32,
    pub demos: i32,
    pub touches: i32,
    pub boost: Option<u8>,
    pub boosting: bool,
    pub demolished: bool,
    pub is_bot: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveMatchState {
    pub match_guid: String,
    pub playlist_id: i64,
    pub playlist: PlaylistKey,
    pub arena: String,
    pub is_online: bool,
    pub is_replay: bool,
    pub is_overtime: bool,
    pub has_winner: bool,
    pub winner_name: Option<String>,
    pub time_seconds: i32,
    pub teams: [StatsTeamInfo; 2],
    pub players: Vec<StatsPlayerInfo>,
    pub target_shortcut: Option<u8>,
}

#[derive(Debug, Clone)]
pub enum StatsEvent {
    Connected,
    Disconnected,
    MatchCreated,
    UpdateState(LiveMatchState),
    MatchEnded {
        winner_team_num: Option<u8>,
        winner_name: Option<String>,
    },
    MatchDestroyed,
}

/// Brace-balanced streaming JSON object framer for Rocket League's local TCP Stats API.
/// Handles concatenated JSON frames, partial TCP reads, and escaped quotes inside strings.
#[derive(Default)]
pub struct JsonStream {
    buf: Vec<u8>,
}

impl JsonStream {
    const MAX_BUFFER: usize = 4 << 20;

    pub fn feed(&mut self, data: &[u8]) -> Vec<Value> {
        self.buf.extend_from_slice(data);
        let mut out = Vec::new();
        loop {
            let Some(start) = self.buf.iter().position(|&b| b == b'{') else {
                self.buf.clear();
                break;
            };
            let Some(end) = find_object_end(&self.buf, start) else {
                if start > 0 {
                    self.buf.drain(..start);
                }
                if self.buf.len() > Self::MAX_BUFFER {
                    self.buf.clear();
                }
                break;
            };
            if let Ok(val) = serde_json::from_slice::<Value>(&self.buf[start..end]) {
                out.push(val);
            }
            self.buf.drain(..end);
        }
        out
    }
}

fn find_object_end(buf: &[u8], start: usize) -> Option<usize> {
    let mut depth = 0i32;
    let mut in_str = false;
    let mut esc = false;
    for (i, &b) in buf.iter().enumerate().skip(start) {
        if in_str {
            if esc {
                esc = false;
            } else if b == b'\\' {
                esc = true;
            } else if b == b'"' {
                in_str = false;
            }
        } else if b == b'"' {
            in_str = true;
        } else if b == b'{' {
            depth += 1;
        } else if b == b'}' {
            depth -= 1;
            if depth == 0 {
                return Some(i + 1);
            }
        }
    }
    None
}

/// Maps Rocket League's official numeric `PlaylistId` into our `PlaylistKey`.
pub fn playlist_id_to_key(id: i64) -> PlaylistKey {
    match id {
        10 => PlaylistKey::Ranked1v1,
        11 => PlaylistKey::Ranked2v2,
        13 | 12 => PlaylistKey::Ranked3v3,
        28 | 18 | 37 | 48 | 52 => PlaylistKey::Rumble,
        27 | 17 => PlaylistKey::Hoops,
        29 | 23 => PlaylistKey::Dropshot,
        30 | 15 => PlaylistKey::SnowDay,
        34 | 22 => PlaylistKey::Tournament,
        0 | 1 | 2 | 3 | 4 | 16 | 31 | 32 | 33 | 35 | 38 | 41 | 43 | 44 | 46 | 47 | 49 | 50 | 54 => {
            PlaylistKey::Casual
        }
        // Competitive 4v4 Quads / extra modes fallback
        61 => PlaylistKey::Casual,
        _ => PlaylistKey::Unknown,
    }
}

/// Returns true if this playlist should count toward live online session W/L records.
/// Excludes Training (9), Workshop (19), Offline (8), Season (7), Private (6), and Local (24).
pub fn is_recordable_online_playlist(id: i64) -> bool {
    !matches!(id, 6 | 7 | 8 | 9 | 19 | 24 | 0) && playlist_id_to_key(id) != PlaylistKey::Unknown
}

/// Returns true for Training/Workshop/Offline where we shouldn't show opponent MMR wings.
pub fn is_ignored_practice_playlist(id: i64) -> bool {
    matches!(id, 7 | 8 | 9 | 19)
}

/// Normalize platform prefix from Rocket League `PrimaryId` (e.g. `Steam|765...|0`, `XboxOne|...|0`, `PS4|...|0`, `Epic|...|0`).
pub fn parse_platform_from_primary_id(primary_id: &str) -> Option<String> {
    let prefix = primary_id.split('|').next()?.trim();
    match prefix.to_ascii_lowercase().as_str() {
        "steam" => Some("steam".into()),
        "epic" => Some("epic".into()),
        "xboxone" | "xbox" | "xbl" => Some("xbl".into()),
        "ps4" | "ps5" | "psn" | "playstation" => Some("psn".into()),
        "switch" | "nintendo" => Some("switch".into()),
        _ => None,
    }
}

pub fn normalize_hex_color(raw: Option<&str>) -> Option<String> {
    let s = raw?.trim().trim_start_matches('#');
    if s.len() == 6 && s.chars().all(|c| c.is_ascii_hexdigit()) {
        return Some(format!("#{}", s.to_ascii_uppercase()));
    }
    // Some Unreal color strings are AARRGGBB (8 hex chars)
    if s.len() == 8 && s.chars().all(|c| c.is_ascii_hexdigit()) {
        return Some(format!("#{}", s[2..].to_ascii_uppercase()));
    }
    None
}

fn parse_data_payload(val: &Value) -> Value {
    match val {
        Value::String(s) => serde_json::from_str::<Value>(s).unwrap_or(Value::Null),
        other => other.clone(),
    }
}

pub fn parse_raw_stats_event(root: &Value) -> Option<StatsEvent> {
    let event_name = root
        .get("Event")
        .or_else(|| root.get("event"))
        .and_then(|v| v.as_str())?;
    let data = root
        .get("Data")
        .or_else(|| root.get("data"))
        .map(parse_data_payload)
        .unwrap_or(Value::Null);

    match event_name {
        "MatchCreated" | "MatchInitialized" => Some(StatsEvent::MatchCreated),
        "MatchDestroyed" => Some(StatsEvent::MatchDestroyed),
        "MatchEnded" => {
            let winner = data
                .get("WinnerTeamNum")
                .or_else(|| data.get("winner_team_num"))
                .and_then(|v| v.as_u64())
                .map(|n| n as u8);
            let winner_name = data
                .get("Winner")
                .or_else(|| data.get("winner"))
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| s.to_string());
            Some(StatsEvent::MatchEnded {
                winner_team_num: winner,
                winner_name,
            })
        }
        "UpdateState" => parse_update_state(&data).map(StatsEvent::UpdateState),
        _ => None,
    }
}

fn parse_team(val: Option<&Value>, fallback_num: u8, fallback_name: &str) -> StatsTeamInfo {
    let name = val
        .and_then(|t| t.get("Name"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(fallback_name)
        .to_string();
    let team_num = val
        .and_then(|t| t.get("TeamNum"))
        .and_then(|v| v.as_u64())
        .map(|n| n as u8)
        .unwrap_or(fallback_num);
    let score = val
        .and_then(|t| t.get("Score"))
        .and_then(|v| v.as_i64())
        .unwrap_or(0) as i32;
    let color_primary = normalize_hex_color(
        val.and_then(|t| t.get("ColorPrimary"))
            .and_then(|v| v.as_str()),
    );
    let color_secondary = normalize_hex_color(
        val.and_then(|t| t.get("ColorSecondary"))
            .and_then(|v| v.as_str()),
    );
    StatsTeamInfo {
        team_num,
        name,
        score,
        color_primary,
        color_secondary,
    }
}

fn parse_update_state(data: &Value) -> Option<LiveMatchState> {
    let game = data.get("Game")?;
    let match_guid = data
        .get("MatchGuid")
        .or_else(|| game.get("MatchGuid"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();

    let playlist_id = game
        .get("PlaylistId")
        .and_then(|v| v.as_i64())
        .unwrap_or(-1);
    let arena = game
        .get("Arena")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let is_replay = game
        .get("bReplay")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let is_overtime = game
        .get("bOvertime")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let has_winner = game
        .get("bHasWinner")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let winner_name = game
        .get("Winner")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string());
    let time_seconds = game
        .get("TimeSeconds")
        .and_then(|v| v.as_i64())
        .or_else(|| game.get("TimeSeconds").and_then(|v| v.as_f64()).map(|f| f.round() as i64))
        .unwrap_or(0) as i32;

    let teams_arr = game.get("Teams").and_then(|v| v.as_array());
    let t0 = parse_team(teams_arr.and_then(|a| a.first()), 0, "Blue");
    let t1 = parse_team(teams_arr.and_then(|a| a.get(1)), 1, "Orange");

    let target_shortcut = game
        .get("Target")
        .and_then(|t| t.get("Shortcut"))
        .and_then(|v| v.as_u64())
        .map(|n| n as u8);

    let mut players = Vec::new();
    if let Some(arr) = data.get("Players").and_then(|v| v.as_array()) {
        for p in arr {
            let name = p
                .get("Name")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            if name.is_empty() {
                continue;
            }
            let primary_id = p
                .get("PrimaryId")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            let uid_part = primary_id.split('|').nth(1).unwrap_or("");
            let platform = parse_platform_from_primary_id(&primary_id);
            let is_bot = primary_id.is_empty()
                || platform.is_none()
                || primary_id.to_ascii_lowercase().starts_with("unknown")
                || uid_part == "0";
            let team_num = p.get("TeamNum").and_then(|v| v.as_u64()).unwrap_or(0) as u8;
            let shortcut = p.get("Shortcut").and_then(|v| v.as_u64()).unwrap_or(0) as u8;
            let score = p.get("Score").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
            let goals = p.get("Goals").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
            let assists = p.get("Assists").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
            let saves = p.get("Saves").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
            let shots = p.get("Shots").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
            let demos = p.get("Demos").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
            let touches = p.get("Touches").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
            let boost = p
                .get("Boost")
                .and_then(|v| {
                    v.as_i64()
                        .or_else(|| v.as_f64().map(|f| f.round() as i64))
                })
                .map(|b| b.clamp(0, 100) as u8);
            let boosting = p
                .get("bBoosting")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let demolished = p
                .get("bDemolished")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);

            players.push(StatsPlayerInfo {
                name,
                primary_id,
                platform,
                team_num,
                shortcut,
                score,
                goals,
                assists,
                saves,
                shots,
                demos,
                touches,
                boost,
                boosting,
                demolished,
                is_bot,
            });
        }
    }

    Some(LiveMatchState {
        is_online: !match_guid.is_empty(),
        match_guid,
        playlist_id,
        playlist: playlist_id_to_key(playlist_id),
        arena,
        is_replay,
        is_overtime,
        has_winner,
        winner_name,
        time_seconds,
        teams: [t0, t1],
        players,
        target_shortcut,
    })
}

/// Read-only inspection of Rocket League's `TAStatsAPI.ini` (never modifies game files).
pub fn inspect_stats_api_ini() -> (bool, bool, u16) {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(profile) = std::env::var("USERPROFILE") {
        candidates.push(
            PathBuf::from(profile)
                .join("Documents")
                .join("My Games")
                .join("Rocket League")
                .join("TAGame")
                .join("Config")
                .join("TAStatsAPI.ini"),
        );
    }

    for path in candidates {
        if let Ok(content) = fs::read_to_string(&path) {
            let mut port = DEFAULT_STATS_API_PORT;
            let mut send_rate = 0.0f64;
            for line in content.lines() {
                let l = line.trim();
                if let Some(rest) = l.strip_prefix("Port=") {
                    if let Ok(p) = rest.trim().parse::<u16>() {
                        port = p;
                    }
                } else if let Some(rest) = l.strip_prefix("PacketSendRate=") {
                    if let Ok(r) = rest.trim().parse::<f64>() {
                        send_rate = r;
                    }
                }
            }
            return (true, port > 0 && send_rate > 0.0, port);
        }
    }
    (false, false, DEFAULT_STATS_API_PORT)
}

/// Blocking client loop connecting to Rocket League's local official Stats API TCP socket.
/// Automatically reconnects without spinning CPU when Rocket League is closed or restarting.
pub fn run_stats_api_loop<F>(port: u16, running: Arc<AtomicBool>, mut on_event: F)
where
    F: FnMut(StatsEvent),
{
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let mut read_buf = [0u8; 16384];

    while running.load(Ordering::Relaxed) {
        let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_millis(800)) else {
            std::thread::sleep(Duration::from_millis(1500));
            continue;
        };
        let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
        let _ = stream.set_nodelay(true);
        on_event(StatsEvent::Connected);

        let mut framer = JsonStream::default();
        while running.load(Ordering::Relaxed) {
            match stream.read(&mut read_buf) {
                Ok(0) => break, // EOF — game closed or socket reset
                Ok(n) => {
                    for raw in framer.feed(&read_buf[..n]) {
                        if let Some(ev) = parse_raw_stats_event(&raw) {
                            on_event(ev);
                        }
                    }
                }
                Err(err)
                    if matches!(
                        err.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) =>
                {
                    continue;
                }
                Err(_) => break,
            }
        }

        on_event(StatsEvent::Disconnected);
        std::thread::sleep(Duration::from_millis(1200));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn json_stream_handles_split_and_concatenated_frames() {
        let mut s = JsonStream::default();
        let part1 = br#"{"Event":"MatchCreated","Data":"{}"}{"Event":"MatchEn"#;
        let part2 = br#"ded","Data":"{\"WinnerTeamNum\":1}"}"#;

        let f1 = s.feed(part1);
        assert_eq!(f1.len(), 1);
        assert_eq!(f1[0]["Event"], "MatchCreated");

        let f2 = s.feed(part2);
        assert_eq!(f2.len(), 1);
        assert_eq!(f2[0]["Event"], "MatchEnded");
        match parse_raw_stats_event(&f2[0]) {
            Some(StatsEvent::MatchEnded {
                winner_team_num: Some(1),
                ..
            }) => {}
            other => panic!("Expected MatchEnded(1), got {other:?}"),
        }
    }

    #[test]
    fn parses_update_state_with_custom_club_colors_and_platforms() {
        let inner = json!({
            "MatchGuid": "72595D4C11F1FB739CDC8A8D58CD2BB1",
            "Players": [
                {
                    "Name": "Soulzz",
                    "PrimaryId": "Steam|76561198025202947|0",
                    "TeamNum": 0,
                    "Shortcut": 1,
                    "Score": 331,
                    "Goals": 2,
                    "Assists": 0,
                    "Saves": 1,
                    "Shots": 4,
                    "Demos": 2,
                    "Touches": 31,
                    "Boost": 87,
                    "bBoosting": true,
                    "bDemolished": false
                },
                {
                    "Name": "ClubRival",
                    "PrimaryId": "XboxOne|2535406323093615|0",
                    "TeamNum": 1,
                    "Shortcut": 2,
                    "Score": 140,
                    "Goals": 1,
                    "Assists": 0,
                    "Saves": 0,
                    "Shots": 2
                }
            ],
            "Game": {
                "PlaylistId": 11,
                "Arena": "eurostadium_snownight_p",
                "bOvertime": false,
                "bReplay": false,
                "bHasWinner": true,
                "Winner": "KRAZY",
                "TimeSeconds": 284,
                "Teams": [
                    { "Name": "KRAZY", "TeamNum": 0, "Score": 2, "ColorPrimary": "22C55E", "ColorSecondary": "15803D" },
                    { "Name": "VOID", "TeamNum": 1, "Score": 1, "ColorPrimary": "FFEF44AA", "ColorSecondary": "AA2277" }
                ]
            }
        });

        // Test BOTH string-encoded Data (live RL) and object Data
        for root in [
            json!({ "Event": "UpdateState", "Data": inner.to_string() }),
            json!({ "Event": "UpdateState", "Data": inner }),
        ] {
            let Some(StatsEvent::UpdateState(st)) = parse_raw_stats_event(&root) else {
                panic!("Failed parsing UpdateState");
            };
            assert!(st.is_online);
            assert_eq!(st.playlist, PlaylistKey::Ranked2v2);
            assert_eq!(st.players.len(), 2);
            assert_eq!(st.players[0].platform.as_deref(), Some("steam"));
            assert_eq!(st.players[0].boost, Some(87));
            assert!(st.players[0].boosting);
            assert!(!st.players[0].demolished);
            assert_eq!(st.players[0].demos, 2);
            assert_eq!(st.players[0].touches, 31);
            assert_eq!(st.players[1].platform.as_deref(), Some("xbl"));
            assert_eq!(st.players[1].boost, None);
            assert_eq!(st.teams[0].color_primary.as_deref(), Some("#22C55E"));
            assert_eq!(st.teams[1].color_primary.as_deref(), Some("#EF44AA"));
            assert!(st.has_winner);
            assert_eq!(st.winner_name.as_deref(), Some("KRAZY"));
        }
    }

    #[test]
    fn maps_all_rocket_league_playlists() {
        assert_eq!(playlist_id_to_key(10), PlaylistKey::Ranked1v1);
        assert_eq!(playlist_id_to_key(11), PlaylistKey::Ranked2v2);
        assert_eq!(playlist_id_to_key(13), PlaylistKey::Ranked3v3);
        assert_eq!(playlist_id_to_key(27), PlaylistKey::Hoops);
        assert_eq!(playlist_id_to_key(28), PlaylistKey::Rumble);
        assert_eq!(playlist_id_to_key(29), PlaylistKey::Dropshot);
        assert_eq!(playlist_id_to_key(30), PlaylistKey::SnowDay);
        assert_eq!(playlist_id_to_key(34), PlaylistKey::Tournament);
        assert_eq!(playlist_id_to_key(2), PlaylistKey::Casual);
        assert!(!is_recordable_online_playlist(6));
        assert!(!is_recordable_online_playlist(9));
        assert!(is_recordable_online_playlist(11));
    }
}
