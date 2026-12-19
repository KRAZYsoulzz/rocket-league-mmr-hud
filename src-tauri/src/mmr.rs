use crate::scoreboard::PlaylistKey;
use crate::storage::{mmr_cache_file, read_json_file, write_json_atomic};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const DEFAULT_CACHE_TTL_SECS: u64 = 15 * 60;
const PLATFORMS: &[&str] = &["epic", "xbl", "psn", "steam"];

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistRating {
    pub key: PlaylistKey,
    pub name: String,
    pub rating: i32,
    pub tier_name: String,
    pub division_name: String,
    pub peak_rating: Option<i32>,
    pub matches_played: Option<i32>,
    pub win_streak: Option<i32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayerMmrRecord {
    pub lookup_name: String,
    pub platform: Option<String>,
    pub status: String, // "ok" | "not_found" | "rate_limited" | "blocked" | "needs_api_key" | "error"
    pub error: Option<String>,
    pub playlists: Vec<PlaylistRating>,
    pub fetched_at_sec: u64,
    pub from_cache: bool,
}

static CACHE: OnceLock<Mutex<HashMap<String, PlayerMmrRecord>>> = OnceLock::new();

fn now_sec() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn cache_map() -> &'static Mutex<HashMap<String, PlayerMmrRecord>> {
    CACHE.get_or_init(|| {
        let mut loaded: HashMap<String, PlayerMmrRecord> = HashMap::new();
        if let Some(val) = read_json_file(&mmr_cache_file()) {
            if let Ok(map) = serde_json::from_value::<HashMap<String, PlayerMmrRecord>>(val) {
                loaded = map;
            }
        }
        Mutex::new(loaded)
    })
}

fn persist_cache(map: &HashMap<String, PlayerMmrRecord>) {
    if let Ok(val) = serde_json::to_value(map) {
        let _ = write_json_atomic(&mmr_cache_file(), &val);
    }
}

fn cache_key(name: &str, platform: Option<&str>) -> String {
    match platform {
        Some(p) if !p.is_empty() && p != "auto" => format!("{}:{}", p.to_ascii_lowercase(), name.to_ascii_lowercase()),
        _ => format!("auto:{}", name.to_ascii_lowercase()),
    }
}

