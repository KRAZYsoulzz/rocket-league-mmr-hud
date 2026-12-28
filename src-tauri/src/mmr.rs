use crate::scoreboard::PlaylistKey;
use crate::stats_api::{parse_platform_from_primary_id, playlist_id_to_key};
use crate::storage::{
    known_players_file, mmr_cache_file, player_peaks_file, read_json_file, write_json_atomic,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const DEFAULT_MMR_API_BASE: &str = "https://mmr.kmdw.dev";
const DEFAULT_CACHE_TTL_SECS: u64 = 10 * 60;
const NEGATIVE_CACHE_TTL_SECS: u64 = 15;
const MAX_CACHE_ENTRIES: usize = 512;
const MAX_TRANSIENT_RETRIES: usize = 2;
#[cfg(not(test))]
const CACHE_PERSIST_DEBOUNCE: Duration = Duration::from_millis(350);
#[cfg(test)]
const CACHE_PERSIST_DEBOUNCE: Duration = Duration::from_millis(120);
#[cfg(not(test))]
const RETRY_BACKOFF_MS: [u64; MAX_TRANSIENT_RETRIES] = [200, 400];
#[cfg(test)]
const RETRY_BACKOFF_MS: [u64; MAX_TRANSIENT_RETRIES] = [20, 40];

const RANK_NAMES: [&str; 23] = [
    "Unranked",
    "Bronze I",
    "Bronze II",
    "Bronze III",
    "Silver I",
    "Silver II",
    "Silver III",
    "Gold I",
    "Gold II",
    "Gold III",
    "Platinum I",
    "Platinum II",
    "Platinum III",
    "Diamond I",
    "Diamond II",
    "Diamond III",
    "Champion I",
    "Champion II",
    "Champion III",
    "Grand Champion I",
    "Grand Champion II",
    "Grand Champion III",
    "Supersonic Legend",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistRating {
    pub key: PlaylistKey,
    pub name: String,
    pub rating: i32,
    pub tier_name: String,
    pub division_name: String,
    pub peak_rating: Option<i32>,
    /// "tracker" when backed by historical tracker API (e.g. RapidAPI), "observed" when tracked locally across matches
    #[serde(default)]
    pub peak_source: Option<String>,
    pub matches_played: Option<i32>,
    pub win_streak: Option<i32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayerMmrRecord {
    pub lookup_name: String,
    #[serde(default)]
    pub primary_id: Option<String>,
    pub platform: Option<String>,
    /// "ok" | "not_found" | "rate_limited" | "needs_id_or_key" | "error"
    pub status: String,
    pub error: Option<String>,
    #[serde(default)]
    pub provider: Option<String>,
    pub playlists: Vec<PlaylistRating>,
    pub fetched_at_sec: u64,
    pub from_cache: bool,
}

#[derive(Debug, Clone, Default)]
pub struct LookupOptions {
    pub mmr_api_base: Option<String>,
    pub rapidapi_key: Option<String>,
}

struct InFlightSlot {
    result: Mutex<Option<PlayerMmrRecord>>,
    cvar: Condvar,
}

struct InFlightLeader {
    key: String,
    slot: Arc<InFlightSlot>,
    completed: bool,
}

impl InFlightLeader {
    fn finish(mut self, rec: PlayerMmrRecord) -> PlayerMmrRecord {
        self.completed = true;
        in_flight_map()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.key);
        {
            let mut guard = self.slot.result.lock().unwrap_or_else(|e| e.into_inner());
            *guard = Some(rec.clone());
        }
        self.slot.cvar.notify_all();
        rec
    }
}

impl Drop for InFlightLeader {
    fn drop(&mut self) {
        if !self.completed {
            in_flight_map()
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&self.key);
            self.slot.cvar.notify_all();
        }
    }
}

enum InFlightAcquire {
    Leader(InFlightLeader),
    Follower(Arc<InFlightSlot>),
}

static CACHE: OnceLock<Mutex<HashMap<String, PlayerMmrRecord>>> = OnceLock::new();
static PEAKS: OnceLock<Mutex<HashMap<String, HashMap<String, i32>>>> = OnceLock::new();
static KNOWN_PLAYERS: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();
static IN_FLIGHT: OnceLock<Mutex<HashMap<String, Arc<InFlightSlot>>>> = OnceLock::new();
static HTTP_AGENT: OnceLock<ureq::Agent> = OnceLock::new();

static CACHE_DIRTY: OnceLock<(Mutex<Option<Instant>>, Condvar)> = OnceLock::new();
static CACHE_FLUSHER_STARTED: OnceLock<()> = OnceLock::new();
static CACHE_DISK_WRITES: AtomicU64 = AtomicU64::new(0);

static PEAKS_DIRTY: OnceLock<(Mutex<Option<Instant>>, Condvar)> = OnceLock::new();
static PEAKS_FLUSHER_STARTED: OnceLock<()> = OnceLock::new();

static KNOWN_PLAYERS_DIRTY: OnceLock<(Mutex<Option<Instant>>, Condvar)> = OnceLock::new();
static KNOWN_PLAYERS_FLUSHER_STARTED: OnceLock<()> = OnceLock::new();

fn http_agent() -> &'static ureq::Agent {
    HTTP_AGENT.get_or_init(|| {
        ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(3))
            .timeout_read(Duration::from_secs(5))
            .timeout(Duration::from_secs(6))
            .build()
    })
}

fn now_sec() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn in_flight_map() -> &'static Mutex<HashMap<String, Arc<InFlightSlot>>> {
    IN_FLIGHT.get_or_init(|| Mutex::new(HashMap::new()))
}

fn acquire_in_flight(key: &str) -> InFlightAcquire {
    let mut map = in_flight_map().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(existing) = map.get(key) {
        return InFlightAcquire::Follower(existing.clone());
    }
    let slot = Arc::new(InFlightSlot {
        result: Mutex::new(None),
        cvar: Condvar::new(),
    });
    map.insert(key.to_string(), slot.clone());
    InFlightAcquire::Leader(InFlightLeader {
        key: key.to_string(),
        slot,
        completed: false,
    })
}

fn wait_for_in_flight(slot: &InFlightSlot) -> Option<PlayerMmrRecord> {
    let mut guard = slot.result.lock().unwrap_or_else(|e| e.into_inner());
    let deadline = Instant::now() + Duration::from_secs(15);
    while guard.is_none() {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return None;
        }
        let (next_guard, timeout_res) = slot
            .cvar
            .wait_timeout(guard, remaining)
            .unwrap_or_else(|e| e.into_inner());
        guard = next_guard;
        if timeout_res.timed_out() {
            break;
        }
    }
    guard.clone()
}

