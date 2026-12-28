use crate::scoreboard::PlaylistKey;
use crate::stats_api::{parse_platform_from_primary_id, playlist_id_to_key};
use crate::storage::{
    known_players_file, mmr_cache_file, player_peaks_file, read_json_file, write_json_atomic,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
#[cfg(test)]
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const DEFAULT_MMR_API_BASE: &str = "https://mmr.kmdw.dev";
const DEFAULT_RAPIDAPI_BASE: &str = "https://rocket-league1.p.rapidapi.com";
const DEFAULT_CACHE_TTL_SECS: u64 = 10 * 60;
const NEGATIVE_CACHE_TTL_SECS: u64 = 90;
const MAX_CACHE_ENTRIES: usize = 500;
const MAX_PEAKS_ENTRIES: usize = 2000;
const MAX_KNOWN_PLAYERS_ENTRIES: usize = 2000;
const EVICT_SLACK: usize = 64;
const STORE_FLUSH_DEBOUNCE: Duration = Duration::from_millis(600);
const STORE_FLUSH_POLL: Duration = Duration::from_millis(100);
const SECONDARY_HTTP_TIMEOUT_SECS: u64 = 3;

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

#[derive(Debug, Clone, Copy)]
enum StoreKind {
    Cache,
    Peaks,
    KnownPlayers,
}

#[derive(Default)]
struct DirtyStoreState {
    cache_dirty: bool,
    peaks_dirty: bool,
    known_players_dirty: bool,
    deadline: Option<Instant>,
}

struct RecencyMap<V> {
    entries: HashMap<String, V>,
    recency: HashMap<String, u64>,
    clock: u64,
}

impl<V: Clone> RecencyMap<V> {
    fn from_entries(entries: HashMap<String, V>, cap: usize) -> Self {
        let mut keys: Vec<String> = entries.keys().cloned().collect();
        keys.sort();
        let mut recency = HashMap::with_capacity(entries.len());
        let mut clock = 0u64;
        for key in keys {
            clock += 1;
            recency.insert(key, clock);
        }
        let mut map = Self {
            entries,
            recency,
            clock,
        };
        map.evict_to_cap(cap);
        map
    }

    fn next_tick(&mut self) -> u64 {
        self.clock = self.clock.wrapping_add(1);
        self.clock
    }

    fn touch(&mut self, key: &str) {
        let tick = self.next_tick();
        if let Some(slot) = self.recency.get_mut(key) {
            *slot = tick;
        } else {
            self.recency.insert(key.to_string(), tick);
        }
    }

    fn get_and_touch(&mut self, key: &str) -> Option<&V> {
        if self.entries.contains_key(key) {
            self.touch(key);
            self.entries.get(key)
        } else {
            None
        }
    }

    fn get_mut_or_insert_default(&mut self, key: String) -> &mut V
    where
        V: Default,
    {
        let tick = self.next_tick();
        self.recency.insert(key.clone(), tick);
        self.entries.entry(key).or_default()
    }

    fn insert(&mut self, key: String, val: V, cap: usize) {
        let tick = self.next_tick();
        self.recency.insert(key.clone(), tick);
        self.entries.insert(key, val);
        if self.entries.len() > cap + EVICT_SLACK {
            self.evict_to_cap(cap);
        }
    }

    fn evict_to_cap(&mut self, cap: usize) {
        if self.entries.len() <= cap {
            return;
        }
        let excess = self.entries.len() - cap;
        let mut items: Vec<(String, u64)> = self
            .entries
            .keys()
            .map(|k| (k.clone(), self.recency.get(k).copied().unwrap_or(0)))
            .collect();
        items.select_nth_unstable_by_key(excess - 1, |(_, seq)| *seq);
        for (key, _) in &items[..excess] {
            self.entries.remove(key);
            self.recency.remove(key);
        }
    }

    fn snapshot_bounded(&mut self, cap: usize) -> HashMap<String, V> {
        self.evict_to_cap(cap);
        self.entries.clone()
    }
}

#[derive(Debug, Clone)]
struct RapidApiNegativeEntry {
    status: String,
    error: String,
    recorded_at_sec: u64,
}

#[derive(Debug, Default)]
struct RapidApiNegativeCache {
    /// Keyed by trimmed RapidAPI key for 401/403/429 responses.
    key_cooldowns: HashMap<String, RapidApiNegativeEntry>,
    /// Keyed by `(trimmed_api_key, lowercase_trimmed_target)` for `not_found` and transport failures.
    target_cooldowns: HashMap<(String, String), RapidApiNegativeEntry>,
}

impl RapidApiNegativeCache {
    fn clear(&mut self) {
        self.key_cooldowns.clear();
        self.target_cooldowns.clear();
    }
}

static CACHE: OnceLock<Mutex<HashMap<String, PlayerMmrRecord>>> = OnceLock::new();
static PEAKS: OnceLock<Mutex<RecencyMap<HashMap<String, i32>>>> = OnceLock::new();
static KNOWN_PLAYERS: OnceLock<Mutex<RecencyMap<String>>> = OnceLock::new();
static DIRTY_STORES: OnceLock<Mutex<DirtyStoreState>> = OnceLock::new();
static STORE_FLUSHER_STARTED: OnceLock<()> = OnceLock::new();
static STORE_IO_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
static RAPIDAPI_NEG_CACHE: OnceLock<Mutex<RapidApiNegativeCache>> = OnceLock::new();
static HTTP_AGENT: OnceLock<ureq::Agent> = OnceLock::new();
static ENRICHMENT_HTTP_AGENT: OnceLock<ureq::Agent> = OnceLock::new();

#[cfg(test)]
static RAPIDAPI_BASE_OVERRIDE: OnceLock<Mutex<Option<String>>> = OnceLock::new();

#[cfg(test)]
pub(crate) static TEST_STORE_MUTEX: Mutex<()> = Mutex::new(());
#[cfg(test)]
static KNOWN_PLAYERS_LOCK_COUNT: AtomicUsize = AtomicUsize::new(0);
#[cfg(test)]
static CACHE_DISK_WRITE_COUNT: AtomicUsize = AtomicUsize::new(0);
#[cfg(test)]
static PEAKS_DISK_WRITE_COUNT: AtomicUsize = AtomicUsize::new(0);
#[cfg(test)]
static KNOWN_PLAYERS_DISK_WRITE_COUNT: AtomicUsize = AtomicUsize::new(0);

#[cfg(test)]
pub(crate) fn known_players_lock_count() -> usize {
    KNOWN_PLAYERS_LOCK_COUNT.load(Ordering::SeqCst)
}

#[cfg(test)]
pub(crate) fn reset_test_counters() {
    KNOWN_PLAYERS_LOCK_COUNT.store(0, Ordering::SeqCst);
    CACHE_DISK_WRITE_COUNT.store(0, Ordering::SeqCst);
    PEAKS_DISK_WRITE_COUNT.store(0, Ordering::SeqCst);
    KNOWN_PLAYERS_DISK_WRITE_COUNT.store(0, Ordering::SeqCst);
}

fn http_agent() -> &'static ureq::Agent {
    HTTP_AGENT.get_or_init(|| {
        ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(4))
            .timeout_read(Duration::from_secs(6))
            .timeout(Duration::from_secs(8))
            .build()
    })
}

