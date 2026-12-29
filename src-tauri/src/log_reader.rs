use crate::scoreboard::PlaylistKey;
use crate::stats_api::playlist_id_to_key;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::SystemTime;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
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

fn apply_launch_log_line(
    line: &str,
    info: &mut LocalLogInfo,
    seen_party_ids: &mut HashSet<String>,
) {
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
        if uid.contains('|') && seen_party_ids.insert(uid.to_ascii_lowercase()) {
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
    let mut seen_party_ids = HashSet::new();

    for raw in lines {
        apply_launch_log_line(raw.as_ref(), &mut info, &mut seen_party_ids);
    }

    info
}

/// Stateful incremental tailer over Rocket League's `Launch.log`.
/// Tracks a committed byte offset and reuses its line buffer so steady-state polling
/// does `O(appended_bytes)` work instead of re-reading the entire file from byte 0.
struct LaunchLogTailer {
    path: Option<PathBuf>,
    offset: u64,
    file_created: Option<SystemTime>,
    info: LocalLogInfo,
    seen_party_ids: HashSet<String>,
    raw_buf: Vec<u8>,
    last_bytes_read: u64,
}

impl LaunchLogTailer {
    fn new() -> Self {
        Self {
            path: None,
            offset: 0,
            file_created: None,
            info: LocalLogInfo::default(),
            seen_party_ids: HashSet::new(),
            raw_buf: Vec::new(),
            last_bytes_read: 0,
        }
    }

    fn reset(&mut self) {
        self.path = None;
        self.offset = 0;
        self.file_created = None;
        self.info = LocalLogInfo::default();
        self.seen_party_ids.clear();
        self.raw_buf.clear();
        self.last_bytes_read = 0;
    }

    fn reset_cursor_for_path(&mut self, path: PathBuf) {
        self.path = Some(path);
        self.offset = 0;
        self.file_created = None;
        self.info = LocalLogInfo::default();
        self.seen_party_ids.clear();
        self.raw_buf.clear();
        self.last_bytes_read = 0;
    }

    fn read_at(&mut self, path: &Path) -> LocalLogInfo {
        if self.path.as_deref() != Some(path) {
            self.reset_cursor_for_path(path.to_path_buf());
        }

        let Ok(meta) = fs::metadata(path) else {
            self.reset();
            return LocalLogInfo::default();
        };
        let file_len = meta.len();
        let file_created = meta.created().ok();
        let rotated = match (self.file_created, file_created) {
            (Some(prev), Some(curr)) => prev != curr,
            _ => false,
        };

        // Fast path: file length and creation time match our committed offset.
        if self.info.log_found && !rotated && file_len == self.offset {
            self.last_bytes_read = 0;
            return self.info.clone();
        }

        // File shrank or was recreated (truncated/rotated on game restart): reset from byte 0.
        if file_len < self.offset || rotated {
            self.reset_cursor_for_path(path.to_path_buf());
        }

        let Ok(file) = File::open(path) else {
            self.reset();
            return LocalLogInfo::default();
        };

        // Guard against truncation or replacement between `fs::metadata` and `File::open`.
        if let Ok(open_meta) = file.metadata() {
            let open_created = open_meta.created().ok();
            let open_rotated = match (self.file_created, open_created) {
                (Some(prev), Some(curr)) => prev != curr,
                _ => false,
            };
            if open_meta.len() < self.offset || open_rotated {
                self.reset_cursor_for_path(path.to_path_buf());
            }
            self.file_created = open_created;
        } else {
            self.file_created = file_created;
        }

        self.info.log_found = true;

        let mut reader = BufReader::new(file);
        if self.offset > 0 && reader.seek(SeekFrom::Start(self.offset)).is_err() {
            self.reset();
            return LocalLogInfo::default();
        }

        let mut bytes_read: u64 = 0;
        loop {
            self.raw_buf.clear();
            match reader.read_until(b'\n', &mut self.raw_buf) {
                Ok(0) => break,
                Ok(n) => {
                    bytes_read += n as u64;
                    if !self.raw_buf.ends_with(b"\n") {
                        // Incomplete trailing line without a newline yet: do not advance
                        // `self.offset` or parse it so the next poll completes it cleanly.
                        break;
                    }
                    self.offset += n as u64;
                    let lossy = String::from_utf8_lossy(&self.raw_buf);
                    let line = lossy.trim_end_matches(['\r', '\n']);
                    apply_launch_log_line(line, &mut self.info, &mut self.seen_party_ids);
                }
                Err(_) => break,
            }
        }

        self.last_bytes_read = bytes_read;
        self.info.clone()
    }

    #[cfg(test)]
    fn offset(&self) -> u64 {
        self.offset
    }

    #[cfg(test)]
    fn last_bytes_read(&self) -> u64 {
        self.last_bytes_read
    }
}

static CURRENT_LAUNCH_LOG_TAILER: OnceLock<Mutex<LaunchLogTailer>> = OnceLock::new();

pub fn read_launch_log_at(path: &Path) -> LocalLogInfo {
    let Ok(file) = File::open(path) else {
        return LocalLogInfo::default();
    };
    let mut reader = BufReader::new(file);
    let mut info = LocalLogInfo {
        log_found: true,
        active_playlist: PlaylistKey::Unknown,
        ..Default::default()
    };
    let mut seen_party_ids = HashSet::new();
    let mut raw_buf = Vec::new();
    while let Ok(n) = reader.read_until(b'\n', &mut raw_buf) {
        if n == 0 {
            break;
        }
        let lossy = String::from_utf8_lossy(&raw_buf);
        let line = lossy.trim_end_matches(['\r', '\n']);
        apply_launch_log_line(line, &mut info, &mut seen_party_ids);
        raw_buf.clear();
    }
    info
}

pub fn read_current_launch_log() -> LocalLogInfo {
    let tailer = CURRENT_LAUNCH_LOG_TAILER.get_or_init(|| Mutex::new(LaunchLogTailer::new()));
    let mut guard = tailer.lock().unwrap_or_else(|e| e.into_inner());
    let Some(path) = default_launch_log_path() else {
        guard.reset();
        return LocalLogInfo::default();
    };
    guard.read_at(&path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::OpenOptions;
    use std::io::Write;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::Instant;

    static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

    struct TempLogFile {
        path: PathBuf,
    }

    impl TempLogFile {
        fn new(tag: &str) -> Self {
            let id = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "rl_mmr_hud_log_reader_{}_{}_{}.log",
                tag,
                std::process::id(),
                id
            ));
            let _ = fs::remove_file(&path);
            Self { path }
        }

        fn path(&self) -> &Path {
            &self.path
        }

        fn write_all(&self, content: &str) {
            fs::write(&self.path, content).expect("write temp log");
        }

        fn append(&self, content: &str) {
            let mut f = OpenOptions::new()
                .create(true)
                .append(true)
                .open(&self.path)
                .expect("open temp log for append");
            f.write_all(content.as_bytes()).expect("append temp log");
            f.flush().expect("flush temp log");
        }

        fn remove(&self) {
            let _ = fs::remove_file(&self.path);
        }
    }

    impl Drop for TempLogFile {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.path);
        }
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
    fn deduplicates_party_member_ids_case_insensitively_preserving_order() {
        let sample = [
            "[0010.00] Party: Member PlayerUID=Steam|76561198136644944|0 joined",
            "[0011.00] Party: Member PlayerUID=steam|76561198136644944|0 duplicate lowercase",
            "[0012.00] Party: Member PlayerUID=Epic|AbCdEf0123456789|0 joined",
            "[0013.00] Party: Member PlayerUID=EPIC|abcdef0123456789|0 duplicate uppercase",
            "[0014.00] Party: Member PlayerUID=PS4|PlayerThree|0 joined",
            "[0015.00] Party: Member PlayerUID=invalid_no_pipe ignored",
        ];
        let info = parse_launch_log_lines(sample);
        assert_eq!(
            info.party_member_ids,
            vec![
                "Steam|76561198136644944|0".to_string(),
                "Epic|AbCdEf0123456789|0".to_string(),
                "PS4|PlayerThree|0".to_string(),
            ]
        );
    }

    #[test]
    fn tailer_handles_incremental_appends_and_unchanged_fast_path() {
        let tmp = TempLogFile::new("incremental");
        let part1 = concat!(
            "[0010.58] Party: HandleLocalPlayerLoginStatusChanged PlayerName=Soulzz PlayerID=Steam|76561198025202947|0 LoginStatus=LS_LoggedIn\r\n",
            "[0014.67] AuthEpicCritical: Connect login result 'EOS_Success' for player '5f6c0fa992c840faa135e0fa581cae6b', local num '0'\r\n",
        );
        tmp.write_all(part1);

        let mut tailer = LaunchLogTailer::new();
        let info1 = tailer.read_at(tmp.path());
        assert_eq!(info1, read_launch_log_at(tmp.path()));
        assert_eq!(tailer.offset(), part1.len() as u64);
        assert_eq!(tailer.last_bytes_read(), part1.len() as u64);

        // Unchanged fast path: reads 0 bytes and returns identical cached state.
        let info1_cached = tailer.read_at(tmp.path());
        assert_eq!(info1_cached, info1);
        assert_eq!(tailer.last_bytes_read(), 0);

        // Append playlist, party member, MMR, and match GUID.
        let part2 = concat!(
            "[0074.70] Party: Member PlayerUID=Steam|76561198136644944|0 joined\n",
            "[0075.00] Party: Member PlayerUID=STEAM|76561198136644944|0 duplicate\n",
            "[0109.50] Matchmaking: Pre-divide PartyLeaderMMR: 55.4000\n",
            "[0109.50] Party: Reservation=((Playlist=11))\n",
            "[0115.49] ScriptLog: MatchGUID: 72595D4C11F1FB739CDC8A8D58CD2BB1\n",
        );
        tmp.append(part2);

        let info2 = tailer.read_at(tmp.path());
        assert_eq!(info2, read_launch_log_at(tmp.path()));
        assert_eq!(tailer.last_bytes_read(), part2.len() as u64);
        assert_eq!(tailer.offset(), (part1.len() + part2.len()) as u64);
        assert_eq!(info2.active_playlist, PlaylistKey::Ranked2v2);
        assert_eq!(info2.party_member_ids, vec!["Steam|76561198136644944|0"]);
        assert_eq!(info2.last_party_leader_mmr, Some(1208));

        // Append return to main menu.
        let part3 = "[0400.00] ScriptLog: LoadMap: MENU_Main_p\n";
        tmp.append(part3);
        let info3 = tailer.read_at(tmp.path());
        assert_eq!(info3, read_launch_log_at(tmp.path()));
        assert_eq!(tailer.last_bytes_read(), part3.len() as u64);
        assert!(info3.in_main_menu);
    }

    #[test]
    fn tailer_resets_state_on_truncation_and_path_change() {
        let tmp1 = TempLogFile::new("trunc1");
        let tmp2 = TempLogFile::new("trunc2");

        let initial = concat!(
            "[0010.00] Party: HandleLocalPlayerLoginStatusChanged PlayerName=Soulzz PlayerID=Steam|76561198025202947|0\n",
            "[0020.00] Party: Member PlayerUID=Steam|76561198136644944|0\n",
            "[0030.00] Matchmaking: Pre-divide PartyLeaderMMR: 55.4000\n",
            "[0040.00] Party: Reservation=((Playlist=11))\n",
            "[0050.00] ScriptLog: MatchGUID: 72595D4C11F1FB739CDC8A8D58CD2BB1\n",
        );
        tmp1.write_all(initial);

        let mut tailer = LaunchLogTailer::new();
        let before = tailer.read_at(tmp1.path());
        assert_eq!(before.active_playlist, PlaylistKey::Ranked2v2);
        assert_eq!(
            before.active_match_guid.as_deref(),
            Some("72595D4C11F1FB739CDC8A8D58CD2BB1")
        );

        // Simulate Rocket League restart truncating Launch.log to a smaller new session.
        let restarted = "[0001.00] Party: Reservation=((Playlist=13))\n";
        tmp1.write_all(restarted);

        let after_trunc = tailer.read_at(tmp1.path());
        assert_eq!(after_trunc, read_launch_log_at(tmp1.path()));
        assert!(after_trunc.log_found);
        assert_eq!(after_trunc.active_playlist, PlaylistKey::Ranked3v3);
        assert_eq!(after_trunc.active_match_guid, None);
        assert_eq!(after_trunc.local_player_name, None);
        assert_eq!(after_trunc.last_party_leader_mmr, None);
        assert!(after_trunc.party_member_ids.is_empty());
        assert_eq!(tailer.offset(), restarted.len() as u64);

        // Switching to a different path resets cursor and parses from byte 0.
        let other_log = "[0005.00] Party: HandleLocalPlayerLoginStatusChanged PlayerName=AltPlayer PlayerID=Epic|0011223344556677|0\n";
        tmp2.write_all(other_log);
        let after_switch = tailer.read_at(tmp2.path());
        assert_eq!(after_switch, read_launch_log_at(tmp2.path()));
        assert_eq!(after_switch.local_player_name.as_deref(), Some("AltPlayer"));
        assert_eq!(after_switch.active_playlist, PlaylistKey::Unknown);
    }

    #[test]
    fn tailer_defers_partial_trailing_line_until_newline_arrives() {
        let tmp = TempLogFile::new("partial");
        let line1 = "[0010.00] Party: HandleLocalPlayerLoginStatusChanged PlayerName=Soulzz PlayerID=Steam|76561198025202947|0\n";
        let partial_prefix = "[0020.00] ScriptLog: MatchGUID: 72595D4C";
        let partial_suffix = "11F1FB739CDC8A8D58CD2BB1\n";

        tmp.write_all(&format!("{line1}{partial_prefix}"));

        let mut tailer = LaunchLogTailer::new();
        let info_partial = tailer.read_at(tmp.path());
        assert!(info_partial.log_found);
        assert_eq!(info_partial.local_player_name.as_deref(), Some("Soulzz"));
        // Partial line without newline must not be applied or committed yet.
        assert_eq!(info_partial.active_match_guid, None);
        assert_eq!(tailer.offset(), line1.len() as u64);

        // Complete the line with the remaining bytes + newline.
        tmp.append(partial_suffix);
        let info_complete = tailer.read_at(tmp.path());
        assert_eq!(info_complete, read_launch_log_at(tmp.path()));
        assert_eq!(
            info_complete.active_match_guid.as_deref(),
            Some("72595D4C11F1FB739CDC8A8D58CD2BB1")
        );
        assert_eq!(
            tailer.offset(),
            (line1.len() + partial_prefix.len() + partial_suffix.len()) as u64
        );
    }

    #[test]
    fn tailer_resets_when_file_is_missing_or_deleted() {
        let tmp = TempLogFile::new("missing");
        let mut tailer = LaunchLogTailer::new();

        // File does not exist yet.
        let missing = tailer.read_at(tmp.path());
        assert!(!missing.log_found);
        assert_eq!(missing, LocalLogInfo::default());

        // File appears.
        tmp.write_all("[0010.00] Party: Reservation=((Playlist=10))\n");
        let present = tailer.read_at(tmp.path());
        assert!(present.log_found);
        assert_eq!(present.active_playlist, PlaylistKey::Ranked1v1);

        // File is deleted: cached state must be cleared.
        tmp.remove();
        let deleted = tailer.read_at(tmp.path());
        assert!(!deleted.log_found);
        assert_eq!(deleted, LocalLogInfo::default());
        assert_eq!(tailer.offset(), 0);
    }

    #[test]
    fn benchmark_10mb_synthetic_launch_log_tailer_vs_full_scan() {
        let tmp = TempLogFile::new("bench_10mb");

        // Build a ~10 MB synthetic Launch.log with realistic noise lines, repeated PlayerUIDs,
        // and state transitions.
        let mut content = String::with_capacity(10 * 1024 * 1024 + 4096);
        content.push_str(
            "[0010.58] Party: HandleLocalPlayerLoginStatusChanged PlayerName=Soulzz PlayerID=Steam|76561198025202947|0 LoginStatus=LS_LoggedIn\n",
        );
        content.push_str(
            "[0014.67] AuthEpicCritical: Connect login result 'EOS_Success' for player '5f6c0fa992c840faa135e0fa581cae6b', local num '0'\n",
        );
        let noise_line = "[0050.12] DevOnline: Tick heartbeat status=OK frame=12345 latency_ms=28 packet_loss=0.00 region=USE\n";
        let party_line = "[0074.70] Party: HandleLobbyReceiveBinaryData LobbyUID=PsyNet-zwW9JT0E MemberIndex=1 PlayerUID=Steam|76561198136644944|0 Message=PartyMessage_LobbySettings_X\n";

        let target_bytes = 10 * 1024 * 1024;
        let mut idx = 0usize;
        while content.len() < target_bytes {
            if idx % 200 == 0 {
                content.push_str(party_line);
            } else {
                content.push_str(noise_line);
            }
            idx += 1;
        }
        content.push_str("[0109.50] Matchmaking: Pre-divide PartyLeaderMMR: 55.4000\n");
        content.push_str("[0109.50] Party: Reservation=((Playlist=11))\n");
        content.push_str("[0115.49] ScriptLog: MatchGUID: 72595D4C11F1FB739CDC8A8D58CD2BB1\n");
        tmp.write_all(&content);

        // 1. Full scan baseline (`read_launch_log_at`).
        let full_start = Instant::now();
        let full_info = read_launch_log_at(tmp.path());
        let full_elapsed = full_start.elapsed();

        // 2. Initial tailer load must match full scan identically.
        let mut tailer = LaunchLogTailer::new();
        let tail_init = tailer.read_at(tmp.path());
        assert_eq!(tail_init, full_info);
        assert_eq!(tailer.offset(), content.len() as u64);

        // 3. Steady-state unchanged poll must read 0 bytes.
        let steady_start = Instant::now();
        let steady_info = tailer.read_at(tmp.path());
        let steady_elapsed = steady_start.elapsed();
        assert_eq!(steady_info, full_info);
        assert_eq!(tailer.last_bytes_read(), 0);

        // 4. Small append (~1 KB) must read only appended bytes and match full scan.
        let mut small_append = String::new();
        for _ in 0..8 {
            small_append.push_str(noise_line);
        }
        small_append.push_str("[0500.00] Party: Reservation=((Playlist=13))\n");
        small_append.push_str("[0501.00] ScriptLog: MatchGUID: AABBCCDDEEFF00112233445566778899\n");
        tmp.append(&small_append);

        let inc_start = Instant::now();
        let inc_info = tailer.read_at(tmp.path());
        let inc_elapsed = inc_start.elapsed();
        assert_eq!(tailer.last_bytes_read(), small_append.len() as u64);

        let full_after_start = Instant::now();
        let full_after = read_launch_log_at(tmp.path());
        let full_after_elapsed = full_after_start.elapsed();
        assert_eq!(inc_info, full_after);
        assert_eq!(inc_info.active_playlist, PlaylistKey::Ranked3v3);
        assert_eq!(
            inc_info.active_match_guid.as_deref(),
            Some("AABBCCDDEEFF00112233445566778899")
        );

        println!(
            "10MB Launch.log benchmark: full_scan={:?} full_scan_after_append={:?} steady_poll_0B={:?} incremental_append({}B)={:?}",
            full_elapsed,
            full_after_elapsed,
            steady_elapsed,
            small_append.len(),
            inc_elapsed
        );
    }

    #[test]
    fn parses_spaced_player_name_and_clears_stale_match_state_on_main_menu_preserving_party() {
        let sample = [
            "[0005.10] Party: HandleLocalPlayerLoginStatusChanged PlayerName=Cool Guy 99 PlayerID=Steam|76561198025202947|0 LoginStatus=LS_LoggedIn",
            "[0009.40] Party: Member joined PlayerUID=Steam|76561198136644944|0",
            "[0109.50] Party: Received game server from notification (v3) Message.Reservation=((ServerName=\"USE1\",Playlist=11,Region=\"USE\"))",
            "[0115.49] ScriptLog: MatchGUID: 72595D4C11F1FB739CDC8A8D58CD2BB1",
            "[0420.00] Log: LoadMap: MENU_Main_p",
        ];
        let info = parse_launch_log_lines(sample);
        assert!(info.in_main_menu);
        assert_eq!(info.local_player_name.as_deref(), Some("Cool Guy 99"));
        assert_eq!(
            info.local_primary_id.as_deref(),
            Some("Steam|76561198025202947|0")
        );
        // Stale match state cleared on main menu transition
        assert_eq!(info.active_match_guid, None);
        assert_eq!(info.active_playlist_id, None);
        assert_eq!(info.active_playlist, PlaylistKey::Unknown);
        // Party membership persists across menu transitions between matches
        assert_eq!(
            info.party_member_ids,
            vec!["Steam|76561198136644944|0".to_string()]
        );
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