fn cache_ttl_for(rec: &PlayerMmrRecord) -> u64 {
    if rec.status == "ok" {
        DEFAULT_CACHE_TTL_SECS
    } else {
        NEGATIVE_CACHE_TTL_SECS
    }
}

fn prune_cache_if_needed(map: &mut HashMap<String, PlayerMmrRecord>, now: u64, max_entries: usize) {
    if map.len() <= max_entries {
        return;
    }
    // First evict expired entries
    map.retain(|_, rec| now.saturating_sub(rec.fetched_at_sec) < cache_ttl_for(rec));
    if map.len() <= max_entries {
        return;
    }
    // Then evict oldest entries by fetched_at_sec
    let excess = map.len() - max_entries;
    let mut entries: Vec<(String, u64)> = map
        .iter()
        .map(|(k, v)| (k.clone(), v.fetched_at_sec))
        .collect();
    entries.sort_by_key(|(_, ts)| *ts);
    for (k, _) in entries.into_iter().take(excess) {
        map.remove(&k);
    }
}

fn cache_map() -> &'static Mutex<HashMap<String, PlayerMmrRecord>> {
    CACHE.get_or_init(|| {
        let mut loaded = read_json_file(&mmr_cache_file())
            .and_then(|v| serde_json::from_value::<HashMap<String, PlayerMmrRecord>>(v).ok())
            .unwrap_or_default();
        prune_cache_if_needed(&mut loaded, now_sec(), MAX_CACHE_ENTRIES);
        Mutex::new(loaded)
    })
}

fn peaks_map() -> &'static Mutex<HashMap<String, HashMap<String, i32>>> {
    PEAKS.get_or_init(|| {
        let loaded = read_json_file(&player_peaks_file())
            .and_then(|v| serde_json::from_value::<HashMap<String, HashMap<String, i32>>>(v).ok())
            .unwrap_or_default();
        Mutex::new(loaded)
    })
}

fn known_players_map() -> &'static Mutex<HashMap<String, String>> {
    KNOWN_PLAYERS.get_or_init(|| {
        let loaded = read_json_file(&known_players_file())
            .and_then(|v| serde_json::from_value::<HashMap<String, String>>(v).ok())
            .unwrap_or_default();
        Mutex::new(loaded)
    })
}

fn persist_cache(map: &HashMap<String, PlayerMmrRecord>) {
    if let Ok(val) = serde_json::to_value(map) {
        if write_json_atomic(&mmr_cache_file(), &val) {
            CACHE_DISK_WRITES.fetch_add(1, Ordering::Relaxed);
        }
    }
}

fn persist_peaks(map: &HashMap<String, HashMap<String, i32>>) {
    if let Ok(val) = serde_json::to_value(map) {
        let _ = write_json_atomic(&player_peaks_file(), &val);
    }
}

fn persist_known_players(map: &HashMap<String, String>) {
    if let Ok(val) = serde_json::to_value(map) {
        let _ = write_json_atomic(&known_players_file(), &val);
    }
}

fn schedule_debounced_flush<F>(
    dirty_cell: &'static OnceLock<(Mutex<Option<Instant>>, Condvar)>,
    started_cell: &'static OnceLock<()>,
    thread_name: &'static str,
    flush_fn: F,
) where
    F: Fn() + Send + Sync + 'static,
{
    let (lock, cvar) = dirty_cell.get_or_init(|| (Mutex::new(None), Condvar::new()));
    {
        let mut deadline = lock.lock().unwrap_or_else(|e| e.into_inner());
        *deadline = Some(Instant::now() + CACHE_PERSIST_DEBOUNCE);
        cvar.notify_one();
    }
    started_cell.get_or_init(|| {
        std::thread::Builder::new()
            .name(thread_name.into())
            .spawn(move || {
                let (lock, cvar) = dirty_cell.get_or_init(|| (Mutex::new(None), Condvar::new()));
                loop {
                    let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
                    let target = match *guard {
                        Some(ts) => ts,
                        None => {
                            guard = cvar.wait(guard).unwrap_or_else(|e| e.into_inner());
                            match *guard {
                                Some(ts) => ts,
                                None => continue,
                            }
                        }
                    };
                    let now = Instant::now();
                    if now < target {
                        let _ = cvar
                            .wait_timeout(guard, target - now)
                            .unwrap_or_else(|e| e.into_inner());
                        continue;
                    }
                    *guard = None;
                    drop(guard);
                    flush_fn();
                }
            })
            .ok();
    });
}

fn schedule_cache_persist() {
    schedule_debounced_flush(
        &CACHE_DIRTY,
        &CACHE_FLUSHER_STARTED,
        "mmr-cache-flusher",
        || {
            let snapshot = {
                let guard = cache_map().lock().unwrap_or_else(|e| e.into_inner());
                guard.clone()
            };
            persist_cache(&snapshot);
        },
    );
}

fn schedule_peaks_persist() {
    schedule_debounced_flush(
        &PEAKS_DIRTY,
        &PEAKS_FLUSHER_STARTED,
        "mmr-peaks-flusher",
        || {
            let snapshot = {
                let guard = peaks_map().lock().unwrap_or_else(|e| e.into_inner());
                guard.clone()
            };
            persist_peaks(&snapshot);
        },
    );
}

fn schedule_known_players_persist() {
    schedule_debounced_flush(
        &KNOWN_PLAYERS_DIRTY,
        &KNOWN_PLAYERS_FLUSHER_STARTED,
        "mmr-known-flusher",
        || {
            let snapshot = {
                let guard = known_players_map().lock().unwrap_or_else(|e| e.into_inner());
                guard.clone()
            };
            persist_known_players(&snapshot);
        },
    );
}

fn store_cache_entry(ckey: String, rec: &PlayerMmrRecord) {
    {
        let mut guard = cache_map().lock().unwrap_or_else(|e| e.into_inner());
        guard.insert(ckey, rec.clone());
        prune_cache_if_needed(&mut guard, now_sec(), MAX_CACHE_ENTRIES);
    }
    schedule_cache_persist();
}