fn enrichment_http_agent() -> &'static ureq::Agent {
    ENRICHMENT_HTTP_AGENT.get_or_init(|| {
        ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(2))
            .timeout_read(Duration::from_secs(SECONDARY_HTTP_TIMEOUT_SECS))
            .timeout(Duration::from_secs(SECONDARY_HTTP_TIMEOUT_SECS))
            .build()
    })
}

fn rapidapi_negative_cache() -> &'static Mutex<RapidApiNegativeCache> {
    RAPIDAPI_NEG_CACHE.get_or_init(|| Mutex::new(RapidApiNegativeCache::default()))
}

fn rapidapi_base_url() -> String {
    #[cfg(test)]
    {
        if let Some(override_base) = RAPIDAPI_BASE_OVERRIDE
            .get_or_init(|| Mutex::new(None))
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
        {
            return override_base.trim_end_matches('/').to_string();
        }
    }
    DEFAULT_RAPIDAPI_BASE.to_string()
}

fn now_sec() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn dirty_stores() -> &'static Mutex<DirtyStoreState> {
    DIRTY_STORES.get_or_init(|| Mutex::new(DirtyStoreState::default()))
}

fn store_io_lock() -> &'static Mutex<()> {
    STORE_IO_LOCK.get_or_init(|| Mutex::new(()))
}

fn prune_and_evict_cache(map: &mut HashMap<String, PlayerMmrRecord>, now: u64) {
    map.retain(|_, rec| {
        let ttl = if rec.status == "ok" {
            DEFAULT_CACHE_TTL_SECS
        } else {
            NEGATIVE_CACHE_TTL_SECS
        };
        now.saturating_sub(rec.fetched_at_sec) < ttl
    });
    if map.len() > MAX_CACHE_ENTRIES {
        let excess = map.len() - MAX_CACHE_ENTRIES;
        let mut items: Vec<(String, u64)> = map
            .iter()
            .map(|(k, rec)| (k.clone(), rec.fetched_at_sec))
            .collect();
        items.select_nth_unstable_by_key(excess - 1, |(_, ts)| *ts);
        for (key, _) in &items[..excess] {
            map.remove(key);
        }
    }
}

fn cache_map() -> &'static Mutex<HashMap<String, PlayerMmrRecord>> {
    CACHE.get_or_init(|| {
        let mut loaded = read_json_file(&mmr_cache_file())
            .and_then(|v| serde_json::from_value::<HashMap<String, PlayerMmrRecord>>(v).ok())
            .unwrap_or_default();
        prune_and_evict_cache(&mut loaded, now_sec());
        Mutex::new(loaded)
    })
}

fn peaks_map() -> &'static Mutex<RecencyMap<HashMap<String, i32>>> {
    PEAKS.get_or_init(|| {
        let loaded = read_json_file(&player_peaks_file())
            .and_then(|v| serde_json::from_value::<HashMap<String, HashMap<String, i32>>>(v).ok())
            .unwrap_or_default();
        Mutex::new(RecencyMap::from_entries(loaded, MAX_PEAKS_ENTRIES))
    })
}

fn known_players_map() -> &'static Mutex<RecencyMap<String>> {
    KNOWN_PLAYERS.get_or_init(|| {
        let loaded = read_json_file(&known_players_file())
            .and_then(|v| serde_json::from_value::<HashMap<String, String>>(v).ok())
            .unwrap_or_default();
        Mutex::new(RecencyMap::from_entries(loaded, MAX_KNOWN_PLAYERS_ENTRIES))
    })
}

fn flush_cache_store() {
    let _io = store_io_lock().lock().unwrap_or_else(|e| e.into_inner());
    let snapshot = {
        let mut guard = cache_map().lock().unwrap_or_else(|e| e.into_inner());
        prune_and_evict_cache(&mut guard, now_sec());
        guard.clone()
    };
    let _ = write_json_atomic(&mmr_cache_file(), &snapshot);
    #[cfg(test)]
    CACHE_DISK_WRITE_COUNT.fetch_add(1, Ordering::SeqCst);
}

fn flush_peaks_store() {
    let _io = store_io_lock().lock().unwrap_or_else(|e| e.into_inner());
    let snapshot = {
        let mut guard = peaks_map().lock().unwrap_or_else(|e| e.into_inner());
        guard.snapshot_bounded(MAX_PEAKS_ENTRIES)
    };
    let _ = write_json_atomic(&player_peaks_file(), &snapshot);
    #[cfg(test)]
    PEAKS_DISK_WRITE_COUNT.fetch_add(1, Ordering::SeqCst);
}

fn flush_known_players_store() {
    let _io = store_io_lock().lock().unwrap_or_else(|e| e.into_inner());
    let snapshot = {
        let mut guard = known_players_map().lock().unwrap_or_else(|e| e.into_inner());
        guard.snapshot_bounded(MAX_KNOWN_PLAYERS_ENTRIES)
    };
    let _ = write_json_atomic(&known_players_file(), &snapshot);
    #[cfg(test)]
    KNOWN_PLAYERS_DISK_WRITE_COUNT.fetch_add(1, Ordering::SeqCst);
}

