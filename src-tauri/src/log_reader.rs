use crate::scoreboard::PlaylistKey;
use crate::stats_api::playlist_id_to_key;
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::{BufRead, BufReader, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalLogInfo {
    pub log_found: bool,
    pub local_player_name: Option<String>,
    pub local_primary_id: Option<String>,
    pub local_epic_id: Option<String>,
    pub party_member_ids: Vec<String>,
    pub active_playlist_id: Option<i64>,
    pub active_playlist: PlaylistKey,
    pub active_match_guid: Option<String>,
    pub in_main_menu: bool,
    pub last_party_leader_mmr: Option<i32>,
}

impl LocalLogInfo {
    pub fn matches_local_player(&self, primary_id: &str, name: &str) -> bool {
        if let Some(ref lid) = self.local_primary_id {
            if !lid.is_empty() && lid.eq_ignore_ascii_case(primary_id) {
                return true;
            }
        }
        if let Some(ref eid) = self.local_epic_id {
            if !eid.is_empty() && eid.eq_ignore_ascii_case(primary_id) {
                return true;
            }
        }
        if let Some(ref lname) = self.local_player_name {
            if !lname.is_empty() && lname.eq_ignore_ascii_case(name.trim()) {
                return true;
            }
        }
        false
    }
}

pub fn default_launch_log_path() -> Option<PathBuf> {
    let profile = std::env::var("USERPROFILE").ok()?;
    Some(
        PathBuf::from(profile)
            .join("Documents")
            .join("My Games")
            .join("Rocket League")
            .join("TAGame")
            .join("Logs")
            .join("Launch.log"),
    )
}

fn extract_between<'a>(s: &'a str, start: &str, end: &str) -> Option<&'a str> {
    let i = s.find(start)? + start.len();
    let j = s[i..].find(end)? + i;
    Some(&s[i..j])
}

fn extract_token_after<'a>(s: &'a str, marker: &str) -> Option<&'a str> {
    let i = s.find(marker)? + marker.len();
    let rest = &s[i..];
    let end = rest
        .find(|c: char| c.is_whitespace() || matches!(c, ',' | ')' | '"' | '\''))
        .unwrap_or(rest.len());
    let tok = rest[..end].trim();
    if tok.is_empty() {
        None
    } else {
        Some(tok)
    }
}

/// Extracts `PlayerName=...` while preserving internal spaces in display names
/// (e.g. `PlayerName=Cool Guy 99 PlayerID=Steam|...`).
fn extract_player_name(line: &str) -> Option<&str> {
    let marker = "PlayerName=";
    let start = line.find(marker)? + marker.len();
    let rest = &line[start..];

    // Stop at the earliest following key=value field on the same log line
    const DELIMITERS: [&str; 5] = [
        " PlayerID=",
        " LoginStatus=",
        " IsPrimary=",
        " IsInParty=",
        " LocalPlayerNum=",
    ];
    let mut end = rest.len();
    for delim in DELIMITERS {
        if let Some(pos) = rest.find(delim) {
            if pos < end {
                end = pos;
            }
        }
    }
    // Also stop at newline/CR if present
    if let Some(pos) = rest[..end].find(['\r', '\n']) {
        end = pos;
    }

    let name = rest[..end].trim().trim_matches('"').trim();
    if name.is_empty() {
        None
    } else {
        Some(name)
    }
}