/// Remember a verified `(display_name -> PrimaryId)` mapping from live StatsAPI or Launch.log
/// so manual lookups and OCR fallback resolve known players immediately to exact platform IDs.
pub fn remember_player_identity(name: &str, primary_id: &str) {
    let clean_name = name.trim();
    let clean_pid = primary_id.trim();
    if clean_name.len() < 2 || !clean_pid.contains('|') {
        return;
    }
    let key = clean_name.to_ascii_lowercase();
    let changed = {
        let mut guard = known_players_map().lock().unwrap_or_else(|e| e.into_inner());
        if guard.get(&key).map(String::as_str) != Some(clean_pid) {
            guard.insert(key, clean_pid.to_string());
            true
        } else {
            false
        }
    };
    if changed {
        schedule_known_players_persist();
    }
}

pub fn lookup_known_primary_id(name: &str) -> Option<String> {
    let key = name.trim().to_ascii_lowercase();
    known_players_map()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&key)
        .cloned()
}

fn encode_uri_component(input: &str) -> String {
    let mut out = String::with_capacity(input.len() * 2);
    for b in input.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

pub fn tier_name_from_id(tier: u64) -> String {
    RANK_NAMES
        .get(tier as usize)
        .copied()
        .unwrap_or("Unranked")
        .to_string()
}

pub fn division_name_from_id(tier: u64, div: u64) -> String {
    if tier == 0 || tier >= 22 {
        return String::new();
    }
    match div {
        0 => "Division I".into(),
        1 => "Division II".into(),
        2 => "Division III".into(),
        _ => "Division IV".into(),
    }
}

pub fn playlist_display_name_from_id(id: i64) -> String {
    match id {
        0 => "Casual".into(),
        10 => "Ranked Duel 1v1".into(),
        11 => "Ranked Doubles 2v2".into(),
        12 => "Ranked Solo Standard".into(),
        13 => "Ranked Standard 3v3".into(),
        27 => "Hoops".into(),
        28 => "Rumble".into(),
        29 => "Dropshot".into(),
        30 => "Snow Day".into(),
        34 => "Tournament Matches".into(),
        61 => "4v4 Quads".into(),
        _ => format!("Playlist {id}"),
    }
}

/// Parses JSON from `mmr-api-v2` (`/get-skills?playerId=...`).
pub fn parse_psynet_skills_json(val: &Value) -> Vec<PlaylistRating> {
    let mut out = Vec::new();
    let Some(arr) = val.get("playlists").and_then(|v| v.as_array()) else {
        return out;
    };

    for item in arr {
        let Some(id) = item.get("id").and_then(|v| v.as_i64()) else {
            continue;
        };
        // Keep the 9 canonical Rocket League playlists (skip legacy Solo Standard 12 and seasonal 61/63 that collide with Casual)
        if matches!(id, 12 | 61 | 63) {
            continue;
        }
        let key = playlist_id_to_key(id);
        if key == PlaylistKey::Unknown {
            continue;
        }
        let Some(mmr) = item
            .get("mmr")
            .and_then(|v| v.as_i64().or_else(|| v.as_f64().map(|f| f.round() as i64)))
        else {
            continue;
        };
        let tier = item.get("tier").and_then(|v| v.as_u64()).unwrap_or(0);
        let div = item.get("division").and_then(|v| v.as_u64()).unwrap_or(0);
        let peak_rating = item
            .get("peakRating")
            .or_else(|| item.get("peak_mmr"))
            .and_then(|v| v.as_i64().or_else(|| v.as_f64().map(|f| f.round() as i64)))
            .map(|n| n as i32);
        let matches_played = item
            .get("matchesPlayed")
            .or_else(|| item.get("matches_played"))
            .and_then(|v| v.as_i64())
            .map(|n| n as i32);
        let win_streak = item
            .get("winStreak")
            .or_else(|| item.get("win_streak"))
            .and_then(|v| v.as_i64())
            .map(|n| n as i32);

        let display_name = playlist_display_name_from_id(id);
        // Avoid duplicate Casual entries if 61 (Quads) and 0 (Casual) are both present
        if id == 61 && out.iter().any(|r: &PlaylistRating| r.key == PlaylistKey::Casual) {
            continue;
        }

        out.push(PlaylistRating {
            key,
            name: display_name,
            rating: mmr as i32,
            tier_name: tier_name_from_id(tier),
            division_name: division_name_from_id(tier, div),
            peak_rating,
            peak_source: peak_rating.map(|_| "tracker".to_string()),
            matches_played,
            win_streak,
        });
    }

    // Order playlists cleanly: 2v2, 3v3, 1v1, Tournament, Casual, Extra modes
    let rank_order = |k: PlaylistKey| -> u8 {
        match k {
            PlaylistKey::Ranked2v2 => 0,
            PlaylistKey::Ranked3v3 => 1,
            PlaylistKey::Ranked1v1 => 2,
            PlaylistKey::Tournament => 3,
            PlaylistKey::Casual => 4,
            PlaylistKey::Hoops => 5,
            PlaylistKey::Rumble => 6,
            PlaylistKey::Dropshot => 7,
            PlaylistKey::SnowDay => 8,
            PlaylistKey::Unknown => 9,
        }
    };
    out.sort_by_key(|r| rank_order(r.key));
    out
}

/// Parses JSON from RapidAPI `rocket-league1.p.rapidapi.com/ranks/{player}` (supports both array and object formats).
pub fn parse_rapidapi_ranks_json(val: &Value) -> Vec<PlaylistRating> {
    let mut out = Vec::new();
    let Some(ranks_val) = val.get("ranks") else {
        return out;
    };

    let mut parse_entry = |fallback_name: &str, item: &Value| {
        let name = item
            .get("playlist")
            .or_else(|| item.get("name"))
            .and_then(|v| v.as_str())
            .unwrap_or(fallback_name)
            .trim()
            .to_string();
        let key = item
            .get("playlistId")
            .and_then(|v| v.as_i64())
            .map(playlist_id_to_key)
            .filter(|k| *k != PlaylistKey::Unknown)
            .unwrap_or_else(|| PlaylistKey::from_tracker_name(&name));
        if key == PlaylistKey::Unknown {
            return;
        }
        let Some(rating) = item
            .get("mmr")
            .or_else(|| item.get("rating"))
            .and_then(|v| v.as_f64().or_else(|| v.as_i64().map(|i| i as f64)))
            .map(|f| f.round() as i32)
        else {
            return;
        };
        let tier_name = item
            .get("rank")
            .or_else(|| item.get("rank_name"))
            .and_then(|v| v.as_str())
            .map(str::to_string)
            .or_else(|| item.get("tier").and_then(|v| v.as_u64()).map(tier_name_from_id))
            .unwrap_or_else(|| "Unranked".into());
        let division_name = item
            .get("division")
            .and_then(|v| {
                v.as_str().map(str::to_string).or_else(|| {
                    v.as_u64().map(|d| {
                        match d {
                            1 => "Division I",
                            2 => "Division II",
                            3 => "Division III",
                            4 => "Division IV",
                            0 => "Division I",
                            _ => "",
                        }
                        .to_string()
                    })
                })
            })
            .unwrap_or_default();
        let peak_rating = item
            .get("peak_mmr")
            .or_else(|| item.get("peakRating"))
            .or_else(|| item.get("peak"))
            .and_then(|v| v.as_f64().or_else(|| v.as_i64().map(|i| i as f64)))
            .map(|f| f.round() as i32);
        let matches_played = item
            .get("played")
            .or_else(|| item.get("matches_played"))
            .or_else(|| item.get("matchesPlayed"))
            .and_then(|v| v.as_i64())
            .map(|n| n as i32);
        let win_streak = item
            .get("streak")
            .or_else(|| item.get("win_streak"))
            .or_else(|| item.get("winStreak"))
            .and_then(|v| v.as_i64())
            .map(|n| n as i32);

        out.push(PlaylistRating {
            key,
            name: if name.is_empty() {
                key.label().to_string()
            } else {
                name
            },
            rating,
            tier_name,
            division_name,
            peak_rating,
            peak_source: peak_rating.map(|_| "tracker".to_string()),
            matches_played,
            win_streak,
        });
    };

    if let Some(arr) = ranks_val.as_array() {
        for item in arr {
            parse_entry("", item);
        }
    } else if let Some(obj) = ranks_val.as_object() {
        for (k, item) in obj {
            parse_entry(k, item);
        }
    }
    out
}

/// Updates and applies locally observed Peak MMR per `(player_key, playlist)` so every player
/// keeps accurate highest-seen MMR across sessions without ever fabricating peaks.
fn apply_and_persist_peaks(player_key: &str, playlists: &mut [PlaylistRating]) {
    if player_key.is_empty() || playlists.is_empty() {
        return;
    }
    let pk_key = player_key.to_ascii_lowercase();
    let dirty = {
        let mut guard = peaks_map().lock().unwrap_or_else(|e| e.into_inner());
        let entry = guard.entry(pk_key).or_default();
        let mut dirty = false;

        for pl in playlists.iter_mut() {
            let pkey = crate::session::playlist_id_key(pl.key).to_string();
            let candidate = pl.peak_rating.unwrap_or(pl.rating).max(pl.rating);
            let stored = entry.get(&pkey).copied().unwrap_or(0);
            let best = stored.max(candidate);
            if best > stored {
                entry.insert(pkey, best);
                dirty = true;
            }
            if pl.peak_rating.is_none() {
                pl.peak_rating = Some(best);
                pl.peak_source = Some("observed".into());
            } else if let Some(existing_peak) = pl.peak_rating {
                if best > existing_peak {
                    pl.peak_rating = Some(best);
                }
            }
        }
        dirty
    };

    if dirty {
        schedule_peaks_persist();
    }
}

/// Resolves a Steam vanity username or profile URL to `SteamID64` via official Steam Community XML (free, zero API key).
pub fn resolve_steam_vanity_to_id64(input: &str) -> Option<String> {
    let trimmed = input.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return None;
    }
    // Direct Steam profile URL with numeric SteamID64
    if let Some(pos) = trimmed.find("steamcommunity.com/profiles/") {
        let tail = &trimmed[pos + "steamcommunity.com/profiles/".len()..];
        let id = tail.split(['/', '?']).next().unwrap_or("");
        if id.len() == 17 && id.chars().all(|c| c.is_ascii_digit()) {
            return Some(id.to_string());
        }
    }
    let vanity = if let Some(pos) = trimmed.find("steamcommunity.com/id/") {
        trimmed[pos + "steamcommunity.com/id/".len()..]
            .split(['/', '?'])
            .next()
            .unwrap_or("")
    } else {
        trimmed
    };
    if vanity.is_empty() || vanity.contains(' ') || vanity.contains('|') {
        return None;
    }
    let url = format!(
        "https://steamcommunity.com/id/{}/?xml=1",
        encode_uri_component(vanity)
    );
    let resp = http_agent()
        .get(&url)
        .set("User-Agent", "ScoreWings-RL-MMR-HUD/2.0")
        .call()
        .ok()?;
    let body = resp.into_string().ok()?;
    let start = body.find("<steamID64>")? + "<steamID64>".len();
    let end = body[start..].find("</steamID64>")? + start;
    let id = body[start..end].trim();
    if id.len() == 17 && id.chars().all(|c| c.is_ascii_digit()) {
        Some(id.to_string())
    } else {
        None
    }
}