fn mark_store_dirty(kind: StoreKind) {
    {
        let mut dirty = dirty_stores().lock().unwrap_or_else(|e| e.into_inner());
        match kind {
            StoreKind::Cache => dirty.cache_dirty = true,
            StoreKind::Peaks => dirty.peaks_dirty = true,
            StoreKind::KnownPlayers => dirty.known_players_dirty = true,
        }
        dirty.deadline = Some(Instant::now() + STORE_FLUSH_DEBOUNCE);
    }
    STORE_FLUSHER_STARTED.get_or_init(|| {
        std::thread::Builder::new()
            .name("mmr-store-flusher".into())
            .spawn(|| loop {
                std::thread::sleep(STORE_FLUSH_POLL);
                let (flush_cache, flush_peaks, flush_known) = {
                    let mut dirty = dirty_stores().lock().unwrap_or_else(|e| e.into_inner());
                    if dirty.deadline.is_some_and(|ts| Instant::now() >= ts) {
                        let flags = (
                            dirty.cache_dirty,
                            dirty.peaks_dirty,
                            dirty.known_players_dirty,
                        );
                        dirty.cache_dirty = false;
                        dirty.peaks_dirty = false;
                        dirty.known_players_dirty = false;
                        dirty.deadline = None;
                        flags
                    } else {
                        (false, false, false)
                    }
                };
                if flush_cache {
                    flush_cache_store();
                }
                if flush_peaks {
                    flush_peaks_store();
                }
                if flush_known {
                    flush_known_players_store();
                }
            })
            .ok();
    });
}

/// Synchronously flushes any dirty MMR stores (`mmr-cache.json`, `player-peaks.json`,
/// `known-players.json`) to disk and waits for any in-flight background flush to finish.
pub fn flush_all_stores() {
    let (flush_cache, flush_peaks, flush_known) = {
        let mut dirty = dirty_stores().lock().unwrap_or_else(|e| e.into_inner());
        let flags = (
            dirty.cache_dirty,
            dirty.peaks_dirty,
            dirty.known_players_dirty,
        );
        dirty.cache_dirty = false;
        dirty.peaks_dirty = false;
        dirty.known_players_dirty = false;
        dirty.deadline = None;
        flags
    };
    if flush_cache {
        flush_cache_store();
    }
    if flush_peaks {
        flush_peaks_store();
    }
    if flush_known {
        flush_known_players_store();
    }
    if !flush_cache && !flush_peaks && !flush_known {
        // Ensure any in-flight background flush completes before process exit
        let _io = store_io_lock().lock().unwrap_or_else(|e| e.into_inner());
    }
}

fn insert_cache_record(ckey: String, rec: PlayerMmrRecord) {
    {
        let mut guard = cache_map().lock().unwrap_or_else(|e| e.into_inner());
        guard.insert(ckey, rec);
        if guard.len() > MAX_CACHE_ENTRIES + EVICT_SLACK {
            prune_and_evict_cache(&mut guard, now_sec());
        }
    }
    mark_store_dirty(StoreKind::Cache);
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
        #[cfg(test)]
        KNOWN_PLAYERS_LOCK_COUNT.fetch_add(1, Ordering::SeqCst);
        let mut guard = known_players_map().lock().unwrap_or_else(|e| e.into_inner());
        if guard.entries.get(&key).map(String::as_str) != Some(clean_pid) {
            guard.insert(key, clean_pid.to_string(), MAX_KNOWN_PLAYERS_ENTRIES);
            true
        } else {
            guard.touch(&key);
            false
        }
    };
    if changed {
        mark_store_dirty(StoreKind::KnownPlayers);
    }
}

