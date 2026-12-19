use crate::scoreboard::PlaylistKey;
use crate::stats_api::playlist_id_to_key;
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};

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
        let line = raw.as_ref();

        // 1. Local primary player ID & display name
        if line.contains("HandleLocalPlayerLoginStatusChanged") {
            if let Some(name) = extract_token_after(line, "PlayerName=") {
                if !name.is_empty() {
                    info.local_player_name = Some(name.to_string());
                }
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
        }

        // 5. Local PartyLeaderMMR (when queuing as party leader / solo)
        if let Some(mu_str) = extract_token_after(line, "Pre-divide PartyLeaderMMR: ") {
            if let Ok(mu) = mu_str.parse::<f64>() {
                info.last_party_leader_mmr = Some((mu * 20.0 + 100.0).round() as i32);
            }
        }
    }

    info
}

pub fn read_launch_log_at(path: &Path) -> LocalLogInfo {
    let Ok(file) = File::open(path) else {
        return LocalLogInfo::default();
    };
    let reader = BufReader::new(file);
    let lines = reader.lines().map_while(Result::ok);
    parse_launch_log_lines(lines)
}

pub fn read_current_launch_log() -> LocalLogInfo {
    let Some(path) = default_launch_log_path() else {
        return LocalLogInfo::default();
    };
    read_launch_log_at(&path)
}

#[cfg(test)]
mod tests {
    use super::*;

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