/// Attempts to normalize user input or platform+ID into an exact Rocket League `PrimaryId`
/// (`Steam|...|0`, `Epic|...|0`, `XboxOne|...|0`, `PS4|...|0`, `Switch|...|0`).
pub fn resolve_to_primary_id(
    input: &str,
    preferred_platform: Option<&str>,
) -> Option<String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return None;
    }

    // 1. Already a full PsyNet PrimaryId (e.g. Steam|7656...|0, Epic|5f6c...|0, XboxOne|...|0, PS4|...|0)
    if trimmed.contains('|') {
        let parts: Vec<&str> = trimmed.split('|').collect();
        if parts.len() >= 2 && !parts[1].is_empty() {
            let prefix = match parts[0].to_ascii_lowercase().as_str() {
                "steam" => "Steam",
                "epic" => "Epic",
                "xbox" | "xbl" | "xboxone" => "XboxOne",
                "ps4" | "ps5" | "psn" => "PS4",
                "switch" => "Switch",
                _ => parts[0],
            };
            let suffix = parts.get(2).copied().unwrap_or("0");
            return Some(format!("{prefix}|{}|{suffix}", parts[1]));
        }
    }

    // 2. Direct 17-digit SteamID64
    if trimmed.len() == 17
        && trimmed.starts_with("7656")
        && trimmed.chars().all(|c| c.is_ascii_digit())
    {
        return Some(format!("Steam|{trimmed}|0"));
    }

    // 3. Direct 32-char lowercase/uppercase hex Epic Account ID
    if trimmed.len() == 32 && trimmed.chars().all(|c| c.is_ascii_hexdigit()) {
        return Some(format!("Epic|{}|0", trimmed.to_ascii_lowercase()));
    }

    // 4. Direct numeric Xbox XUID when platform is xbl/xbox
    let plat_low = preferred_platform
        .map(|s| s.trim().to_ascii_lowercase())
        .unwrap_or_default();
    if matches!(plat_low.as_str(), "xbl" | "xbox" | "xboxone")
        && trimmed.len() >= 14
        && trimmed.chars().all(|c| c.is_ascii_digit())
    {
        return Some(format!("XboxOne|{trimmed}|0"));
    }

    // 5. Previously seen player from live StatsAPI or Launch.log
    if let Some(known) = lookup_known_primary_id(trimmed) {
        if plat_low.is_empty()
            || plat_low == "auto"
            || parse_platform_from_primary_id(&known).as_deref() == Some(plat_low.as_str())
        {
            return Some(known);
        }
    }

    // 6. Steam Community URL or Steam vanity username (when platform is steam or auto)
    if trimmed.contains("steamcommunity.com/")
        || plat_low == "steam"
        || plat_low.is_empty()
        || plat_low == "auto"
    {
        if let Some(id64) = resolve_steam_vanity_to_id64(trimmed) {
            return Some(format!("Steam|{id64}|0"));
        }
    }

    None
}