pub fn lookup_known_primary_id(name: &str) -> Option<String> {
    let key = name.trim().to_ascii_lowercase();
    #[cfg(test)]
    KNOWN_PLAYERS_LOCK_COUNT.fetch_add(1, Ordering::SeqCst);
    let mut guard = known_players_map().lock().unwrap_or_else(|e| e.into_inner());
    guard.get_and_touch(&key).cloned()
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
        let entry = guard.get_mut_or_insert_default(pk_key);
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

        if dirty && guard.entries.len() > MAX_PEAKS_ENTRIES + EVICT_SLACK {
            guard.evict_to_cap(MAX_PEAKS_ENTRIES);
        }
        dirty
    };

    if dirty {
        mark_store_dirty(StoreKind::Peaks);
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
    let resp = enrichment_http_agent()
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
    match http_agent()
        .get(&url)
        .set("Accept", "application/json")
        .set("User-Agent", "ScoreWings-RL-MMR-HUD/2.0")
        .call()
    {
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
    let trimmed_query = player_query.trim();
    let trimmed_key = rapidapi_key.trim();
    let target_key = (trimmed_key.to_string(), trimmed_query.to_ascii_lowercase());
    let now = now_sec();

    {
        let mut neg = rapidapi_negative_cache()
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Some(entry) = neg.key_cooldowns.get(trimmed_key) {
            if now.saturating_sub(entry.recorded_at_sec) < NEGATIVE_CACHE_TTL_SECS {
                return Err((entry.status.clone(), entry.error.clone()));
            }
            neg.key_cooldowns.remove(trimmed_key);
        }
        if let Some(entry) = neg.target_cooldowns.get(&target_key) {
            if now.saturating_sub(entry.recorded_at_sec) < NEGATIVE_CACHE_TTL_SECS {
                return Err((entry.status.clone(), entry.error.clone()));
            }
            neg.target_cooldowns.remove(&target_key);
        }
    }

    let url = format!(
        "{}/ranks/{}",
        rapidapi_base_url(),
        encode_uri_component(trimmed_query)
    );
    match enrichment_http_agent()
        .get(&url)
        .set("Accept", "application/json")
        .set("Accept-Encoding", "identity")
        .set("User-Agent", "ScoreWings-RL-MMR-HUD/2.0")
        .set("X-RapidAPI-Key", trimmed_key)
        .set("X-RapidAPI-Host", "rocket-league1.p.rapidapi.com")
        .call()
    {
        Ok(resp) => match resp.into_json::<Value>() {
            Ok(val) => {
                let playlists = parse_rapidapi_ranks_json(&val);
                if playlists.is_empty() {
                    let err: (String, String) = (
                        "not_found".into(),
                        format!("No RapidAPI profile found for '{player_query}'"),
                    );
                    let mut neg = rapidapi_negative_cache()
                        .lock()
                        .unwrap_or_else(|e| e.into_inner());
                    neg.target_cooldowns.insert(
                        target_key,
                        RapidApiNegativeEntry {
                            status: err.0.clone(),
                            error: err.1.clone(),
                            recorded_at_sec: now_sec(),
                        },
                    );
                    Err(err)
                } else {
                    Ok(playlists)
                }
            }
            Err(e) => Err(("error".into(), format!("Invalid RapidAPI response: {e}"))),
        },
        Err(ureq::Error::Status(401 | 403, _)) => {
            let err: (String, String) = (
                "needs_id_or_key".into(),
                "RapidAPI key rejected (401/403). Verify key & subscription in Settings.".into(),
            );
            let mut neg = rapidapi_negative_cache()
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            neg.key_cooldowns.insert(
                trimmed_key.to_string(),
                RapidApiNegativeEntry {
                    status: err.0.clone(),
                    error: err.1.clone(),
                    recorded_at_sec: now_sec(),
                },
            );
            Err(err)
        }
        Err(ureq::Error::Status(429, _)) => {
            let err: (String, String) = (
                "rate_limited".into(),
                "RapidAPI quota/rate limit reached.".into(),
            );
            let mut neg = rapidapi_negative_cache()
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            neg.key_cooldowns.insert(
                trimmed_key.to_string(),
                RapidApiNegativeEntry {
                    status: err.0.clone(),
                    error: err.1.clone(),
                    recorded_at_sec: now_sec(),
                },
            );
            Err(err)
        }
        Err(ureq::Error::Status(code, _)) => Err(("error".into(), format!("RapidAPI HTTP {code}"))),
        Err(ureq::Error::Transport(t)) => {
            let err: (String, String) = ("error".into(), format!("RapidAPI network error: {t}"));
            let mut neg = rapidapi_negative_cache()
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            neg.target_cooldowns.insert(
                target_key,
                RapidApiNegativeEntry {
                    status: err.0.clone(),
                    error: err.1.clone(),
                    recorded_at_sec: now_sec(),
                },
            );
            Err(err)
        }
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
            let ttl = if cached.status == "ok" {
                DEFAULT_CACHE_TTL_SECS
            } else {
                NEGATIVE_CACHE_TTL_SECS
            };
            if now.saturating_sub(cached.fetched_at_sec) < ttl {
                let mut cloned = cached.clone();
                cloned.from_cache = true;
                return cloned;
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

    let mut precomputed_rapid_res: Option<Result<Vec<PlaylistRating>, (String, String)>> = None;

    // 1. Primary path: Live PsyNet MMR via mmr-api-v2 (zero API key, ~250ms, exact cross-platform ID!)
    if let Some(ref pid) = resolved_pid {
        let (psynet_res, rapid_res) = if let Some(rkey) = rapid_key {
            let rapid_target = if !clean_name.is_empty() && !clean_name.contains('|') {
                clean_name
            } else {
                pid.split('|').nth(1).unwrap_or(pid)
            };
            std::thread::scope(|s| {
                let rapid_handle = s.spawn(|| query_rapidapi_ranks(rapid_target, rkey));
                let psynet = query_mmr_api_v2(api_base, pid);
                let rapid = rapid_handle
                    .join()
                    .unwrap_or_else(|_| Err(("error".into(), "RapidAPI worker panicked".into())));
                (psynet, Some(rapid))
            })
        } else {
            (query_mmr_api_v2(api_base, pid), None)
        };

        match psynet_res {
            Ok(mut playlists) => {
                // Optional enrichment: if user added a RapidAPI key, merge external all-time Peak / GP / Streak
                if let Some(Ok(extra)) = rapid_res {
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
                insert_cache_record(ckey, rec.clone());
                return rec;
            }
            Err((st, err)) => {
                // If RapidAPI is configured and PsyNet lookup failed, reuse the already-completed RapidAPI result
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
                    insert_cache_record(ckey, rec.clone());
                    return rec;
                }
                precomputed_rapid_res = rapid_res;
            }
        }
    }

    // 2. Secondary path: Optional RapidAPI (`rocket-league1.p.rapidapi.com`) for unseen Epic/PSN/Xbox display names
    if let Some(rkey) = rapid_key {
        let rapid_fallback =
            precomputed_rapid_res.unwrap_or_else(|| query_rapidapi_ranks(clean_name, rkey));
        match rapid_fallback {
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
                insert_cache_record(ckey, rec.clone());
                return rec;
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
                insert_cache_record(ckey, rec.clone());
                return rec;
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
    insert_cache_record(ckey, rec.clone());
    rec
}

pub fn clear_cache() {
    {
        let mut guard = cache_map().lock().unwrap_or_else(|e| e.into_inner());
        guard.clear();
    }
    {
        let mut rapid_guard = rapidapi_negative_cache()
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        rapid_guard.clear();
    }
    {
        let mut dirty = dirty_stores().lock().unwrap_or_else(|e| e.into_inner());
        dirty.cache_dirty = false;
        if !dirty.peaks_dirty && !dirty.known_players_dirty {
            dirty.deadline = None;
        }
    }
    flush_cache_store();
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

    fn sample_record(name: &str, status: &str, fetched_at_sec: u64) -> PlayerMmrRecord {
        PlayerMmrRecord {
            lookup_name: name.to_string(),
            primary_id: Some(format!("Steam|{name}|0")),
            platform: Some("steam".into()),
            status: status.to_string(),
            error: None,
            provider: Some("psynet_live".into()),
            playlists: vec![],
            fetched_at_sec,
            from_cache: false,
        }
    }

    fn spawn_mock_mmr_server(expected_requests: usize) -> (String, std::thread::JoinHandle<()>) {
        use std::io::{Read, Write};
        use std::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock server");
        let addr = listener.local_addr().expect("local_addr");
        let body = r#"{"playlists":[{"id":11,"mmr":1420,"tier":18,"division":2}]}"#;
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        let handle = std::thread::spawn(move || {
            for _ in 0..expected_requests {
                if let Ok((mut stream, _)) = listener.accept() {
                    let mut buf = [0u8; 1024];
                    let _ = stream.read(&mut buf);
                    let _ = stream.write_all(response.as_bytes());
                    let _ = stream.flush();
                }
            }
        });
        (format!("http://{addr}"), handle)
    }

    #[test]
    fn concurrent_8_player_lookup_coalesces_dirty_writes_in_debounce_window() {
        let _guard = TEST_STORE_MUTEX.lock().unwrap_or_else(|e| e.into_inner());
        flush_all_stores();
        clear_cache();
        {
            let mut p = peaks_map().lock().unwrap_or_else(|e| e.into_inner());
            p.entries.clear();
            p.recency.clear();
            let mut k = known_players_map().lock().unwrap_or_else(|e| e.into_inner());
            k.entries.clear();
            k.recency.clear();
        }
        flush_all_stores();
        reset_test_counters();

        let (base_url, server_handle) = spawn_mock_mmr_server(8);
        let opts = LookupOptions {
            mmr_api_base: Some(base_url),
            rapidapi_key: None,
        };

        let results: Vec<PlayerMmrRecord> = std::thread::scope(|s| {
            let handles: Vec<_> = (0..8)
                .map(|i| {
                    let opts_ref = &opts;
                    s.spawn(move || {
                        let name = format!("BurstPlayer{i}");
                        let pid = format!("Steam|7656119800000010{i}|0");
                        lookup_player_mmr_with_id(&name, Some(&pid), Some("steam"), opts_ref, true)
                    })
                })
                .collect();
            handles.into_iter().map(|h| h.join().unwrap()).collect()
        });
        let _ = server_handle.join();

        assert_eq!(results.len(), 8);
        assert!(results.iter().all(|r| r.status == "ok"));

        // Immediately after burst: writes are debounced, not performed inside mutex guards
        assert_eq!(CACHE_DISK_WRITE_COUNT.load(Ordering::SeqCst), 0);
        assert_eq!(PEAKS_DISK_WRITE_COUNT.load(Ordering::SeqCst), 0);
        assert_eq!(KNOWN_PLAYERS_DISK_WRITE_COUNT.load(Ordering::SeqCst), 0);

        // Wait for the background flusher to fire after the debounce window
        let wait_start = Instant::now();
        while wait_start.elapsed() < Duration::from_secs(3) {
            if CACHE_DISK_WRITE_COUNT.load(Ordering::SeqCst) >= 1
                && PEAKS_DISK_WRITE_COUNT.load(Ordering::SeqCst) >= 1
                && KNOWN_PLAYERS_DISK_WRITE_COUNT.load(Ordering::SeqCst) >= 1
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        // Sleep briefly to ensure no duplicate flushes occur
        std::thread::sleep(Duration::from_millis(250));

        assert_eq!(
            CACHE_DISK_WRITE_COUNT.load(Ordering::SeqCst),
            1,
            "Expected at most 1 cache write for 8 concurrent lookups"
        );
        assert_eq!(
            PEAKS_DISK_WRITE_COUNT.load(Ordering::SeqCst),
            1,
            "Expected at most 1 peaks write for 8 concurrent lookups"
        );
        assert_eq!(
            KNOWN_PLAYERS_DISK_WRITE_COUNT.load(Ordering::SeqCst),
            1,
            "Expected at most 1 known-players write for 8 concurrent lookups"
        );

        let disk_cache: HashMap<String, PlayerMmrRecord> =
            serde_json::from_value(read_json_file(&mmr_cache_file()).unwrap()).unwrap();
        for i in 0..8 {
            let key = format!("pid:steam|7656119800000010{i}|0");
            assert!(disk_cache.contains_key(&key), "Missing {key} on disk");
        }
    }

    #[test]
    fn eviction_and_ttl_caps_all_three_stores_on_load_and_flush() {
        let _guard = TEST_STORE_MUTEX.lock().unwrap_or_else(|e| e.into_inner());
        flush_all_stores();

        // 1. Direct cache TTL + capacity pruning (as used on load and before flush)
        let now = now_sec();
        let mut cache_sample = HashMap::new();
        cache_sample.insert(
            "expired_ok".into(),
            sample_record("expired_ok", "ok", now - DEFAULT_CACHE_TTL_SECS - 5),
        );
        cache_sample.insert(
            "expired_neg".into(),
            sample_record("expired_neg", "not_found", now - NEGATIVE_CACHE_TTL_SECS - 5),
        );
        for i in 0..550u64 {
            cache_sample.insert(
                format!("fresh_{i:04}"),
                sample_record(&format!("fresh_{i:04}"), "ok", now - 550 + i),
            );
        }
        prune_and_evict_cache(&mut cache_sample, now);
        assert!(!cache_sample.contains_key("expired_ok"));
        assert!(!cache_sample.contains_key("expired_neg"));
        assert_eq!(cache_sample.len(), MAX_CACHE_ENTRIES);
        assert!(!cache_sample.contains_key("fresh_0000"));
        assert!(cache_sample.contains_key("fresh_0549"));

        // 2. Direct load-time eviction for RecencyMap
        let mut oversized_known = HashMap::new();
        for i in 0..2050 {
            oversized_known.insert(format!("load_{i:04}"), format!("Steam|{i}|0"));
        }
        let loaded_known = RecencyMap::from_entries(oversized_known, MAX_KNOWN_PLAYERS_ENTRIES);
        assert_eq!(loaded_known.entries.len(), MAX_KNOWN_PLAYERS_ENTRIES);

        // 3. Live store eviction + persistence for CACHE, PEAKS, KNOWN_PLAYERS
        clear_cache();
        {
            let mut c = cache_map().lock().unwrap_or_else(|e| e.into_inner());
            c.clear();
            for i in 0..530u64 {
                c.insert(
                    format!("live_cache_{i:04}"),
                    sample_record(&format!("live_cache_{i:04}"), "ok", now - 530 + i),
                );
            }
        }
        mark_store_dirty(StoreKind::Cache);

        {
            let mut p = peaks_map().lock().unwrap_or_else(|e| e.into_inner());
            p.entries.clear();
            p.recency.clear();
            p.clock = 0;
            for i in 0..2040 {
                let mut m = HashMap::new();
                m.insert("ranked_2v2".into(), 1000 + i as i32);
                p.insert(format!("peak_player_{i:04}"), m, MAX_PEAKS_ENTRIES);
            }
            // Touch an early entry so recency tracking preserves it
            p.touch("peak_player_0000");
        }
        mark_store_dirty(StoreKind::Peaks);

        {
            let mut k = known_players_map().lock().unwrap_or_else(|e| e.into_inner());
            k.entries.clear();
            k.recency.clear();
            k.clock = 0;
            for i in 0..2040 {
                k.insert(
                    format!("known_player_{i:04}"),
                    format!("Steam|765611980000{i:04}|0"),
                    MAX_KNOWN_PLAYERS_ENTRIES,
                );
            }
        }
        // Touch an early entry via public lookup API
        assert!(lookup_known_primary_id("known_player_0000").is_some());
        mark_store_dirty(StoreKind::KnownPlayers);

        flush_all_stores();

        let disk_cache: HashMap<String, PlayerMmrRecord> =
            serde_json::from_value(read_json_file(&mmr_cache_file()).unwrap()).unwrap();
        assert_eq!(disk_cache.len(), MAX_CACHE_ENTRIES);
        assert!(!disk_cache.contains_key("live_cache_0000"));
        assert!(disk_cache.contains_key("live_cache_0529"));

        let disk_peaks: HashMap<String, HashMap<String, i32>> =
            serde_json::from_value(read_json_file(&player_peaks_file()).unwrap()).unwrap();
        assert_eq!(disk_peaks.len(), MAX_PEAKS_ENTRIES);
        assert!(disk_peaks.contains_key("peak_player_0000"));
        assert!(!disk_peaks.contains_key("peak_player_0001"));

        let disk_known: HashMap<String, String> =
            serde_json::from_value(read_json_file(&known_players_file()).unwrap()).unwrap();
        assert_eq!(disk_known.len(), MAX_KNOWN_PLAYERS_ENTRIES);
        assert!(disk_known.contains_key("known_player_0000"));
        assert!(!disk_known.contains_key("known_player_0001"));
    }

    #[test]
    fn flush_all_stores_persists_dirty_updates_and_clear_cache_clears_memory_and_disk() {
        let _guard = TEST_STORE_MUTEX.lock().unwrap_or_else(|e| e.into_inner());
        flush_all_stores();
        clear_cache();

        let now = now_sec();
        insert_cache_record(
            "pid:steam|76561198999999999|0".into(),
            sample_record("FlushTarget", "ok", now),
        );
        let mut playlists = vec![PlaylistRating {
            key: PlaylistKey::Ranked2v2,
            name: "Ranked Doubles 2v2".into(),
            rating: 1555,
            tier_name: "Grand Champion I".into(),
            division_name: "Division II".into(),
            peak_rating: None,
            peak_source: None,
            matches_played: None,
            win_streak: None,
        }];
        apply_and_persist_peaks("Steam|76561198999999999|0", &mut playlists);
        remember_player_identity("FlushTarget", "Steam|76561198999999999|0");

        flush_all_stores();

        let disk_cache: HashMap<String, PlayerMmrRecord> =
            serde_json::from_value(read_json_file(&mmr_cache_file()).unwrap()).unwrap();
        assert!(disk_cache.contains_key("pid:steam|76561198999999999|0"));

        let disk_peaks: HashMap<String, HashMap<String, i32>> =
            serde_json::from_value(read_json_file(&player_peaks_file()).unwrap()).unwrap();
        assert_eq!(
            disk_peaks
                .get("steam|76561198999999999|0")
                .and_then(|m| m.get("ranked_2v2"))
                .copied(),
            Some(1555)
        );

        let disk_known: HashMap<String, String> =
            serde_json::from_value(read_json_file(&known_players_file()).unwrap()).unwrap();
        assert_eq!(
            disk_known.get("flushtarget").map(String::as_str),
            Some("Steam|76561198999999999|0")
        );

        // Now verify clear_cache() clears both memory and disk immediately
        clear_cache();
        assert!(cache_map()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_empty());
        let cleared_disk: HashMap<String, PlayerMmrRecord> =
            serde_json::from_value(read_json_file(&mmr_cache_file()).unwrap()).unwrap();
        assert!(cleared_disk.is_empty());
    }

    #[test]
    fn benchmark_8_thread_concurrent_writes_before_vs_after() {
        let _guard = TEST_STORE_MUTEX.lock().unwrap_or_else(|e| e.into_inner());
        flush_all_stores();

        // --- BEFORE: synchronous serde_json::to_value + write_json_atomic inside Mutex on 2000-entry store ---
        let mut baseline_map = HashMap::with_capacity(MAX_KNOWN_PLAYERS_ENTRIES);
        for i in 0..MAX_KNOWN_PLAYERS_ENTRIES {
            baseline_map.insert(
                format!("bench_seed_{i:04}"),
                format!("Steam|765611981000{i:04}|0"),
            );
        }
        let baseline_mutex = Mutex::new(baseline_map);
        let baseline_path = std::env::temp_dir().join(format!(
            "rl-mmr-bench-before-{}.json",
            std::process::id()
        ));
        let before_writes = AtomicUsize::new(0);

        let before_start = Instant::now();
        let before_thread_times: Vec<Duration> = std::thread::scope(|s| {
            let handles: Vec<_> = (0..8)
                .map(|i| {
                    let m = &baseline_mutex;
                    let p = &baseline_path;
                    let w = &before_writes;
                    s.spawn(move || {
                        let t0 = Instant::now();
                        let mut guard = m.lock().unwrap_or_else(|e| e.into_inner());
                        guard.insert(
                            format!("bench_new_{i}"),
                            format!("Steam|765611989900000{i}|0"),
                        );
                        if let Ok(val) = serde_json::to_value(&*guard) {
                            let _ = write_json_atomic(p, &val);
                            w.fetch_add(1, Ordering::SeqCst);
                        }
                        t0.elapsed()
                    })
                })
                .collect();
            handles.into_iter().map(|h| h.join().unwrap()).collect()
        });
        let before_elapsed = before_start.elapsed();
        let before_max_thread = before_thread_times.into_iter().max().unwrap_or_default();
        let before_write_count = before_writes.load(Ordering::SeqCst);
        let _ = std::fs::remove_file(&baseline_path);

        // --- AFTER: debounced dirty-flag signaling outside lock + single direct-serialized flush ---
        {
            let mut k = known_players_map().lock().unwrap_or_else(|e| e.into_inner());
            k.entries.clear();
            k.recency.clear();
            k.clock = 0;
            for i in 0..MAX_KNOWN_PLAYERS_ENTRIES {
                k.insert(
                    format!("bench_seed_{i:04}"),
                    format!("Steam|765611981000{i:04}|0"),
                    MAX_KNOWN_PLAYERS_ENTRIES,
                );
            }
        }
        flush_all_stores();
        reset_test_counters();

        let after_start = Instant::now();
        let after_thread_times: Vec<Duration> = std::thread::scope(|s| {
            let handles: Vec<_> = (0..8)
                .map(|i| {
                    s.spawn(move || {
                        let t0 = Instant::now();
                        remember_player_identity(
                            &format!("bench_new_{i}"),
                            &format!("Steam|765611989900000{i}|0"),
                        );
                        t0.elapsed()
                    })
                })
                .collect();
            handles.into_iter().map(|h| h.join().unwrap()).collect()
        });
        let after_elapsed = after_start.elapsed();
        let after_max_thread = after_thread_times.into_iter().max().unwrap_or_default();

        // Coalesced single flush after burst
        flush_all_stores();
        let after_write_count = KNOWN_PLAYERS_DISK_WRITE_COUNT.load(Ordering::SeqCst);

        println!(
            "BENCHMARK (2000-entry store, 8 concurrent threads):\n  BEFORE (sync in mutex): burst={:?}, max_thread={:?}, disk_writes={}\n  AFTER  (debounced):     burst={:?}, max_thread={:?}, disk_writes={}",
            before_elapsed,
            before_max_thread,
            before_write_count,
            after_elapsed,
            after_max_thread,
            after_write_count
        );

        assert_eq!(before_write_count, 8);
        assert_eq!(after_write_count, 1);
        assert!(
            after_elapsed < before_elapsed,
            "Expected debounced burst ({after_elapsed:?}) to be faster than synchronous burst ({before_elapsed:?})"
        );
    }

    struct RapidApiOverrideGuard;

    impl RapidApiOverrideGuard {
        fn set(base_url: String) -> Self {
            *RAPIDAPI_BASE_OVERRIDE
                .get_or_init(|| Mutex::new(None))
                .lock()
                .unwrap_or_else(|e| e.into_inner()) = Some(base_url);
            Self
        }
    }

    impl Drop for RapidApiOverrideGuard {
        fn drop(&mut self) {
            *RAPIDAPI_BASE_OVERRIDE
                .get_or_init(|| Mutex::new(None))
                .lock()
                .unwrap_or_else(|e| e.into_inner()) = None;
        }
    }

    struct MockHttpServer {
        base_url: String,
        hits: std::sync::Arc<std::sync::atomic::AtomicUsize>,
        stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
        addr: std::net::SocketAddr,
        handle: Option<std::thread::JoinHandle<()>>,
    }

    impl MockHttpServer {
        fn start<F>(handler: F) -> Self
        where
            F: Fn(usize, &str) -> (u16, String, Duration) + Send + Sync + 'static,
        {
            use std::io::{Read, Write};
            use std::net::TcpListener;
            use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
            use std::sync::Arc;

            let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock TcpListener");
            let addr = listener.local_addr().expect("mock local_addr");
            let hits = Arc::new(AtomicUsize::new(0));
            let stop = Arc::new(AtomicBool::new(false));
            let hits_bg = Arc::clone(&hits);
            let stop_bg = Arc::clone(&stop);
            let handler = Arc::new(handler);

            let handle = std::thread::spawn(move || {
                for stream in listener.incoming() {
                    if stop_bg.load(Ordering::SeqCst) {
                        break;
                    }
                    let Ok(mut stream) = stream else {
                        break;
                    };
                    if stop_bg.load(Ordering::SeqCst) {
                        break;
                    }
                    let hits_req = Arc::clone(&hits_bg);
                    let handler_req = Arc::clone(&handler);
                    std::thread::spawn(move || {
                        let _ = stream.set_read_timeout(Some(Duration::from_millis(250)));
                        let mut buf = [0u8; 4096];
                        let n = stream.read(&mut buf).unwrap_or(0);
                        let req_text = String::from_utf8_lossy(&buf[..n]).to_string();
                        let count = hits_req.fetch_add(1, Ordering::SeqCst) + 1;
                        let (status, body, delay) = handler_req(count, &req_text);
                        if !delay.is_zero() {
                            std::thread::sleep(delay);
                        }
                        let reason = match status {
                            200 => "OK",
                            401 => "Unauthorized",
                            403 => "Forbidden",
                            429 => "Too Many Requests",
                            500 => "Internal Server Error",
                            _ => "Status",
                        };
                        let resp = format!(
                            "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                            body.len()
                        );
                        let _ = stream.write_all(resp.as_bytes());
                        let _ = stream.flush();
                    });
                }
            });

            Self {
                base_url: format!("http://{addr}"),
                hits,
                stop,
                addr,
                handle: Some(handle),
            }
        }

        fn hit_count(&self) -> usize {
            self.hits.load(std::sync::atomic::Ordering::SeqCst)
        }
    }

    impl Drop for MockHttpServer {
        fn drop(&mut self) {
            self.stop.store(true, std::sync::atomic::Ordering::SeqCst);
            let _ = std::net::TcpStream::connect(self.addr);
            if let Some(h) = self.handle.take() {
                let _ = h.join();
            }
        }
    }

    fn sample_psynet_2v2_body() -> String {
        json!({
            "playlists": [
                { "id": 11, "mmr": 1280, "tier": 17, "division": 1 }
            ]
        })
        .to_string()
    }

    fn sample_rapidapi_2v2_body() -> String {
        json!({
            "ranks": [
                {
                    "playlist": "Competitive 2v2",
                    "playlistId": 11,
                    "mmr": 1280,
                    "rank": "Champion II",
                    "division": 2,
                    "peak_mmr": 1445,
                    "matches_played": 64,
                    "streak": 4
                }
            ]
        })
        .to_string()
    }

    #[test]
    fn parallel_psynet_and_rapidapi_lookup_runs_concurrently() {
        let _lock = TEST_STORE_MUTEX.lock().unwrap_or_else(|e| e.into_inner());
        clear_cache();

        let psynet = MockHttpServer::start(|_, _| {
            (200, sample_psynet_2v2_body(), Duration::from_millis(250))
        });
        let rapid = MockHttpServer::start(|_, _| {
            (200, sample_rapidapi_2v2_body(), Duration::from_millis(250))
        });
        let _override = RapidApiOverrideGuard::set(rapid.base_url.clone());

        let opts = LookupOptions {
            mmr_api_base: Some(psynet.base_url.clone()),
            rapidapi_key: Some("test-parallel-key".into()),
        };

        let start = std::time::Instant::now();
        let rec = lookup_player_mmr_with_id(
            "ParallelPlayer",
            Some("Steam|76561198000000101|0"),
            Some("steam"),
            &opts,
            true,
        );
        let elapsed = start.elapsed();

        assert_eq!(rec.status, "ok");
        assert_eq!(rec.provider.as_deref(), Some("psynet_live"));
        assert_eq!(psynet.hit_count(), 1);
        assert_eq!(rapid.hit_count(), 1);

        let r2 = rec
            .playlists
            .iter()
            .find(|p| p.key == PlaylistKey::Ranked2v2)
            .expect("expected 2v2 playlist");
        assert_eq!(r2.rating, 1280);
        assert_eq!(r2.peak_rating, Some(1445));
        assert_eq!(r2.peak_source.as_deref(), Some("tracker"));
        assert_eq!(r2.matches_played, Some(64));
        assert_eq!(r2.win_streak, Some(4));

        // Two 250ms endpoints running in parallel should finish well under 400ms (sequential >= 500ms)
        assert!(
            elapsed < Duration::from_millis(400),
            "Expected parallel lookup < 400ms, got {:?}",
            elapsed
        );
    }

    #[test]
    fn rapidapi_timeout_still_returns_valid_psynet_record_and_caches_failure() {
        let _lock = TEST_STORE_MUTEX.lock().unwrap_or_else(|e| e.into_inner());
        clear_cache();

        let psynet = MockHttpServer::start(|_, _| {
            (200, sample_psynet_2v2_body(), Duration::from_millis(15))
        });
        let rapid = MockHttpServer::start(|_, _| {
            // Exceeds SECONDARY_HTTP_TIMEOUT_SECS (3s), well below primary 8s timeout
            (200, sample_rapidapi_2v2_body(), Duration::from_secs(5))
        });
        let _override = RapidApiOverrideGuard::set(rapid.base_url.clone());

        let opts = LookupOptions {
            mmr_api_base: Some(psynet.base_url.clone()),
            rapidapi_key: Some("test-timeout-key".into()),
        };

        let start = std::time::Instant::now();
        let rec = lookup_player_mmr_with_id(
            "TimeoutPlayer",
            Some("Steam|76561198000000102|0"),
            Some("steam"),
            &opts,
            true,
        );
        let elapsed = start.elapsed();

        assert_eq!(rec.status, "ok");
        assert_eq!(rec.provider.as_deref(), Some("psynet_live"));
        assert_eq!(rec.playlists.len(), 1);
        assert_eq!(rec.playlists[0].rating, 1280);
        assert_eq!(rec.playlists[0].peak_source.as_deref(), Some("observed"));
        assert_eq!(rapid.hit_count(), 1);
        assert!(
            elapsed < Duration::from_millis(4500),
            "Expected 3s enrichment timeout cap (< 4.5s), got {:?}",
            elapsed
        );

        // Second forced lookup should skip RapidAPI via per-target negative cache and return immediately
        let second_start = std::time::Instant::now();
        let rec2 = lookup_player_mmr_with_id(
            "TimeoutPlayer",
            Some("Steam|76561198000000102|0"),
            Some("steam"),
            &opts,
            true,
        );
        let second_elapsed = second_start.elapsed();
        assert_eq!(rec2.status, "ok");
        assert_eq!(rapid.hit_count(), 1, "Expected RapidAPI target cooldown to skip second request");
        assert!(
            second_elapsed < Duration::from_millis(500),
            "Expected cached RapidAPI failure to avoid waiting, got {:?}",
            second_elapsed
        );
    }

    #[test]
    fn psynet_failure_reuses_parallel_rapidapi_result_without_second_call() {
        let _lock = TEST_STORE_MUTEX.lock().unwrap_or_else(|e| e.into_inner());
        clear_cache();

        let psynet = MockHttpServer::start(|_, _| {
            (500, r#"{"error":"upstream failed"}"#.into(), Duration::from_millis(20))
        });
        let rapid = MockHttpServer::start(|_, _| {
            (200, sample_rapidapi_2v2_body(), Duration::from_millis(30))
        });
        let _override = RapidApiOverrideGuard::set(rapid.base_url.clone());

        let opts = LookupOptions {
            mmr_api_base: Some(psynet.base_url.clone()),
            rapidapi_key: Some("test-fallback-key".into()),
        };

        let rec = lookup_player_mmr_with_id(
            "FallbackPlayer",
            Some("Steam|76561198000000103|0"),
            Some("steam"),
            &opts,
            true,
        );

        assert_eq!(rec.status, "ok");
        assert_eq!(rec.provider.as_deref(), Some("rapidapi"));
        assert_eq!(psynet.hit_count(), 1);
        assert_eq!(
            rapid.hit_count(),
            1,
            "Expected RapidAPI fallback to reuse the parallel response without a second HTTP call"
        );
        assert_eq!(rec.playlists[0].rating, 1280);
        assert_eq!(rec.playlists[0].peak_rating, Some(1445));
    }

    #[test]
    fn rapidapi_cooldowns_skip_repeated_calls_and_clear_on_key_change_or_reset() {
        let _lock = TEST_STORE_MUTEX.lock().unwrap_or_else(|e| e.into_inner());
        clear_cache();

        // 1. Key-level cooldown on 401/403/429
        let rapid = MockHttpServer::start(|_, req| {
            if req.contains("X-RapidAPI-Key: bad-key-401") {
                (401, r#"{"message":"unauthorized"}"#.into(), Duration::ZERO)
            } else if req.contains("X-RapidAPI-Key: rate-limited-key") {
                (429, r#"{"message":"too many requests"}"#.into(), Duration::ZERO)
            } else if req.contains("/ranks/GhostPlayer") {
                (200, r#"{"ranks":[]}"#.into(), Duration::ZERO)
            } else {
                (200, sample_rapidapi_2v2_body(), Duration::ZERO)
            }
        });
        let _override = RapidApiOverrideGuard::set(rapid.base_url.clone());

        let err1 = query_rapidapi_ranks("PlayerOne", "bad-key-401").unwrap_err();
        assert_eq!(err1.0, "needs_id_or_key");
        assert_eq!(rapid.hit_count(), 1);

        // Different target with the same rejected key must hit cooldown without network call
        let err2 = query_rapidapi_ranks("PlayerTwo", "bad-key-401").unwrap_err();
        assert_eq!(err2.0, "needs_id_or_key");
        assert_eq!(rapid.hit_count(), 1);

        // 429 key cooldown
        let rl1 = query_rapidapi_ranks("PlayerOne", "rate-limited-key").unwrap_err();
        assert_eq!(rl1.0, "rate_limited");
        assert_eq!(rapid.hit_count(), 2);
        let rl2 = query_rapidapi_ranks("PlayerThree", "rate-limited-key").unwrap_err();
        assert_eq!(rl2.0, "rate_limited");
        assert_eq!(rapid.hit_count(), 2);

        // Replacing the API key bypasses the old key cooldown immediately
        let ok = query_rapidapi_ranks("PlayerOne", "good-key").expect("new key should succeed");
        assert_eq!(ok.len(), 1);
        assert_eq!(rapid.hit_count(), 3);

        // 2. Per-target cooldown on not_found
        let nf1 = query_rapidapi_ranks("GhostPlayer", "good-key").unwrap_err();
        assert_eq!(nf1.0, "not_found");
        assert_eq!(rapid.hit_count(), 4);

        let nf2 = query_rapidapi_ranks("ghostplayer", "good-key").unwrap_err();
        assert_eq!(nf2.0, "not_found");
        assert_eq!(rapid.hit_count(), 4, "Expected case-insensitive target cooldown hit");

        // 3. clear_cache() clears both key and target cooldowns immediately
        clear_cache();
        let _ = query_rapidapi_ranks("GhostPlayer", "good-key");
        assert_eq!(rapid.hit_count(), 5, "Expected clear_cache to clear target cooldown");
        let _ = query_rapidapi_ranks("PlayerOne", "bad-key-401");
        assert_eq!(rapid.hit_count(), 6, "Expected clear_cache to clear key cooldown");
    }
}