/// Applies a single line from Rocket League's `Launch.log` to an existing `LocalLogInfo`.
pub fn apply_launch_log_line(info: &mut LocalLogInfo, line: &str) {
    // 1. Local primary player ID & display name
    if line.contains("HandleLocalPlayerLoginStatusChanged") {
        if let Some(name) = extract_player_name(line) {
            info.local_player_name = Some(name.to_string());
        }
        if let Some(pid) = extract_token_after(line, "PlayerID=") {
            if pid.contains('|') {
                info.local_primary_id = Some(pid.to_string());
            }
        }
    } else if line.contains("Connect login result 'EOS_Success' for player '") {
        if let Some(epic_hex) = extract_between(line, "for player '", "'") {
            if epic_hex.len() >= 16 && epic_hex.chars().all(|c| c.is_ascii_hexdigit()) {
                info.local_epic_id = Some(format!("Epic|{epic_hex}|0"));
            }
        }
    } else if line.contains("Primary player ID? '") && info.local_primary_id.is_none() {
        if let Some(pid) = extract_between(line, "Primary player ID? '", "'") {
            if pid.contains('|') {
                info.local_primary_id = Some(pid.to_string());
            }
        }
    }

    // 2. Party members (useful for friend/teammate auto-recognition)
    if let Some(uid) = extract_token_after(line, "PlayerUID=") {
        if uid.contains('|')
            && !info
                .party_member_ids
                .iter()
                .any(|p| p.eq_ignore_ascii_case(uid))
        {
            info.party_member_ids.push(uid.to_string());
        }
    }

    // 3. Playlist ID from matchmaking reservation / join / rich presence
    if line.contains("Playlist=") {
        if let Some(pid_str) = extract_token_after(line, "Playlist=") {
            if let Ok(pid) = pid_str.parse::<i64>() {
                info.active_playlist_id = Some(pid);
                info.active_playlist = playlist_id_to_key(pid);
                info.in_main_menu = false;
            }
        }
    } else if line.contains("PlaylistId=(") {
        if let Some(pid_str) = extract_between(line, "PlaylistId=(", ")") {
            if let Ok(pid) = pid_str.parse::<i64>() {
                info.active_playlist_id = Some(pid);
                info.active_playlist = playlist_id_to_key(pid);
                info.in_main_menu = false;
            }
        }
    } else if line.contains("data: Playlist-") {
        if let Some(pid_str) = extract_token_after(line, "data: Playlist-") {
            if let Ok(pid) = pid_str.parse::<i64>() {
                info.active_playlist_id = Some(pid);
                info.active_playlist = playlist_id_to_key(pid);
                info.in_main_menu = false;
            }
        }
    }

    // 4. Match GUID & menu transitions
    if let Some(guid) = extract_token_after(line, "MatchGUID: ") {
        if guid.len() >= 12 {
            info.active_match_guid = Some(guid.to_string());
            info.in_main_menu = false;
        }
    }
    if line.contains("LoadMap: MENU_Main_p") || line.contains("Set rich presence to: Main Menu") {
        info.in_main_menu = true;
        info.party_member_ids.clear();
        info.active_match_guid = None;
        info.active_playlist_id = None;
        info.active_playlist = PlaylistKey::Unknown;
    }

    // 5. Local PartyLeaderMMR (when queuing as party leader / solo)
    if let Some(mu_str) = extract_token_after(line, "Pre-divide PartyLeaderMMR: ") {
        if let Ok(mu) = mu_str.parse::<f64>() {
            info.last_party_leader_mmr = Some((mu * 20.0 + 100.0).round() as i32);
        }
    }
}

/// Read-only parser over Rocket League's `Launch.log`.
/// Never modifies game files, never reads process memory.
pub fn parse_launch_log_lines<I, S>(lines: I) -> LocalLogInfo
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut info = LocalLogInfo {
        log_found: true,
        active_playlist: PlaylistKey::Unknown,
        ..Default::default()
    };

    for raw in lines {
        apply_launch_log_line(&mut info, raw.as_ref());
    }

    info
}

/// Strictly read-only incremental tailer for `Launch.log`.
/// Tracks the last byte offset so each poll reads only newly appended lines,
/// and automatically resets when Rocket League truncates or rotates the log.
pub struct LaunchLogTailer {
    path: PathBuf,
    offset: u64,
    state: LocalLogInfo,
}

impl LaunchLogTailer {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            offset: 0,
            state: LocalLogInfo::default(),
        }
    }

    pub fn byte_offset(&self) -> u64 {
        self.offset
    }

    pub fn poll(&mut self) -> LocalLogInfo {
        let Ok(mut file) = File::open(&self.path) else {
            self.offset = 0;
            self.state = LocalLogInfo::default();
            return self.state.clone();
        };

        let file_len = file.metadata().map(|m| m.len()).unwrap_or(0);

        // Reset automatically when Rocket League truncates or rotates Launch.log
        if !self.state.log_found || file_len < self.offset {
            self.offset = 0;
            self.state = LocalLogInfo {
                log_found: true,
                active_playlist: PlaylistKey::Unknown,
                ..Default::default()
            };
        } else if file_len == self.offset {
            return self.state.clone();
        }

        if file.seek(SeekFrom::Start(self.offset)).is_err() {
            return self.state.clone();
        }

        let mut reader = BufReader::new(file);
        let mut line = String::new();
        loop {
            line.clear();
            match reader.read_line(&mut line) {
                Ok(0) => break,
                Ok(n) => {
                    self.offset = self.offset.saturating_add(n as u64);
                    apply_launch_log_line(&mut self.state, &line);
                }
                Err(_) => break,
            }
        }

        self.state.clone()
    }
}

static DEFAULT_TAILER: OnceLock<Mutex<Option<LaunchLogTailer>>> = OnceLock::new();