fn is_transient_ureq_error(err: &ureq::Error) -> bool {
    match err {
        ureq::Error::Transport(_) => true,
        ureq::Error::Status(code, _) => *code == 429 || (500..=599).contains(code),
    }
}

fn call_with_transient_retries<F>(mut call_fn: F) -> Result<ureq::Response, ureq::Error>
where
    F: FnMut() -> Result<ureq::Response, ureq::Error>,
{
    let mut attempt = 0usize;
    loop {
        match call_fn() {
            Ok(resp) => return Ok(resp),
            Err(err) => {
                if attempt < MAX_TRANSIENT_RETRIES && is_transient_ureq_error(&err) {
                    std::thread::sleep(Duration::from_millis(RETRY_BACKOFF_MS[attempt]));
                    attempt += 1;
                    continue;
                }
                return Err(err);
            }
        }
    }
}

fn query_mmr_api_v2(base_url: &str, primary_id: &str) -> Result<Vec<PlaylistRating>, (String, String)> {
    let base = base_url.trim().trim_end_matches('/');
    let base = if base.is_empty() {
        DEFAULT_MMR_API_BASE
    } else {
        base
    };
    let url = format!(
        "{base}/get-skills?playerId={}",
        encode_uri_component(primary_id)
    );
    match call_with_transient_retries(|| {
        http_agent()
            .get(&url)
            .set("Accept", "application/json")
            .set("User-Agent", "ScoreWings-RL-MMR-HUD/2.0")
            .call()
    }) {
        Ok(resp) => match resp.into_json::<Value>() {
            Ok(val) => {
                if let Some(err) = val.get("error").and_then(|v| v.as_str()) {
                    return Err(("error".into(), format!("MMR server error: {err}")));
                }
                let playlists = parse_psynet_skills_json(&val);
                if playlists.is_empty() {
                    Err((
                        "not_found".into(),
                        format!("No ranked/casual playlists returned for {primary_id}"),
                    ))
                } else {
                    Ok(playlists)
                }
            }
            Err(e) => Err(("error".into(), format!("Invalid JSON from MMR server: {e}"))),
        },
        Err(ureq::Error::Status(429, _)) => Err((
            "rate_limited".into(),
            "Live MMR server rate limit hit — retry in a moment".into(),
        )),
        Err(ureq::Error::Status(code, _)) => Err((
            "error".into(),
            format!("HTTP {code} from live MMR server"),
        )),
        Err(ureq::Error::Transport(t)) => Err(("error".into(), format!("Network error: {t}"))),
    }
}

fn query_rapidapi_ranks(player_query: &str, rapidapi_key: &str) -> Result<Vec<PlaylistRating>, (String, String)> {
    let url = format!(
        "https://rocket-league1.p.rapidapi.com/ranks/{}",
        encode_uri_component(player_query.trim())
    );
    match call_with_transient_retries(|| {
        http_agent()
            .get(&url)
            .set("Accept", "application/json")
            .set("Accept-Encoding", "identity")
            .set("User-Agent", "ScoreWings-RL-MMR-HUD/2.0")
            .set("X-RapidAPI-Key", rapidapi_key.trim())
            .set("X-RapidAPI-Host", "rocket-league1.p.rapidapi.com")
            .call()
    }) {
        Ok(resp) => match resp.into_json::<Value>() {
            Ok(val) => {
                let playlists = parse_rapidapi_ranks_json(&val);
                if playlists.is_empty() {
                    Err(("not_found".into(), format!("No RapidAPI profile found for '{player_query}'")))
                } else {
                    Ok(playlists)
                }
            }
            Err(e) => Err(("error".into(), format!("Invalid RapidAPI response: {e}"))),
        },
        Err(ureq::Error::Status(401 | 403, _)) => Err((
            "needs_id_or_key".into(),
            "RapidAPI key rejected (401/403). Verify key & subscription in Settings.".into(),
        )),
        Err(ureq::Error::Status(429, _)) => Err((
            "rate_limited".into(),
            "RapidAPI quota/rate limit reached.".into(),
        )),
        Err(ureq::Error::Status(code, _)) => Err(("error".into(), format!("RapidAPI HTTP {code}"))),
        Err(ureq::Error::Transport(t)) => Err(("error".into(), format!("RapidAPI network error: {t}"))),
    }
}

fn cache_key_for(primary_id: Option<&str>, name: &str, platform: Option<&str>) -> String {
    if let Some(pid) = primary_id.filter(|s| !s.trim().is_empty()) {
        return format!("pid:{}", pid.trim().to_ascii_lowercase());
    }
    match platform {
        Some(p) if !p.is_empty() && p != "auto" => {
            format!("{}:{}", p.to_ascii_lowercase(), name.trim().to_ascii_lowercase())
        }
        _ => format!("auto:{}", name.trim().to_ascii_lowercase()),
    }
}