fn encode_uri_segment(input: &str) -> String {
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

pub fn parse_trn_profile_json(val: &Value) -> Vec<PlaylistRating> {
    let mut ratings = Vec::new();
    let Some(segments) = val
        .get("data")
        .and_then(|d| d.get("segments"))
        .and_then(|s| s.as_array())
    else {
        return ratings;
    };

    for seg in segments {
        let seg_type = seg.get("type").and_then(|t| t.as_str()).unwrap_or("");
        if seg_type != "playlist" {
            continue;
        }
        let name = seg
            .get("metadata")
            .and_then(|m| m.get("name"))
            .and_then(|n| n.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        if name.is_empty() {
            continue;
        }
        let key = PlaylistKey::from_tracker_name(&name);
        let stats = seg.get("stats");
        let rating = stats
            .and_then(|s| s.get("rating"))
            .and_then(|r| r.get("value"))
            .and_then(|v| v.as_f64())
            .map(|f| f.round() as i32);
        let Some(rating) = rating else {
            continue;
        };

        let tier_name = stats
            .and_then(|s| s.get("tier"))
            .and_then(|t| t.get("metadata"))
            .and_then(|m| m.get("name"))
            .and_then(|n| n.as_str())
            .unwrap_or("Unranked")
            .to_string();

        let division_name = stats
            .and_then(|s| s.get("division"))
            .and_then(|d| d.get("metadata"))
            .and_then(|m| m.get("name"))
            .and_then(|n| n.as_str())
            .unwrap_or("")
            .to_string();

        let peak_rating = stats
            .and_then(|s| s.get("peakRating"))
            .and_then(|r| r.get("value"))
            .and_then(|v| v.as_f64())
            .map(|f| f.round() as i32);

        let matches_played = stats
            .and_then(|s| s.get("matchesPlayed"))
            .and_then(|r| r.get("value"))
            .and_then(|v| v.as_f64())
            .map(|f| f.round() as i32);

        let win_streak = stats
            .and_then(|s| s.get("winStreak"))
            .and_then(|r| r.get("value"))
            .and_then(|v| v.as_f64())
            .map(|f| f.round() as i32);

        ratings.push(PlaylistRating {
            key,
            name,
            rating,
            tier_name,
            division_name,
            peak_rating,
            matches_played,
            win_streak,
        });
    }

    ratings
}

pub fn lookup_player_mmr(
    lookup_name: &str,
    preferred_platform: Option<&str>,
    api_key: Option<&str>,
    force_refresh: bool,
) -> PlayerMmrRecord {
    let clean_name = lookup_name.trim();
    if clean_name.is_empty() {
        return PlayerMmrRecord {
            lookup_name: String::new(),
            platform: None,
            status: "not_found".into(),
            error: Some("Empty player name".into()),
            playlists: vec![],
            fetched_at_sec: now_sec(),
            from_cache: false,
        };
    }

    let ckey = cache_key(clean_name, preferred_platform);
    let now = now_sec();

    if !force_refresh {
        let guard = cache_map().lock().unwrap();
        if let Some(cached) = guard.get(&ckey) {
            let ttl = if cached.status == "ok" {
                DEFAULT_CACHE_TTL_SECS
            } else {
                120
            };
            if now.saturating_sub(cached.fetched_at_sec) < ttl {
                let mut cloned = cached.clone();
                cloned.from_cache = true;
                return cloned;
            }
        }
    }

    let key_trimmed = api_key.map(str::trim).filter(|s| !s.is_empty());

    let mut order: Vec<&str> = Vec::with_capacity(4);
    if let Some(pref) = preferred_platform {
        let p = pref.trim().to_ascii_lowercase();
        if PLATFORMS.contains(&p.as_str()) {
            order.push(match p.as_str() {
                "epic" => "epic",
                "xbl" => "xbl",
                "psn" => "psn",
                _ => "steam",
            });
        }
    }
    for p in PLATFORMS {
        if !order.contains(p) {
            order.push(*p);
        }
    }

    let agent = ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(6))
        .build();
    let encoded_name = encode_uri_segment(clean_name);

    let mut last_status = "not_found".to_string();
    let mut last_error: Option<String> = None;

    for plat in order {
        let url = format!(
            "https://api.tracker.gg/api/v2/rocket-league/standard/profile/{plat}/{encoded_name}"
        );
        let mut req = agent
            .get(&url)
            .set("Accept", "application/json")
            .set("User-Agent", "BoostRead-RL-MMR-HUD/0.1");
        if let Some(k) = key_trimmed {
            req = req.set("TRN-Api-Key", k);
        }

        match req.call() {
            Ok(resp) => {
                if let Ok(val) = resp.into_json::<Value>() {
                    let playlists = parse_trn_profile_json(&val);
                    if !playlists.is_empty() {
                        let rec = PlayerMmrRecord {
                            lookup_name: clean_name.to_string(),
                            platform: Some(plat.to_string()),
                            status: "ok".into(),
                            error: None,
                            playlists,
                            fetched_at_sec: now_sec(),
                            from_cache: false,
                        };
                        let mut guard = cache_map().lock().unwrap();
                        guard.insert(ckey, rec.clone());
                        persist_cache(&guard);
                        return rec;
                    }
                }
            }
            Err(ureq::Error::Status(code, _resp)) => {
                match code {
                    404 => {
                        last_status = "not_found".into();
                        last_error = Some(format!("No TRN profile found for '{clean_name}'"));
                    }
                    429 => {
                        last_status = "rate_limited".into();
                        last_error = Some("Tracker Network rate limit hit — waiting briefly".into());
                        break;
                    }
                    401 => {
                        last_status = "needs_api_key".into();
                        last_error = Some("Add a free TRN API Key in Settings to enable live lookups".into());
                        break;
                    }
                    403 => {
                        last_status = if key_trimmed.is_none() {
                            "needs_api_key".into()
                        } else {
                            "blocked".into()
                        };
                        last_error = Some(if key_trimmed.is_none() {
                            "TRN blocked anonymous request (403). Add a TRN API Key in Settings.".into()
                        } else {
                            "Tracker Network returned 403 (check API key or rate limit).".into()
                        });
                        break;
                    }
                    _ => {
                        last_status = "error".into();
                        last_error = Some(format!("HTTP {code} from Tracker Network"));
                    }
                }
            }
            Err(ureq::Error::Transport(t)) => {
                last_status = "error".into();
                last_error = Some(format!("Network error: {t}"));
                break;
            }
        }
    }

    let rec = PlayerMmrRecord {
        lookup_name: clean_name.to_string(),
        platform: None,
        status: last_status,
        error: last_error,
        playlists: vec![],
        fetched_at_sec: now_sec(),
        from_cache: false,
    };
    let mut guard = cache_map().lock().unwrap();
    guard.insert(ckey, rec.clone());
    persist_cache(&guard);
    rec
}

pub fn clear_cache() {
    let mut guard = cache_map().lock().unwrap();
    guard.clear();
    persist_cache(&guard);
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_tracker_network_segments() {
        let sample = json!({
            "data": {
                "segments": [
                    { "type": "overview", "metadata": { "name": "Lifetime" }, "stats": {} },
                    {
                        "type": "playlist",
                        "metadata": { "name": "Ranked Doubles 2v2" },
                        "stats": {
                            "rating": { "value": 1245 },
                            "peakRating": { "value": 1312 },
                            "tier": { "metadata": { "name": "Champion II" } },
                            "division": { "metadata": { "name": "Division III" } },
                            "matchesPlayed": { "value": 84 },
                            "winStreak": { "value": 3 }
                        }
                    },
                    {
                        "type": "playlist",
                        "metadata": { "name": "Snow Day" },
                        "stats": {
                            "rating": { "value": 980 },
                            "tier": { "metadata": { "name": "Diamond I" } },
                            "division": { "metadata": { "name": "Division II" } }
                        }
                    }
                ]
            }
        });
        let parsed = parse_trn_profile_json(&sample);
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].key, PlaylistKey::Ranked2v2);
        assert_eq!(parsed[0].rating, 1245);
        assert_eq!(parsed[0].peak_rating, Some(1312));
        assert_eq!(parsed[1].key, PlaylistKey::SnowDay);
    }
}