pub fn read_launch_log_at(path: &Path) -> LocalLogInfo {
    let Ok(file) = File::open(path) else {
        return LocalLogInfo::default();
    };
    let reader = BufReader::new(file);
    let lines = reader.lines().map_while(Result::ok);
    parse_launch_log_lines(lines)
}

/// Incrementally tails the default `Launch.log` from the last byte offset.
pub fn read_current_launch_log() -> LocalLogInfo {
    let Some(path) = default_launch_log_path() else {
        return LocalLogInfo::default();
    };
    let mutex = DEFAULT_TAILER.get_or_init(|| Mutex::new(None));
    let mut guard = mutex.lock().unwrap_or_else(|e| e.into_inner());
    let tailer = match guard.as_mut() {
        Some(t) if t.path == path => t,
        _ => {
            *guard = Some(LaunchLogTailer::new(path));
            guard.as_mut().unwrap()
        }
    };
    tailer.poll()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_temp_log_path(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        std::env::temp_dir().join(format!(
            "rl-launch-log-{tag}-{}-{nanos}.log",
            std::process::id()
        ))
    }

    #[test]
    fn parses_real_launch_log_lines() {
        let sample = [
            "[0010.58] Party: HandleLocalPlayerLoginStatusChanged PlayerName=Soulzz PlayerID=Steam|76561198025202947|0 LoginStatus=LS_LoggedIn IsPrimary=True IsInParty=False",
            "[0014.67] AuthEpicCritical: Connect login result 'EOS_Success' for player '5f6c0fa992c840faa135e0fa581cae6b', local num '0'",
            "[0074.70] Party: HandleLobbyReceiveBinaryData LobbyUID=PsyNet-zwW9JT0E MemberIndex=1 PlayerUID=Steam|76561198136644944|0 Message=PartyMessage_LobbySettings_X",
            "[0109.50] Matchmaking: Pre-divide PartyLeaderMMR: 55.4000",
            "[0109.50] Party: Received game server from notification (v3) Message.Reservation=((ServerName=\"USE1-c1d1e350-Takumi\",Playlist=11,Region=\"USE\"))",
            "[0115.49] ScriptLog: MatchGUID: 72595D4C11F1FB739CDC8A8D58CD2BB1",
        ];
        let info = parse_launch_log_lines(sample);
        assert!(info.log_found);
        assert_eq!(info.local_player_name.as_deref(), Some("Soulzz"));
        assert_eq!(
            info.local_primary_id.as_deref(),
            Some("Steam|76561198025202947|0")
        );
        assert_eq!(
            info.local_epic_id.as_deref(),
            Some("Epic|5f6c0fa992c840faa135e0fa581cae6b|0")
        );
        assert_eq!(info.active_playlist_id, Some(11));
        assert_eq!(info.active_playlist, PlaylistKey::Ranked2v2);
        assert_eq!(
            info.active_match_guid.as_deref(),
            Some("72595D4C11F1FB739CDC8A8D58CD2BB1")
        );
        assert_eq!(info.last_party_leader_mmr, Some(1208));
        assert!(!info.in_main_menu);
        assert!(info.matches_local_player("Steam|76561198025202947|0", "Other"));
        assert!(info.matches_local_player("Epic|5f6c0fa992c840faa135e0fa581cae6b|0", "Other"));
    }

    #[test]
    fn parses_spaced_player_name_without_truncation() {
        let sample = [
            "[0010.58] Party: HandleLocalPlayerLoginStatusChanged PlayerName=undercover black jesus PlayerID=Steam|76561198025202947|0 LoginStatus=LS_LoggedIn IsPrimary=True IsInParty=False",
        ];
        let info = parse_launch_log_lines(sample);
        assert_eq!(
            info.local_player_name.as_deref(),
            Some("undercover black jesus")
        );
        assert_eq!(
            info.local_primary_id.as_deref(),
            Some("Steam|76561198025202947|0")
        );
        assert!(info.matches_local_player("", "undercover black jesus"));
    }

    #[test]
    fn clears_party_and_match_state_on_main_menu_transition() {
        let sample = [
            "[0010.58] Party: HandleLocalPlayerLoginStatusChanged PlayerName=Cool Guy 99 PlayerID=Steam|76561198025202947|0 LoginStatus=LS_LoggedIn IsPrimary=True IsInParty=False",
            "[0074.70] Party: HandleLobbyReceiveBinaryData LobbyUID=PsyNet-zwW9JT0E MemberIndex=1 PlayerUID=Steam|76561198136644944|0 Message=PartyMessage_LobbySettings_X",
            "[0109.50] Party: Received game server from notification (v3) Message.Reservation=((ServerName=\"USE1\",Playlist=11,Region=\"USE\"))",
            "[0115.49] ScriptLog: MatchGUID: 72595D4C11F1FB739CDC8A8D58CD2BB1",
            "[0420.00] Log: LoadMap: MENU_Main_p",
        ];
        let info = parse_launch_log_lines(sample);
        assert!(info.in_main_menu);
        assert!(info.party_member_ids.is_empty());
        assert_eq!(info.active_match_guid, None);
        assert_eq!(info.active_playlist_id, None);
        assert_eq!(info.active_playlist, PlaylistKey::Unknown);
        // Local player identity is preserved across menu transitions
        assert_eq!(info.local_player_name.as_deref(), Some("Cool Guy 99"));
        assert_eq!(
            info.local_primary_id.as_deref(),
            Some("Steam|76561198025202947|0")
        );
    }

    #[test]
    fn tails_launch_log_incrementally_and_resets_on_truncation() {
        let path = unique_temp_log_path("tail");
        {
            let mut f = File::create(&path).unwrap();
            writeln!(
                f,
                "[0010.58] Party: HandleLocalPlayerLoginStatusChanged PlayerName=Space Pilot PlayerID=Steam|76561198025202947|0 LoginStatus=LS_LoggedIn"
            )
            .unwrap();
        }

        let mut tailer = LaunchLogTailer::new(path.clone());
        let info1 = tailer.poll();
        assert!(info1.log_found);
        assert_eq!(info1.local_player_name.as_deref(), Some("Space Pilot"));
        assert_eq!(info1.active_playlist, PlaylistKey::Unknown);
        let offset1 = tailer.byte_offset();
        assert!(offset1 > 0);

        // Polling with no changes should keep offset identical and not re-read
        let info1_again = tailer.poll();
        assert_eq!(tailer.byte_offset(), offset1);
        assert_eq!(info1_again.local_player_name.as_deref(), Some("Space Pilot"));

        // Append a match start and party member
        {
            let mut f = std::fs::OpenOptions::new().append(true).open(&path).unwrap();
            writeln!(
                f,
                "[0074.70] Party: MemberIndex=1 PlayerUID=Steam|76561198136644944|0"
            )
            .unwrap();
            writeln!(
                f,
                "[0109.50] Party: Message.Reservation=((Playlist=13,Region=\"USE\"))"
            )
            .unwrap();
            writeln!(f, "[0115.49] ScriptLog: MatchGUID: AABBCCDDEEFF112233").unwrap();
        }

        let info2 = tailer.poll();
        assert!(tailer.byte_offset() > offset1);
        assert_eq!(info2.local_player_name.as_deref(), Some("Space Pilot"));
        assert_eq!(info2.party_member_ids.len(), 1);
        assert_eq!(info2.active_playlist, PlaylistKey::Ranked3v3);
        assert_eq!(
            info2.active_match_guid.as_deref(),
            Some("AABBCCDDEEFF112233")
        );

        // Append main menu transition
        {
            let mut f = std::fs::OpenOptions::new().append(true).open(&path).unwrap();
            writeln!(f, "[0500.00] Log: Set rich presence to: Main Menu").unwrap();
        }
        let info3 = tailer.poll();
        assert!(info3.in_main_menu);
        assert!(info3.party_member_ids.is_empty());
        assert_eq!(info3.active_match_guid, None);
        assert_eq!(info3.active_playlist, PlaylistKey::Unknown);

        // Truncate/rotate file (simulating Rocket League restart)
        {
            let mut f = File::create(&path).unwrap();
            writeln!(
                f,
                "[0001.00] Party: HandleLocalPlayerLoginStatusChanged PlayerName=New Session PlayerID=Epic|abcdef0123456789abcdef0123456789|0 LoginStatus=LS_LoggedIn"
            )
            .unwrap();
        }
        let info4 = tailer.poll();
        assert!(info4.log_found);
        assert_eq!(info4.local_player_name.as_deref(), Some("New Session"));
        assert_eq!(
            info4.local_primary_id.as_deref(),
            Some("Epic|abcdef0123456789abcdef0123456789|0")
        );
        assert!(tailer.byte_offset() < offset1 + 200);

        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn reads_live_local_launch_log_if_present() {
        let info = read_current_launch_log();
        if info.log_found {
            assert!(
                info.local_primary_id.is_some(),
                "Expected local PrimaryId from Launch.log"
            );
            println!(
                "LIVE LAUNCH.LOG: player={:?} id={:?} playlist={:?}",
                info.local_player_name, info.local_primary_id, info.active_playlist
            );
        }
    }
}