/// Primary entry point: looks up live MMR by exact `PrimaryId` (fastest, 100% cross-platform accurate)
/// or by name/SteamID64/Steam vanity/RapidAPI fallback, with smart caching and persistent local peak history.
pub fn lookup_player_mmr_with_id(
    display_name: &str,
    primary_id: Option<&str>,
    preferred_platform: Option<&str>,
    opts: &LookupOptions,
    force_refresh: bool,
) -> PlayerMmrRecord {
    let clean_name = display_name.trim();
    let explicit_pid = primary_id.map(str::trim).filter(|s| !s.is_empty());

    if clean_name.is_empty() && explicit_pid.is_none() {
        return PlayerMmrRecord {
            lookup_name: String::new(),
            primary_id: None,
            platform: None,
            status: "not_found".into(),
            error: Some("Empty player identifier".into()),
            provider: None,
            playlists: vec![],
            fetched_at_sec: now_sec(),
            from_cache: false,
        };
    }

    if let (Some(pid), false) = (explicit_pid, clean_name.is_empty()) {
        remember_player_identity(clean_name, pid);
    }

    let ckey = cache_key_for(explicit_pid, clean_name, preferred_platform);
    let now = now_sec();

    if !force_refresh {
        let guard = cache_map().lock().unwrap_or_else(|e| e.into_inner());
        if let Some(cached) = guard.get(&ckey) {
            if now.saturating_sub(cached.fetched_at_sec) < cache_ttl_for(cached) {
                let mut cloned = cached.clone();
                cloned.from_cache = true;
                return cloned;
            }
        }
    }

    // Deduplicate concurrent in-flight network lookups for the same player key
    let leader = match acquire_in_flight(&ckey) {
        InFlightAcquire::Leader(l) => l,
        InFlightAcquire::Follower(slot) => {
            if let Some(rec) = wait_for_in_flight(&slot) {
                return rec;
            }
            // Leader timed out or dropped unexpectedly — re-check cache or retry once
            match acquire_in_flight(&ckey) {
                InFlightAcquire::Leader(l) => l,
                InFlightAcquire::Follower(slot2) => {
                    if let Some(rec) = wait_for_in_flight(&slot2) {
                        return rec;
                    }
                    return PlayerMmrRecord {
                        lookup_name: clean_name.to_string(),
                        primary_id: explicit_pid.map(str::to_string),
                        platform: preferred_platform.map(str::to_string),
                        status: "error".into(),
                        error: Some("Timed out waiting for in-flight MMR lookup".into()),
                        provider: None,
                        playlists: vec![],
                        fetched_at_sec: now_sec(),
                        from_cache: false,
                    };
                }
            }
        }
    };

    // Re-check cache once we become leader in case another lookup just populated it
    if !force_refresh {
        let now2 = now_sec();
        let guard = cache_map().lock().unwrap_or_else(|e| e.into_inner());
        if let Some(cached) = guard.get(&ckey) {
            if now2.saturating_sub(cached.fetched_at_sec) < cache_ttl_for(cached) {
                let mut cloned = cached.clone();
                cloned.from_cache = true;
                return leader.finish(cloned);
            }
        }
    }

    let api_base = opts
        .mmr_api_base
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(DEFAULT_MMR_API_BASE);
    let rapid_key = opts
        .rapidapi_key
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let resolved_pid = explicit_pid
        .map(|s| s.to_string())
        .or_else(|| resolve_to_primary_id(clean_name, preferred_platform));

    let label_name = if !clean_name.is_empty() {
        clean_name.to_string()
    } else {
        resolved_pid.clone().unwrap_or_default()
    };

    // 1. Primary path: Live PsyNet MMR via mmr-api-v2 (zero API key, ~250ms, exact cross-platform ID!)
    if let Some(ref pid) = resolved_pid {
        match query_mmr_api_v2(api_base, pid) {
            Ok(mut playlists) => {
                // Optional enrichment: if user added a RapidAPI key, merge external all-time Peak / GP / Streak
                if let Some(rkey) = rapid_key {
                    let rapid_target = if !clean_name.is_empty() && !clean_name.contains('|') {
                        clean_name
                    } else {
                        pid.split('|').nth(1).unwrap_or(pid)
                    };
                    if let Ok(extra) = query_rapidapi_ranks(rapid_target, rkey) {
                        for pl in playlists.iter_mut() {
                            if let Some(ext) = extra.iter().find(|e| e.key == pl.key) {
                                if ext.peak_rating.is_some() {
                                    pl.peak_rating = ext.peak_rating;
                                    pl.peak_source = Some("tracker".into());
                                }
                                if pl.matches_played.is_none() {
                                    pl.matches_played = ext.matches_played;
                                }
                                if pl.win_streak.is_none() {
                                    pl.win_streak = ext.win_streak;
                                }
                            }
                        }
                    }
                }

                apply_and_persist_peaks(pid, &mut playlists);
                let rec = PlayerMmrRecord {
                    lookup_name: label_name,
                    primary_id: Some(pid.clone()),
                    platform: parse_platform_from_primary_id(pid)
                        .or_else(|| preferred_platform.map(str::to_string)),
                    status: "ok".into(),
                    error: None,
                    provider: Some("psynet_live".into()),
                    playlists,
                    fetched_at_sec: now_sec(),
                    from_cache: false,
                };
                store_cache_entry(ckey, &rec);
                return leader.finish(rec);
            }
            Err((st, err)) => {
                // If RapidAPI is configured and PsyNet lookup failed, fall through to RapidAPI
                if rapid_key.is_none() {
                    let rec = PlayerMmrRecord {
                        lookup_name: label_name,
                        primary_id: Some(pid.clone()),
                        platform: parse_platform_from_primary_id(pid),
                        status: st,
                        error: Some(err),
                        provider: Some("psynet_live".into()),
                        playlists: vec![],
                        fetched_at_sec: now_sec(),
                        from_cache: false,
                    };
                    store_cache_entry(ckey, &rec);
                    return leader.finish(rec);
                }
            }
        }
    }

    // 2. Secondary path: Optional RapidAPI (`rocket-league1.p.rapidapi.com`) for unseen Epic/PSN/Xbox display names
    if let Some(rkey) = rapid_key {
        match query_rapidapi_ranks(clean_name, rkey) {
            Ok(mut playlists) => {
                let peak_key = resolved_pid.as_deref().unwrap_or(clean_name);
                apply_and_persist_peaks(peak_key, &mut playlists);
                let rec = PlayerMmrRecord {
                    lookup_name: label_name,
                    primary_id: resolved_pid.clone(),
                    platform: preferred_platform
                        .filter(|p| *p != "auto")
                        .map(str::to_string)
                        .or_else(|| Some("epic".into())),
                    status: "ok".into(),
                    error: None,
                    provider: Some("rapidapi".into()),
                    playlists,
                    fetched_at_sec: now_sec(),
                    from_cache: false,
                };
                store_cache_entry(ckey, &rec);
                return leader.finish(rec);
            }
            Err((st, err)) => {
                let rec = PlayerMmrRecord {
                    lookup_name: label_name,
                    primary_id: resolved_pid,
                    platform: preferred_platform.map(str::to_string),
                    status: st,
                    error: Some(err),
                    provider: Some("rapidapi".into()),
                    playlists: vec![],
                    fetched_at_sec: now_sec(),
                    from_cache: false,
                };
                store_cache_entry(ckey, &rec);
                return leader.finish(rec);
            }
        }
    }

    // 3. Honest explanation when looking up an unseen non-Steam display name without RapidAPI key
    let rec = PlayerMmrRecord {
        lookup_name: label_name,
        primary_id: None,
        platform: preferred_platform.filter(|p| *p != "auto").map(str::to_string),
        status: "needs_id_or_key".into(),
        error: Some(
            "In-match players resolve automatically via Stats API. For manual search of unseen Epic/PSN/Xbox names, paste a SteamID64, Steam vanity, full PrimaryId (e.g. Epic|<id>|0), or add an optional RapidAPI key in Settings."
                .into(),
        ),
        provider: None,
        playlists: vec![],
        fetched_at_sec: now_sec(),
        from_cache: false,
    };
    store_cache_entry(ckey, &rec);
    leader.finish(rec)
}

