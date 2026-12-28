use crate::ocr::OcrTextBox;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaylistKey {
    #[serde(rename = "ranked_1v1", alias = "ranked1v1")]
    Ranked1v1,
    #[serde(rename = "ranked_2v2", alias = "ranked2v2")]
    Ranked2v2,
    #[serde(rename = "ranked_3v3", alias = "ranked3v3")]
    Ranked3v3,
    Rumble,
    Dropshot,
    Hoops,
    #[serde(rename = "snow_day", alias = "snowday")]
    SnowDay,
    Tournament,
    Casual,
    #[default]
    Unknown,
}

impl PlaylistKey {
    pub fn label(self) -> &'static str {
        match self {
            PlaylistKey::Ranked1v1 => "Competitive 1v1",
            PlaylistKey::Ranked2v2 => "Competitive 2v2",
            PlaylistKey::Ranked3v3 => "Competitive 3v3",
            PlaylistKey::Rumble => "Rumble",
            PlaylistKey::Dropshot => "Dropshot",
            PlaylistKey::Hoops => "Hoops",
            PlaylistKey::SnowDay => "Snow Day",
            PlaylistKey::Tournament => "Tournament",
            PlaylistKey::Casual => "Casual",
            PlaylistKey::Unknown => "Auto-Detecting",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            PlaylistKey::Ranked1v1 => "1v1",
            PlaylistKey::Ranked2v2 => "2v2",
            PlaylistKey::Ranked3v3 => "3v3",
            PlaylistKey::Rumble => "Rumble",
            PlaylistKey::Dropshot => "Dropshot",
            PlaylistKey::Hoops => "Hoops",
            PlaylistKey::SnowDay => "Snow Day",
            PlaylistKey::Tournament => "Tourney",
            PlaylistKey::Casual => "Casual",
            PlaylistKey::Unknown => "Auto",
        }
    }

    pub fn from_tracker_name(name: &str) -> PlaylistKey {
        let low = name.to_ascii_lowercase();
        if low.contains("rumble") {
            PlaylistKey::Rumble
        } else if low.contains("dropshot") {
            PlaylistKey::Dropshot
        } else if low.contains("hoops") {
            PlaylistKey::Hoops
        } else if low.contains("snow day") || low.contains("snowday") {
            PlaylistKey::SnowDay
        } else if low.contains("tournament") {
            PlaylistKey::Tournament
        } else if low.contains("un-ranked") || low.contains("unranked") || low.contains("casual") {
            PlaylistKey::Casual
        } else if low.contains("1v1") || low.contains("duel") {
            PlaylistKey::Ranked1v1
        } else if low.contains("2v2") || low.contains("doubles") {
            PlaylistKey::Ranked2v2
        } else if low.contains("3v3") || low.contains("standard") {
            PlaylistKey::Ranked3v3
        } else {
            PlaylistKey::Unknown
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TeamSide {
    Blue,
    Orange,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParsedPlayerRow {
    pub raw_name: String,
    pub lookup_name: String,
    pub clan_tag: Option<String>,
    pub team: TeamSide,
    pub y_norm: f32,
    pub confidence: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParsedScoreboard {
    pub playlist: PlaylistKey,
    pub playlist_label: String,
    pub playlist_source: String,
    pub players: Vec<ParsedPlayerRow>,
    pub header_text: String,
    pub lobby_signature: String,
}

fn box_height(b: &[[f32; 2]; 4]) -> f32 {
    let min_y = b.iter().map(|p| p[1]).fold(f32::INFINITY, f32::min);
    let max_y = b.iter().map(|p| p[1]).fold(f32::NEG_INFINITY, f32::max);
    (max_y - min_y).max(0.0)
}

/// Parses Rocket League's native-resolution cropped in-game Tab/Replay scoreboard
/// (`x: 0.25..0.72, y: 0.30..0.72`). Anchors strictly on header columns
/// ("SCORE" / "GOALS" / "ASSISTS" / "SAVES" / "PING") so custom team colors like
/// green club colors work 100% and random screen text is never read.
/// Filters out smaller player titles directly underneath each name (e.g. "EST. 2015").
pub fn parse_ingame_scoreboard_crop(
    boxes: &[OcrTextBox],
    crop_width: usize,
    crop_height: usize,
) -> Option<ParsedScoreboard> {
    if crop_width == 0 || crop_height == 0 || boxes.is_empty() {
        return None;
    }

    let cw = crop_width as f32;
    let ch = crop_height as f32;

    // 1) Require at least 2 real scoreboard column labels so random screens are 100% ignored
    let mut header_hits = 0usize;
    let mut header_parts: Vec<String> = Vec::new();
    let mut header_ys: Vec<f32> = Vec::new();

    for tb in boxes {
        let up = tb.text.trim().to_ascii_uppercase();
        if matches!(up.as_str(), "SCORE" | "GOALS" | "ASSISTS" | "SAVES" | "SHOTS" | "PING") {
            header_hits += 1;
            let (_cx, cy) = box_center(&tb.bbox);
            header_ys.push(cy / ch);
        }
        let (_cx, cy) = box_center(&tb.bbox);
        if (cy / ch) < 0.22 {
            header_parts.push(tb.text.trim().to_string());
        }
    }

    if header_hits < 2 {
        return None;
    }

    let first_header_y = header_ys
        .iter()
        .copied()
        .fold(f32::INFINITY, f32::min);

    // 2) Gather candidate name boxes from the left name column (ignore stat numbers & team header row)
    struct NameCand {
        ny: f32,
        h: f32,
        conf: f32,
        raw: String,
    }
    let mut raw_cands: Vec<NameCand> = Vec::new();
    for tb in boxes {
        if tb.mean < 0.52 {
            continue;
        }
        let txt = tb.text.trim();
        let (cx, cy) = box_center(&tb.bbox);
        let nx = cx / cw;
        let ny = cy / ch;

        // Player names live on the left side of the scoreboard crop (below first team header row)
        if nx > 0.49 || ny <= first_header_y + 0.015 {
            continue;
        }
        if is_ignored_scoreboard_token(txt) {
            continue;
        }
        let up = txt.to_ascii_uppercase();
        // Skip club/team label rows like "1 KRAZY NATION" or "1 ORANGE"
        if up.ends_with("ORANGE") || up.ends_with("BLUE") {
            continue;
        }
        let alnum = txt.chars().filter(|c| c.is_alphanumeric()).count();
        if alnum < 2 {
            continue;
        }
        // Skip subtitle rows that are clearly just "SHOTS ALMOST ON TARGET: 168" or "EST. 2015"
        if up.starts_with("EST.") || up.contains("ON TARGET:") || up.starts_with("SEASON ") {
            continue;
        }

        raw_cands.push(NameCand {
            ny,
            h: box_height(&tb.bbox),
            conf: tb.mean,
            raw: txt.to_string(),
        });
    }

    if raw_cands.len() < 2 {
        return None;
    }

    // 3) Player names are visibly taller than their subtitle titles directly beneath them.
    //    Keep only boxes at least 74% as tall as the tallest player name box.
    let max_h = raw_cands
        .iter()
        .map(|c| c.h)
        .fold(0.0_f32, f32::max);
    let min_name_h = max_h * 0.74;

    let mut name_cands: Vec<NameCand> = raw_cands
        .into_iter()
        .filter(|c| c.h >= min_name_h)
        .collect();
    name_cands.sort_by(|a, b| a.ny.partial_cmp(&b.ny).unwrap_or(std::cmp::Ordering::Equal));

    // Also skip any secondary box sitting directly beneath a kept name (< 0.045 ny away)
    let mut seen: HashSet<String> = HashSet::new();
    let mut deduped: Vec<NameCand> = Vec::new();
    for c in name_cands {
        if let Some(prev) = deduped.last() {
            if (c.ny - prev.ny) < 0.045 {
                continue;
            }
        }
        let (_tag, lookup) = split_clan_tag(&c.raw);
        let key = lookup.to_ascii_lowercase();
        if key.len() < 2 || seen.contains(&key) {
            continue;
        }
        seen.insert(key);
        deduped.push(c);
    }

    if deduped.len() < 2 || deduped.len() > 8 {
        return None;
    }

    // First half = your team (left wing), last half = opponent (right wing)
    let split_idx = (deduped.len() + 1) / 2;
    let players: Vec<ParsedPlayerRow> = deduped
        .into_iter()
        .enumerate()
        .map(|(i, c)| {
            let (clan_tag, lookup_name) = split_clan_tag(&c.raw);
            let team = if i < split_idx {
                TeamSide::Blue
            } else {
                TeamSide::Orange
            };
            ParsedPlayerRow {
                raw_name: c.raw,
                lookup_name,
                clan_tag,
                team,
                y_norm: c.ny,
                confidence: c.conf,
            }
        })
        .collect();

    let header_text = header_parts.join(" ");
    let (playlist, source) = detect_playlist_from_text(&header_text, players.len());
    let mut sig_names: Vec<String> = players
        .iter()
        .map(|p| p.lookup_name.to_ascii_lowercase())
        .collect();
    sig_names.sort();
    let lobby_signature = format!("sb|{}|{}", playlist.short_label(), sig_names.join(","));

    Some(ParsedScoreboard {
        playlist,
        playlist_label: playlist.label().to_string(),
        playlist_source: source.to_string(),
        players,
        header_text,
        lobby_signature,
    })
}

/// Crop a normalized sub-region (0.0..1.0) out of an RGBA frame at native resolution
/// so PaddleOCR reads small player names and victory/defeat banners way more reliably.
pub fn crop_rgba_norm(
    rgba: &[u8],
    width: usize,
    height: usize,
    nx0: f32,
    ny0: f32,
    nx1: f32,
    ny1: f32,
) -> Option<(Vec<u8>, usize, usize)> {
    if width == 0 || height == 0 || rgba.len() < width * height * 4 {
        return None;
    }
    let x0 = ((width as f32 * nx0.clamp(0.0, 1.0)).floor() as usize).min(width.saturating_sub(1));
    let y0 = ((height as f32 * ny0.clamp(0.0, 1.0)).floor() as usize).min(height.saturating_sub(1));
    let x1 = ((width as f32 * nx1.clamp(0.0, 1.0)).ceil() as usize).clamp(x0 + 1, width);
    let y1 = ((height as f32 * ny1.clamp(0.0, 1.0)).ceil() as usize).clamp(y0 + 1, height);
    let cw = x1 - x0;
    let ch = y1 - y0;
    let mut out = vec![0u8; cw * ch * 4];
    for row in 0..ch {
        let src_start = ((y0 + row) * width + x0) * 4;
        let dst_start = row * cw * 4;
        out[dst_start..dst_start + cw * 4].copy_from_slice(&rgba[src_start..src_start + cw * 4]);
    }
    Some((out, cw, ch))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParsedLobbyPanel {
    pub players: Vec<ParsedPlayerRow>,
    pub has_incoming: bool,
    pub playlist: PlaylistKey,
    pub lobby_signature: String,
}

fn is_lobby_noise(raw: &str) -> bool {
    let up = raw.trim().to_ascii_uppercase();
    if up.len() < 2 {
        return true;
    }
    if up.starts_with("SERVER")
        || up.contains("INCOMING")
        || up.contains("RESERVED")
        || up.contains("JOINING")
        || up.contains("LOADING")
        || up.contains("SEARCHING")
        || up == "READY"
        || up == "NOT READY"
        || up == "UNREADY"
        || up == "BOT"
        || up == "AI"
        || up.starts_with("USE") && up.contains('-')
        || up.starts_with("USW") && up.contains('-')
        || up.starts_with("EU") && up.contains('-')
    {
        return true;
    }
    let alnum = up.chars().filter(|c| c.is_alphanumeric()).count();
    alnum < 2
}

/// Parses Rocket League's right-side pre-match lobby panel (shown as match starts):
///   Server: USE1-xxxx-Arena
///   [KRZY] Soulzz      READY
///   [KRZY] KRAZYdako   READY
///   [BIGE] Ghoulz_rl   READY
///   Incoming Player    READY
/// First half of players -> Blue (your team, left of score bug).
/// Last half of players  -> Orange (opponent team, right of score bug).
pub fn parse_right_lobby_panel(
    boxes: &[OcrTextBox],
    _crop_width: usize,
    _crop_height: usize,
) -> Option<ParsedLobbyPanel> {
    if boxes.is_empty() {
        return None;
    }

    let mut saw_lobby_marker = false;
    let mut has_incoming = false;
    let mut rows: Vec<(f32, f32, String)> = Vec::new();

    for tb in boxes {
        let raw = tb.text.trim();
        let up = raw.to_ascii_uppercase();
        if up.contains("SERVER:")
            || up.contains("SERVER ")
            || up == "READY"
            || up.contains("JOINING")
            || up.contains("INCOMING PLAYER")
            || up.contains("RESERVED")
        {
            saw_lobby_marker = true;
        }
        if up.contains("INCOMING") || up.contains("RESERVED") || up.contains("JOINING") {
            has_incoming = true;
            continue;
        }
        if tb.mean < 0.50 || is_lobby_noise(raw) {
            continue;
        }
        // Strip trailing "READY" if OCR merged name + status into one box
        let cleaned = raw
            .trim_end_matches(|c: char| c.is_whitespace())
            .strip_suffix("READY")
            .or_else(|| raw.strip_suffix("ready"))
            .unwrap_or(raw)
            .trim();
        if cleaned.len() < 2 || is_lobby_noise(cleaned) {
            continue;
        }
        let (_cx, cy) = box_center(&tb.bbox);
        rows.push((cy, tb.mean, cleaned.to_string()));
    }

    if !saw_lobby_marker {
        return None;
    }

    // Sort top-to-bottom exactly as displayed in the match-start panel
    rows.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));

    // Deduplicate same lookup name
    let mut seen: HashSet<String> = HashSet::new();
    let mut names: Vec<(f32, f32, String)> = Vec::new();
    for (cy, conf, raw) in rows {
        let (_tag, lookup) = split_clan_tag(&raw);
        let key = lookup.to_ascii_lowercase();
        if key.len() < 2 || seen.contains(&key) {
            continue;
        }
        seen.insert(key);
        names.push((cy, conf, raw));
    }

    let total_slots = names.len() + if has_incoming { 1 } else { 0 };
    if names.is_empty() || total_slots > 8 {
        return None;
    }

    // First half = my team (Blue / left side of score bug), last half = opponent (Orange / right side)
    let split_idx = (total_slots + 1) / 2;
    let players: Vec<ParsedPlayerRow> = names
        .into_iter()
        .enumerate()
        .map(|(i, (cy, conf, raw))| {
            let (clan_tag, lookup_name) = split_clan_tag(&raw);
            let team = if i < split_idx {
                TeamSide::Blue
            } else {
                TeamSide::Orange
            };
            ParsedPlayerRow {
                raw_name: raw,
                lookup_name,
                clan_tag,
                team,
                y_norm: cy,
                confidence: conf,
            }
        })
        .collect();

    let playlist = match total_slots {
        1 | 2 => PlaylistKey::Ranked1v1,
        3 | 4 => PlaylistKey::Ranked2v2,
        5 | 6 => PlaylistKey::Ranked3v3,
        7 | 8 => PlaylistKey::Casual,
        _ => PlaylistKey::Unknown,
    };

    let mut sig_names: Vec<String> = players
        .iter()
        .map(|p| p.lookup_name.to_ascii_lowercase())
        .collect();
    sig_names.sort();
    let lobby_signature = format!("lobby|{}|{}", playlist.short_label(), sig_names.join(","));

    Some(ParsedLobbyPanel {
        players,
        has_incoming,
        playlist,
        lobby_signature,
    })
}

/// Detect end-of-match Victory/Defeat banners from OCR text (high confidence, strict match).
/// Team-colored banners (`BLUE TEAM WINS` / `ORANGE TEAM WINS`) are resolved against the local
/// player's assigned team (`local_team`) rather than assuming the local player is always Blue.
pub fn detect_match_result_for_team(
    boxes: &[OcrTextBox],
    local_team: Option<TeamSide>,
) -> Option<bool> {
    for tb in boxes {
        if tb.mean < 0.70 {
            continue;
        }
        let up = tb.text.trim().to_ascii_uppercase();
        if up == "VICTORY"
            || up == "WINNER"
            || up == "WINNER!"
            || up == "YOU WIN"
            || up == "MATCH WON"
        {
            return Some(true);
        }
        if up == "DEFEAT"
            || up == "YOU LOSE"
            || up == "MATCH LOST"
            || up == "ELIMINATED"
        {
            return Some(false);
        }
        if up.contains("BLUE TEAM WINS") {
            return match local_team {
                Some(TeamSide::Blue) => Some(true),
                Some(TeamSide::Orange) => Some(false),
                None => None,
            };
        }
        if up.contains("ORANGE TEAM WINS") {
            return match local_team {
                Some(TeamSide::Orange) => Some(true),
                Some(TeamSide::Blue) => Some(false),
                None => None,
            };
        }
    }
    None
}

/// Detect end-of-match Victory/Defeat banners from OCR text without team context.
pub fn detect_match_result(boxes: &[OcrTextBox]) -> Option<bool> {
    detect_match_result_for_team(boxes, None)
}

/// Extract player names from Rocket League's top-left join feed:
/// e.g. "KRAZYdako joined the match"
pub fn parse_join_feed_names(boxes: &[OcrTextBox], image_width: usize, image_height: usize) -> Vec<String> {
    if image_width == 0 || image_height == 0 {
        return vec![];
    }
    let w = image_width as f32;
    let h = image_height as f32;
    let mut found = Vec::new();
    for tb in boxes {
        if tb.mean < 0.55 {
            continue;
        }
        let (cx, cy) = box_center(&tb.bbox);
        let nx = cx / w;
        let ny = cy / h;
        // Join feed sits top-left (x <= 0.34, y <= 0.24)
        if nx > 0.36 || ny > 0.26 {
            continue;
        }
        let raw = tb.text.trim();
        let low = raw.to_ascii_lowercase();
        if let Some(pos) = low.find("joined the match") {
            let name_part = raw[..pos].trim();
            let (_tag, clean) = split_clan_tag(name_part);
            if clean.len() >= 2 && !found.iter().any(|x: &String| x.eq_ignore_ascii_case(&clean)) {
                found.push(clean);
            }
        }
    }
    found
}

/// Fast visual heuristic checking whether a full-screen RGBA frame likely has
/// the Rocket League scoreboard open (centered Blue + Orange banner bands).
pub fn has_scoreboard_signature(rgba: &[u8], width: usize, height: usize) -> bool {
    if width < 320 || height < 200 || rgba.len() < width * height * 4 {
        return false;
    }

    // RL scoreboard sits in the center X band (~22%..78%), Blue band (~26%..49% Y), Orange band (~51%..74% Y).
    let x_start = (width * 24) / 100;
    let x_end = (width * 76) / 100;
    let step_x = ((x_end - x_start) / 48).max(1);

    let blue_y0 = (height * 26) / 100;
    let blue_y1 = (height * 48) / 100;
    let step_by = ((blue_y1 - blue_y0) / 24).max(1);

    let mut blue_hits = 0usize;
    let mut blue_total = 0usize;
    let mut y = blue_y0;
    while y < blue_y1 {
        let mut x = x_start;
        while x < x_end {
            let idx = (y * width + x) * 4;
            let r = rgba[idx] as i32;
            let g = rgba[idx + 1] as i32;
            let b = rgba[idx + 2] as i32;
            blue_total += 1;
            if b > 105 && b - r > 35 && b >= g {
                blue_hits += 1;
            }
            x += step_x;
        }
        y += step_by;
    }

    let org_y0 = (height * 51) / 100;
    let org_y1 = (height * 74) / 100;
    let step_oy = ((org_y1 - org_y0) / 24).max(1);

    let mut org_hits = 0usize;
    let mut org_total = 0usize;
    y = org_y0;
    while y < org_y1 {
        let mut x = x_start;
        while x < x_end {
            let idx = (y * width + x) * 4;
            let r = rgba[idx] as i32;
            let g = rgba[idx + 1] as i32;
            let b = rgba[idx + 2] as i32;
            org_total += 1;
            if r > 125 && r - b > 45 && r > g {
                org_hits += 1;
            }
            x += step_x;
        }
        y += step_oy;
    }

    if blue_total == 0 || org_total == 0 {
        return false;
    }
    let blue_ratio = blue_hits as f32 / blue_total as f32;
    let org_ratio = org_hits as f32 / org_total as f32;

    // Require strong presence of BOTH team scoreboard bands simultaneously
    blue_ratio >= 0.14 && org_ratio >= 0.14
}

pub fn box_center(b: &[[f32; 2]; 4]) -> (f32, f32) {
    let cx = (b[0][0] + b[1][0] + b[2][0] + b[3][0]) * 0.25;
    let cy = (b[0][1] + b[1][1] + b[2][1] + b[3][1]) * 0.25;
    (cx, cy)
}

/// Samples the real top-center Rocket League score box colors (above the white digits)
/// so custom club/team colors (e.g. ice blue vs neon magenta, green vs purple) are detected
/// automatically even in pure visual OCR mode.
pub fn sample_score_box_club_colors(
    rgba: &[u8],
    width: usize,
    height: usize,
) -> (Option<String>, Option<String>) {
    if width < 320 || height < 200 || rgba.len() < width * height * 4 {
        return (None, None);
    }
    let safe = crate::capture::get_modal_safe_rect(width as i32, height as i32);
    let sx0 = safe.x.max(0) as usize;
    let sw = safe.w.max(1) as usize;
    let sh = safe.h.max(1) as usize;

    let sample_patch = |nx: f32, ny: f32| -> Option<String> {
        let cx = sx0 + ((sw as f32) * nx).round() as usize;
        let cy = ((sh as f32) * ny).round() as usize;
        let x0 = cx.saturating_sub(4);
        let x1 = (cx + 4).min(width.saturating_sub(1));
        let y0 = cy.saturating_sub(2);
        let y1 = (cy + 2).min(height.saturating_sub(1));
        let mut r_sum = 0u64;
        let mut g_sum = 0u64;
        let mut b_sum = 0u64;
        let mut cnt = 0u64;
        for y in y0..=y1 {
            for x in x0..=x1 {
                let idx = (y * width + x) * 4;
                let r = rgba[idx];
                let g = rgba[idx + 1];
                let b = rgba[idx + 2];
                // Skip pure-white digit glare pixels
                if r > 246 && g > 246 && b > 246 {
                    continue;
                }
                r_sum += r as u64;
                g_sum += g as u64;
                b_sum += b as u64;
                cnt += 1;
            }
        }
        if cnt == 0 {
            return None;
        }
        let r = (r_sum / cnt) as u8;
        let g = (g_sum / cnt) as u8;
        let b = (b_sum / cnt) as u8;
        // Require non-black visible score box tint
        if r.max(g).max(b) < 42 {
            return None;
        }
        Some(format!("#{r:02X}{g:02X}{b:02X}"))
    };

    (sample_patch(0.452, 0.014), sample_patch(0.548, 0.014))
}

pub fn split_clan_tag(raw: &str) -> (Option<String>, String) {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix('[') {
        if let Some(end) = rest.find(']') {
            let tag = rest[..end].trim();
            let name = rest[end + 1..].trim();
            if !tag.is_empty() && tag.len() <= 6 && !name.is_empty() {
                return (Some(tag.to_string()), name.to_string());
            }
        }
    }
    (None, trimmed.to_string())
}

fn is_ignored_scoreboard_token(s: &str) -> bool {
    let clean = s.trim().to_ascii_uppercase();
    if clean.len() < 2 {
        return true;
    }
    // Pure numbers, clock values (3:42), or stat symbols
    if clean
        .chars()
        .all(|c| c.is_ascii_digit() || c == ':' || c == '.' || c == '-' || c == '+')
    {
        return true;
    }
    const NOISE: &[&str] = &[
        "SCORE",
        "GOALS",
        "ASSISTS",
        "SAVES",
        "SHOTS",
        "PING",
        "BLUE",
        "ORANGE",
        "NAME",
        "PLAYER",
        "COMPETITIVE",
        "CASUAL",
        "RANKED",
        "STANDARD",
        "DOUBLES",
        "DUEL",
        "SOLO DUEL",
        "SOLO STANDARD",
        "RUMBLE",
        "DROPSHOT",
        "HOOPS",
        "SNOW DAY",
        "SNOWDAY",
        "TOURNAMENT",
        "OVERTIME",
        "FINAL",
        "VICTORY",
        "DEFEAT",
        "READY",
        "LEAVE MATCH",
        "FIND MATCH",
        "SAVE REPLAY",
        "REPORT",
        "MUTE",
        "BOT",
        "AI",
        "MVP",
        "XP",
        "LVL",
        "LEVEL",
        "DIVISION",
        "UNRANKED",
        "CHAOS",
        "HEATSEEKER",
        "GRIDIRON",
        "BOOMER BALL",
        "BEACH BALL",
        "GHOST HUNT",
        "SPIKE RUSH",
        "KNOCKOUT",
    ];
    if NOISE.contains(&clean.as_str()) {
        return true;
    }
    // Common bots to skip lookup
    const BOTS: &[&str] = &[
        "ARMS", "BANDIT", "BEAST", "BOOMER", "BUZZ", "C-BLOCK", "CAVEMAN", "CHIPPER", "COUGAR",
        "FOURY", "FURRY", "GERWIN", "GOOSE", "HEATER", "HOLLYWOOD", "HOUND", "ICEMAN", "IMP",
        "JESTER", "JUNKIE", "MARLEY", "MAVERICK", "MERLIN", "MOGUL", "MOUNTAIN", "MYRTLE",
        "OUTLAW", "PONCHO", "RAINMAKER", "RAJA", "REX", "ROUNDHOUSE", "SABER", "SALTIE",
        "SAMARA", "SCOUT", "SHEPHERD", "SLIDER", "SQUALL", "STICKS", "STINGER", "STORM",
        "SULTAN", "SUNDOWN", "SWABBIE", "TEX", "VICE", "VIPER", "WOLFMAN", "YURI",
    ];
    BOTS.contains(&clean.as_str())
}

pub fn detect_playlist_from_text(header_text: &str, player_count: usize) -> (PlaylistKey, &'static str) {
    let up = header_text.to_ascii_uppercase();

    if up.contains("RUMBLE") {
        return (PlaylistKey::Rumble, "header");
    }
    if up.contains("DROPSHOT") {
        return (PlaylistKey::Dropshot, "header");
    }
    if up.contains("HOOPS") {
        return (PlaylistKey::Hoops, "header");
    }
    if up.contains("SNOW DAY") || up.contains("SNOWDAY") {
        return (PlaylistKey::SnowDay, "header");
    }
    if up.contains("TOURNAMENT") || up.contains("TOURNEY") {
        return (PlaylistKey::Tournament, "header");
    }
    if up.contains("CASUAL") || up.contains("UNRANKED") || up.contains("CHAOS") {
        return (PlaylistKey::Casual, "header");
    }
    if up.contains("1V1") || up.contains("SOLO DUEL") || up.contains("DUEL") {
        return (PlaylistKey::Ranked1v1, "header");
    }
    if up.contains("2V2") || up.contains("DOUBLES") {
        return (PlaylistKey::Ranked2v2, "header");
    }
    if up.contains("3V3") || up.contains("STANDARD") {
        return (PlaylistKey::Ranked3v3, "header");
    }

    // Fallback: infer competitive mode from total player count on the scoreboard
    match player_count {
        2 => (PlaylistKey::Ranked1v1, "player_count"),
        3 | 4 => (PlaylistKey::Ranked2v2, "player_count"),
        5 | 6 => (PlaylistKey::Ranked3v3, "player_count"),
        7 | 8 => (PlaylistKey::Casual, "player_count"),
        _ => (PlaylistKey::Unknown, "none"),
    }
}

pub fn parse_scoreboard_ocr(
    boxes: &[OcrTextBox],
    image_width: usize,
    image_height: usize,
) -> Option<ParsedScoreboard> {
    if image_width == 0 || image_height == 0 || boxes.is_empty() {
        return None;
    }

    let w = image_width as f32;
    let h = image_height as f32;

    // Collect header text from upper band (top 28% of scoreboard area)
    let mut header_parts: Vec<String> = Vec::new();
    let mut candidates: Vec<(f32, f32, f32, String)> = Vec::new();

    for tb in boxes {
        let txt = tb.text.trim();
        if txt.is_empty() || tb.mean < 0.48 {
            continue;
        }
        let (cx, cy) = box_center(&tb.bbox);
        let nx = cx / w;
        let ny = cy / h;

        if ny < 0.27 {
            header_parts.push(txt.to_string());
            continue;
        }

        // Player name column sits on the left half of the centered scoreboard (~0.18..0.49 X).
        if !(0.14..=0.52).contains(&nx) || !(0.24..=0.80).contains(&ny) {
            // Still capture playlist hints if they appeared slightly lower
            let up = txt.to_ascii_uppercase();
            if up.contains("COMPETITIVE")
                || up.contains("CASUAL")
                || up.contains("RUMBLE")
                || up.contains("HOOPS")
                || up.contains("DROPSHOT")
                || up.contains("SNOW DAY")
                || up.contains("TOURNAMENT")
            {
                header_parts.push(txt.to_string());
            }
            continue;
        }

        if is_ignored_scoreboard_token(txt) {
            continue;
        }

        // Reject names that are mostly punctuation
        let alnum_count = txt.chars().filter(|c| c.is_alphanumeric()).count();
        if alnum_count < 2 {
            continue;
        }

        candidates.push((nx, ny, tb.mean, txt.to_string()));
    }

    // Sort top-to-bottom so Blue team comes before Orange team
    candidates.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));

    // Deduplicate same lookup name keeping highest confidence
    let mut seen: HashSet<String> = HashSet::new();
    let mut players: Vec<ParsedPlayerRow> = Vec::new();

    for (_nx, ny, conf, raw) in candidates {
        let (clan_tag, lookup_name) = split_clan_tag(&raw);
        let key = lookup_name.to_ascii_lowercase();
        if key.len() < 2 || seen.contains(&key) {
            continue;
        }
        seen.insert(key);
        let team = if ny < 0.50 {
            TeamSide::Blue
        } else {
            TeamSide::Orange
        };
        players.push(ParsedPlayerRow {
            raw_name: raw,
            lookup_name,
            clan_tag,
            team,
            y_norm: ny,
            confidence: conf,
        });
    }

    if players.len() < 2 || players.len() > 8 {
        return None;
    }

    let header_text = header_parts.join(" ");
    let (playlist, source) = detect_playlist_from_text(&header_text, players.len());

    let mut sig_names: Vec<String> = players
        .iter()
        .map(|p| p.lookup_name.to_ascii_lowercase())
        .collect();
    sig_names.sort();
    let lobby_signature = format!("{}|{}", playlist.short_label(), sig_names.join(","));

    Some(ParsedScoreboard {
        playlist,
        playlist_label: playlist.label().to_string(),
        playlist_source: source.to_string(),
        players,
        header_text,
        lobby_signature,
    })
}

/// Automatically measures Rocket League's in-game HUD/Interface Scale (0.50 .. 1.30) from the
/// dark center clock box `[ leftBox | 5:00 | rightBox ]` inside a full frame or top-edge strip.
///
/// Measuring the inner clock box between the two score boxes is completely immune to bright/orange
/// arena skies AND immune to our own overlay wings (which sit outside the score boxes).
pub fn detect_rl_hud_scale_strip(
    rgba: &[u8],
    width: usize,
    full_height: usize,
    strip_height: usize,
) -> Option<f32> {
    if width < 640 || full_height < 360 || strip_height < 16 {
        return None;
    }
    if rgba.len() < width * strip_height * 4 {
        return None;
    }

    let cx = width / 2;
    let y0 = ((full_height as f32) * 0.020).round().max(4.0) as usize;
    let y1 = (((full_height as f32) * 0.048).round().max(10.0) as usize).min(strip_height);
    if y1 <= y0 + 2 {
        return None;
    }

    let col_stats = |x: usize| -> (f32, f32) {
        let mut rs = 0.0f32;
        let mut gs = 0.0f32;
        let mut bs = 0.0f32;
        let mut count = 0.0f32;
        for y in y0..y1 {
            let idx = (y * width + x) * 4;
            let r = rgba[idx] as f32;
            let g = rgba[idx + 1] as f32;
            let b = rgba[idx + 2] as f32;
            let sat = r.max(g).max(b) - r.min(g).min(b);
            let px_luma = 0.299 * r + 0.587 * g + 0.114 * b;
            // Exclude bright/anti-aliased white clock digits so they never look like a score box
            if px_luma > 165.0 && sat < 48.0 {
                continue;
            }
            rs += r;
            gs += g;
            bs += b;
            count += 1.0;
        }
        if count <= 0.0 {
            return (0.0, 0.0);
        }
        let mr = rs / count;
        let mg = gs / count;
        let mb = bs / count;
        let luma = 0.299 * mr + 0.587 * mg + 0.114 * mb;
        let sat = mr.max(mg).max(mb) - mr.min(mg).min(mb);
        (luma, sat)
    };

    // Guard 1: center behind the clock digits must actually be the dark clock box
    let probe_span = ((width as f32) * 0.02) as usize;
    let mut center_sum = 0.0f32;
    let mut center_n = 0.0f32;
    for x in (cx.saturating_sub(probe_span)..=(cx + probe_span).min(width - 1)).step_by(2) {
        center_sum += col_stats(x).0;
        center_n += 1.0;
    }
    if center_n <= 0.0 || (center_sum / center_n) > 90.0 {
        return None;
    }

    // Walk outward past the center clock digits to locate left/right score-box inner edges
    let start_off = ((width as f32) * 0.028) as usize;
    let min_x = ((width as f32) * 0.34) as usize;
    let max_x = ((width as f32) * 0.66) as usize;
    let is_score_box = |luma: f32, sat: f32| -> bool { luma > 92.0 || sat > 42.0 };

    let mut left_in: Option<usize> = None;
    let mut run = 0usize;
    if cx > start_off + min_x {
        for x in (min_x..=(cx - start_off)).rev() {
            let (luma, sat) = col_stats(x);
            if is_score_box(luma, sat) {
                run += 1;
                if run >= 6 {
                    left_in = Some(x + 5);
                    break;
                }
            } else {
                run = 0;
            }
        }
    }

    let mut right_in: Option<usize> = None;
    run = 0;
    for x in (cx + start_off)..max_x.min(width) {
        let (luma, sat) = col_stats(x);
        if is_score_box(luma, sat) {
            run += 1;
            if run >= 6 {
                right_in = Some(x.saturating_sub(5));
                break;
            }
        } else {
            run = 0;
        }
    }

    let (li, ri) = (left_in?, right_in?);
    if ri <= li + 24 {
        return None;
    }

    // Guard 2: Rocket League's clock box is strictly centered horizontally
    let sym_err = ((cx as f32 - li as f32) - (ri as f32 - cx as f32)).abs() / width as f32;
    if sym_err > 0.015 {
        return None;
    }

    // At 100% RL Interface Scale, the inner clock box width is ~16.9% of viewport height
    let clock_w = (ri - li) as f32;
    let raw_scale = (clock_w / full_height as f32) / 0.169;
    if !(0.45..=1.35).contains(&raw_scale) {
        return None;
    }
    let clamped = raw_scale.clamp(0.50, 1.30);
    Some((clamped * 100.0).round() / 100.0)
}

pub fn detect_rl_hud_scale(rgba: &[u8], width: usize, height: usize) -> Option<f32> {
    detect_rl_hud_scale_strip(rgba, width, height, height)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_box(text: &str, cx: f32, cy: f32, conf: f32) -> OcrTextBox {
        OcrTextBox {
            text: text.to_string(),
            mean: conf,
            bbox: [
                [cx - 30.0, cy - 10.0],
                [cx + 30.0, cy - 10.0],
                [cx + 30.0, cy + 10.0],
                [cx - 30.0, cy + 10.0],
            ],
        }
    }

    fn mk_box_h(text: &str, cx: f32, cy: f32, h: f32, conf: f32) -> OcrTextBox {
        let hh = h * 0.5;
        OcrTextBox {
            text: text.to_string(),
            mean: conf,
            bbox: [
                [cx - 40.0, cy - hh],
                [cx + 40.0, cy - hh],
                [cx + 40.0, cy + hh],
                [cx - 40.0, cy + hh],
            ],
        }
    }

    #[test]
    fn parses_real_ingame_scoreboard_filters_titles_and_ignores_custom_colors() {
        // Modeled on real 1920x1080 crop (x: 0.25..0.72 -> 902px, y: 0.30..0.72 -> 454px)
        let boxes = vec![
            mk_box_h("COMPETITIVE", 450.0, 42.0, 26.0, 0.96),
            mk_box_h("SCORE", 400.0, 108.0, 14.0, 0.95),
            mk_box_h("GOALS", 480.0, 108.0, 14.0, 0.95),
            mk_box_h("PING", 810.0, 108.0, 14.0, 0.95),
            mk_box_h("[KRZY] KRAZYdako", 180.0, 140.0, 20.0, 0.96),
            mk_box_h("LIL STEP BRO", 180.0, 158.0, 11.0, 0.90),
            mk_box_h("[KRZY] Soulzz", 180.0, 194.0, 20.0, 0.95),
            mk_box_h("SHOTS ALMOST ON TARGET: 168", 180.0, 212.0, 11.0, 0.90),
            mk_box_h("1 ORANGE", 120.0, 250.0, 24.0, 0.95),
            mk_box_h("SCORE", 400.0, 252.0, 14.0, 0.95),
            mk_box_h("effocadrian", 180.0, 286.0, 20.0, 0.94),
            mk_box_h("FLOW STATE", 180.0, 304.0, 11.0, 0.90),
            mk_box_h("[BUST] undercover black jesus", 210.0, 340.0, 20.0, 0.94),
            mk_box_h("EST. 2015", 160.0, 358.0, 11.0, 0.90),
        ];
        let parsed = parse_ingame_scoreboard_crop(&boxes, 902, 454).expect("should parse real scoreboard");
        assert_eq!(parsed.players.len(), 4);
        assert_eq!(parsed.playlist, PlaylistKey::Ranked2v2);
        assert_eq!(parsed.players[0].team, TeamSide::Blue);
        assert_eq!(parsed.players[0].lookup_name, "KRAZYdako");
        assert_eq!(parsed.players[1].team, TeamSide::Blue);
        assert_eq!(parsed.players[1].lookup_name, "Soulzz");
        assert_eq!(parsed.players[2].team, TeamSide::Orange);
        assert_eq!(parsed.players[2].lookup_name, "effocadrian");
        assert_eq!(parsed.players[3].team, TeamSide::Orange);
        assert_eq!(parsed.players[3].lookup_name, "undercover black jesus");
    }

    #[test]
    fn parses_right_side_match_starting_lobby_panel() {
        let boxes = vec![
            mk_box("Server: USE1-7d0971ce-Afterburn", 220.0, 20.0, 0.94),
            mk_box("[KRZY] Soulzz", 180.0, 60.0, 0.96),
            mk_box("READY", 180.0, 80.0, 0.95),
            mk_box("[KRZY] KRAZYdako", 180.0, 120.0, 0.95),
            mk_box("READY", 180.0, 140.0, 0.95),
            mk_box("[BIGE] Ghoulz_rl", 180.0, 180.0, 0.94),
            mk_box("READY", 180.0, 200.0, 0.95),
            mk_box("Incoming Player", 180.0, 240.0, 0.92),
            mk_box("READY", 180.0, 260.0, 0.95),
        ];
        let lobby = parse_right_lobby_panel(&boxes, 480, 420).expect("should parse lobby");
        assert!(lobby.has_incoming);
        assert_eq!(lobby.playlist, PlaylistKey::Ranked2v2);
        assert_eq!(lobby.players.len(), 3);
        assert_eq!(lobby.players[0].team, TeamSide::Blue);
        assert_eq!(lobby.players[0].lookup_name, "Soulzz");
        assert_eq!(lobby.players[1].team, TeamSide::Blue);
        assert_eq!(lobby.players[1].lookup_name, "KRAZYdako");
        assert_eq!(lobby.players[2].team, TeamSide::Orange);
        assert_eq!(lobby.players[2].lookup_name, "Ghoulz_rl");
    }

    #[test]
    fn parses_join_feed_and_end_match_result() {
        let join_boxes = vec![mk_box("KRAZYdako joined the match", 140.0, 50.0, 0.94)];
        assert_eq!(parse_join_feed_names(&join_boxes, 1920, 1080), vec!["KRAZYdako"]);

        let win_boxes = vec![mk_box("VICTORY", 960.0, 260.0, 0.97)];
        assert_eq!(detect_match_result(&win_boxes), Some(true));

        let loss_boxes = vec![mk_box("DEFEAT", 960.0, 260.0, 0.96)];
        assert_eq!(detect_match_result(&loss_boxes), Some(false));
    }

    #[test]
    fn resolves_team_win_banners_against_local_team() {
        let blue_wins = vec![mk_box("BLUE TEAM WINS", 960.0, 260.0, 0.95)];
        let orange_wins = vec![mk_box("ORANGE TEAM WINS", 960.0, 260.0, 0.95)];

        // Blue local player: Blue win = true, Orange win = false
        assert_eq!(
            detect_match_result_for_team(&blue_wins, Some(TeamSide::Blue)),
            Some(true)
        );
        assert_eq!(
            detect_match_result_for_team(&orange_wins, Some(TeamSide::Blue)),
            Some(false)
        );

        // Orange local player: Orange win = true, Blue win = false
        assert_eq!(
            detect_match_result_for_team(&orange_wins, Some(TeamSide::Orange)),
            Some(true)
        );
        assert_eq!(
            detect_match_result_for_team(&blue_wins, Some(TeamSide::Orange)),
            Some(false)
        );

        // Unknown local team: cannot safely attribute team-colored banners
        assert_eq!(detect_match_result_for_team(&blue_wins, None), None);
        assert_eq!(detect_match_result_for_team(&orange_wins, None), None);
        assert_eq!(detect_match_result(&blue_wins), None);
        assert_eq!(detect_match_result(&orange_wins), None);
    }

    #[test]
    fn splits_clan_tag_cleanly() {
        assert_eq!(
            split_clan_tag("[FLSD] KRAZYsoulzz"),
            (Some("FLSD".into()), "KRAZYsoulzz".into())
        );
        assert_eq!(split_clan_tag("JermRL"), (None, "JermRL".into()));
    }

    #[test]
    fn detects_all_playlists_and_fallback() {
        assert_eq!(detect_playlist_from_text("COMPETITIVE 2v2 DOUBLES", 4).0, PlaylistKey::Ranked2v2);
        assert_eq!(detect_playlist_from_text("SNOW DAY", 6).0, PlaylistKey::SnowDay);
        assert_eq!(detect_playlist_from_text("HOOPS", 4).0, PlaylistKey::Hoops);
        assert_eq!(detect_playlist_from_text("DROPSHOT", 6).0, PlaylistKey::Dropshot);
        assert_eq!(detect_playlist_from_text("RUMBLE", 6).0, PlaylistKey::Rumble);
        assert_eq!(detect_playlist_from_text("TOURNAMENT 3v3", 6).0, PlaylistKey::Tournament);
        assert_eq!(detect_playlist_from_text("CASUAL", 6).0, PlaylistKey::Casual);
        assert_eq!(detect_playlist_from_text("", 4), (PlaylistKey::Ranked2v2, "player_count"));
        assert_eq!(detect_playlist_from_text("", 6), (PlaylistKey::Ranked3v3, "player_count"));
        assert_eq!(detect_playlist_from_text("", 2), (PlaylistKey::Ranked1v1, "player_count"));
        assert_eq!(serde_json::to_string(&PlaylistKey::Ranked1v1).unwrap(), "\"ranked_1v1\"");
        assert_eq!(serde_json::to_string(&PlaylistKey::Ranked2v2).unwrap(), "\"ranked_2v2\"");
        assert_eq!(serde_json::to_string(&PlaylistKey::Ranked3v3).unwrap(), "\"ranked_3v3\"");
        assert_eq!(serde_json::to_string(&PlaylistKey::SnowDay).unwrap(), "\"snow_day\"");
    }

    #[test]
    fn parses_2v2_scoreboard_teams_and_skips_stats() {
        let boxes = vec![
            mk_box("COMPETITIVE 2v2", 960.0, 120.0, 0.96),
            mk_box("SCORE", 1120.0, 320.0, 0.95),
            mk_box("[FLSD] Gage", 520.0, 380.0, 0.95),
            mk_box("420", 1120.0, 380.0, 0.95),
            mk_box("DakRL", 520.0, 440.0, 0.94),
            mk_box("OpponentOne", 520.0, 620.0, 0.93),
            mk_box("OpponentTwo", 520.0, 680.0, 0.91),
        ];
        let parsed = parse_scoreboard_ocr(&boxes, 1920, 1080).expect("should parse scoreboard");
        assert_eq!(parsed.playlist, PlaylistKey::Ranked2v2);
        assert_eq!(parsed.players.len(), 4);
        assert_eq!(parsed.players[0].team, TeamSide::Blue);
        assert_eq!(parsed.players[0].clan_tag.as_deref(), Some("FLSD"));
        assert_eq!(parsed.players[0].lookup_name, "Gage");
        assert_eq!(parsed.players[2].team, TeamSide::Orange);
    }

    #[test]
    fn samples_custom_club_colors_from_real_rl_match_screenshot() {
        let img_path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../public/art/rl-match-preview.jpg");
        if !img_path.exists() {
            return;
        }
        let img = image::open(&img_path).expect("open rl-match-preview.jpg").to_rgba8();
        let (left, right) = sample_score_box_club_colors(
            img.as_raw(),
            img.width() as usize,
            img.height() as usize,
        );
        let l = left.expect("expected left club color");
        let r = right.expect("expected right club color");
        println!("REAL RL CLUB COLORS SAMPLED: left={l} right={r}");
        // Left is ice-blue (~#BFEAF3), right is neon magenta (~#F248EE)
        assert!(l.starts_with('#') && l.len() == 7);
        assert!(r.starts_with('#') && r.len() == 7);
        assert_ne!(l, r);
    }

    #[test]
    fn detects_rl_hud_scale_from_real_rl_match_screenshot() {
        let img_path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../public/art/rl-match-preview.jpg");
        if !img_path.exists() {
            return;
        }
        let img = image::open(&img_path).expect("open rl-match-preview.jpg").to_rgba8();
        let scale = detect_rl_hud_scale(img.as_raw(), img.width() as usize, img.height() as usize)
            .expect("expected detected RL HUD scale");
        println!("REAL RL HUD SCALE DETECTED: {scale:.2}");
        assert!((0.72..=0.82).contains(&scale), "unexpected scale {scale}");
    }
}