pub fn lookup_player_mmr(
    lookup_name: &str,
    preferred_platform: Option<&str>,
    api_key: Option<&str>,
    force_refresh: bool,
) -> PlayerMmrRecord {
    let opts = LookupOptions {
        mmr_api_base: None,
        rapidapi_key: api_key.map(str::to_string),
    };
    lookup_player_mmr_with_id(lookup_name, None, preferred_platform, &opts, force_refresh)
}

pub fn clear_cache() {
    let snapshot = {
        let mut guard = cache_map().lock().unwrap_or_else(|e| e.into_inner());
        guard.clear();
        guard.clone()
    };
    persist_cache(&snapshot);
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_psynet_skills_response_accurately() {
        let sample = json!({
            "playlists": [
                { "id": 0, "mmr": 1316, "tier": 0, "division": 0 },
                { "id": 10, "mmr": 623, "tier": 9, "division": 3 },
                { "id": 11, "mmr": 1208, "tier": 17, "division": 0 },
                { "id": 13, "mmr": 1088, "tier": 16, "division": 0 },
                { "id": 27, "mmr": 697, "tier": 11, "division": 1 },
                { "id": 34, "mmr": 1182, "tier": 17, "division": 0 }
            ]
        });
        let parsed = parse_psynet_skills_json(&sample);
        assert_eq!(parsed.len(), 6);
        assert_eq!(parsed[0].key, PlaylistKey::Ranked2v2);
        assert_eq!(parsed[0].rating, 1208);
        assert_eq!(parsed[0].tier_name, "Champion II");
        assert_eq!(parsed[0].division_name, "Division I");
        let casual = parsed.iter().find(|p| p.key == PlaylistKey::Casual).unwrap();
        assert_eq!(casual.rating, 1316);
        assert_eq!(casual.tier_name, "Unranked");
    }

    #[test]
    fn parses_rapidapi_ranks_response() {
        let sample = json!({
            "ranks": {
                "playlist_doubles": {
                    "name": "Competitive 2v2",
                    "playlistId": 11,
                    "tier": 18,
                    "division": 3,
                    "rank_name": "Champion III",
                    "mmr": 1365.4,
                    "peak_mmr": 1412.2,
                    "matches_played": 78,
                    "streak": 2
                }
            }
        });
        let parsed = parse_rapidapi_ranks_json(&sample);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].key, PlaylistKey::Ranked2v2);
        assert_eq!(parsed[0].rating, 1365);
        assert_eq!(parsed[0].peak_rating, Some(1412));
        assert_eq!(parsed[0].peak_source.as_deref(), Some("tracker"));
        assert_eq!(parsed[0].matches_played, Some(78));
        assert_eq!(parsed[0].win_streak, Some(2));
    }

    #[test]
    fn resolves_primary_ids_and_steam64_without_network() {
        assert_eq!(
            resolve_to_primary_id("76561198025202947", None).as_deref(),
            Some("Steam|76561198025202947|0")
        );
        assert_eq!(
            resolve_to_primary_id("5f6c0fa992c840faa135e0fa581cae6b", None).as_deref(),
            Some("Epic|5f6c0fa992c840faa135e0fa581cae6b|0")
        );
        assert_eq!(
            resolve_to_primary_id("xbox|2535406323093615|0", None).as_deref(),
            Some("XboxOne|2535406323093615|0")
        );
    }

    #[test]
    fn prunes_cache_to_max_entries_evicting_oldest() {
        let mut map = HashMap::new();
        let now = 10_000u64;
        for i in 0..10u64 {
            map.insert(
                format!("pid:steam|{i}|0"),
                PlayerMmrRecord {
                    lookup_name: format!("P{i}"),
                    primary_id: Some(format!("Steam|{i}|0")),
                    platform: Some("steam".into()),
                    status: "ok".into(),
                    error: None,
                    provider: Some("psynet_live".into()),
                    playlists: vec![],
                    fetched_at_sec: now - (10 - i),
                    from_cache: false,
                },
            );
        }
        prune_cache_if_needed(&mut map, now, 4);
        assert_eq!(map.len(), 4);
        // The 4 newest entries (i = 6, 7, 8, 9) should survive
        for i in 6..10u64 {
            assert!(map.contains_key(&format!("pid:steam|{i}|0")));
        }
        for i in 0..6u64 {
            assert!(!map.contains_key(&format!("pid:steam|{i}|0")));
        }
    }

    #[test]
    fn uses_short_negative_cache_ttl() {
        assert!(NEGATIVE_CACHE_TTL_SECS <= 20);
        assert!(NEGATIVE_CACHE_TTL_SECS > 0);
    }

    fn spawn_mock_mmr_server(
        responses: Vec<(&'static str, String)>,
        delay: Duration,
    ) -> (String, Arc<AtomicU64>) {
        use std::io::{Read, Write};
        use std::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock server");
        let addr = listener.local_addr().unwrap();
        let hits = Arc::new(AtomicU64::new(0));
        let hits_clone = hits.clone();

        std::thread::spawn(move || {
            for (status, body) in responses {
                let Ok((mut stream, _)) = listener.accept() else {
                    break;
                };
                let mut buf = [0u8; 2048];
                let _ = stream.read(&mut buf);
                hits_clone.fetch_add(1, Ordering::SeqCst);
                if !delay.is_zero() {
                    std::thread::sleep(delay);
                }
                let resp = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(resp.as_bytes());
                let _ = stream.flush();
            }
        });

        (format!("http://{}", addr), hits)
    }

    static MOCK_TEST_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn deduplicates_concurrent_in_flight_lookups() {
        let _guard = MOCK_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let ok_body = json!({
            "playlists": [{ "id": 11, "mmr": 1250, "tier": 17, "division": 1 }]
        })
        .to_string();
        let (base_url, hits) =
            spawn_mock_mmr_server(vec![("200 OK", ok_body)], Duration::from_millis(80));
        let opts = LookupOptions {
            mmr_api_base: Some(base_url),
            rapidapi_key: None,
        };
        let pid = "Steam|90000000000000001|0";
        let results: Vec<PlayerMmrRecord> = std::thread::scope(|s| {
            let handles: Vec<_> = (0..4)
                .map(|_| {
                    let opts_ref = &opts;
                    s.spawn(move || {
                        lookup_player_mmr_with_id("DedupTest", Some(pid), Some("steam"), opts_ref, true)
                    })
                })
                .collect();
            handles.into_iter().map(|h| h.join().unwrap()).collect()
        });
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        for rec in results {
            assert_eq!(rec.status, "ok");
            assert_eq!(rec.playlists[0].rating, 1250);
        }
    }

    #[test]
    fn retries_transient_http_errors_and_recovers() {
        let _guard = MOCK_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let ok_body = json!({
            "playlists": [{ "id": 11, "mmr": 1310, "tier": 18, "division": 0 }]
        })
        .to_string();
        let (base_url, hits) = spawn_mock_mmr_server(
            vec![
                ("503 Service Unavailable", r#"{"error":"busy"}"#.to_string()),
                ("200 OK", ok_body),
            ],
            Duration::from_millis(5),
        );
        let opts = LookupOptions {
            mmr_api_base: Some(base_url),
            rapidapi_key: None,
        };
        let rec = lookup_player_mmr_with_id(
            "RetryTest",
            Some("Steam|90000000000000002|0"),
            Some("steam"),
            &opts,
            true,
        );
        assert_eq!(hits.load(Ordering::SeqCst), 2);
        assert_eq!(rec.status, "ok");
        assert_eq!(rec.playlists[0].rating, 1310);
    }

    #[test]
    fn batches_multiple_concurrent_lookups_into_single_debounced_cache_write() {
        let _guard = MOCK_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        // Wait for any prior test's debounced flush to settle
        std::thread::sleep(CACHE_PERSIST_DEBOUNCE + Duration::from_millis(120));
        let writes_before = CACHE_DISK_WRITES.load(Ordering::Relaxed);

        let ok_body = json!({
            "playlists": [{ "id": 11, "mmr": 1190, "tier": 16, "division": 2 }]
        })
        .to_string();
        let (base_url, _hits) = spawn_mock_mmr_server(
            vec![
                ("200 OK", ok_body.clone()),
                ("200 OK", ok_body.clone()),
                ("200 OK", ok_body.clone()),
                ("200 OK", ok_body),
            ],
            Duration::from_millis(5),
        );
        let opts = LookupOptions {
            mmr_api_base: Some(base_url),
            rapidapi_key: None,
        };

        std::thread::scope(|s| {
            for i in 0..4 {
                let opts_ref = &opts;
                s.spawn(move || {
                    let pid = format!("Steam|9000000000000010{i}|0");
                    let rec = lookup_player_mmr_with_id(
                        &format!("BatchPlayer{i}"),
                        Some(&pid),
                        Some("steam"),
                        opts_ref,
                        true,
                    );
                    assert_eq!(rec.status, "ok");
                });
            }
        });

        // Wait for debounce window to flush once
        std::thread::sleep(CACHE_PERSIST_DEBOUNCE + Duration::from_millis(120));
        let writes_delta = CACHE_DISK_WRITES.load(Ordering::Relaxed) - writes_before;
        assert_eq!(
            writes_delta, 1,
            "Expected exactly 1 debounced cache write for 4 concurrent lookups, got {writes_delta}"
        );
    }

    #[test]
    fn live_end_to_end_real_player_mmr_lookup() {
        // Real live network test against Gage (Soulzz), Dak (KRAZYdako), and real Xbox/Epic IDs
        let opts = LookupOptions::default();
        let soulzz = lookup_player_mmr_with_id(
            "Soulzz",
            Some("Steam|76561198025202947|0"),
            Some("steam"),
            &opts,
            true,
        );
        assert_eq!(soulzz.status, "ok", "Soulzz lookup failed: {:?}", soulzz.error);
        assert_eq!(soulzz.platform.as_deref(), Some("steam"));
        assert!(soulzz.playlists.len() >= 5);
        let r2 = soulzz
            .playlists
            .iter()
            .find(|p| p.key == PlaylistKey::Ranked2v2)
            .expect("Expected 2v2 rating for Soulzz");
        assert!(r2.rating > 500 && r2.rating < 3000, "Unexpected 2v2 MMR: {}", r2.rating);
        println!(
            "LIVE VERIFIED Soulzz 2v2: {} ({} {}) Peak={:?}",
            r2.rating, r2.tier_name, r2.division_name, r2.peak_rating
        );

        let dak = lookup_player_mmr_with_id(
            "KRAZYdako",
            Some("Steam|76561198136644944|0"),
            Some("steam"),
            &opts,
            true,
        );
        assert_eq!(dak.status, "ok", "KRAZYdako lookup failed: {:?}", dak.error);

        let xbl = lookup_player_mmr_with_id(
            "XboxTest",
            Some("XboxOne|2535406323093615|0"),
            Some("xbl"),
            &opts,
            true,
        );
        assert_eq!(xbl.status, "ok", "XboxOne lookup failed: {:?}", xbl.error);
        assert_eq!(xbl.platform.as_deref(), Some("xbl"));

        let epic = lookup_player_mmr_with_id(
            "EpicTest",
            Some("Epic|65d79a42dd13466f94d2bbc9ddf131cf|0"),
            Some("epic"),
            &opts,
            true,
        );
        assert_eq!(epic.status, "ok", "Epic lookup failed: {:?}", epic.error);
        assert_eq!(epic.platform.as_deref(), Some("epic"));

        // Verify free Steam vanity lookup end-to-end (no API key!)
        let vanity = lookup_player_mmr_with_id("KRAZYsoulzz", None, Some("steam"), &opts, true);
        assert_eq!(vanity.status, "ok", "Steam vanity lookup failed: {:?}", vanity.error);
        assert_eq!(
            vanity.primary_id.as_deref(),
            Some("Steam|76561198025202947|0")
        );
    }
}
