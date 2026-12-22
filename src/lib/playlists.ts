import type {
  PlayerBoostState,
  PlayerLiveEntry,
  PlaylistKey,
  PlaylistRating,
  ScoreboardSnapshot,
  SessionMatchSummary,
  SessionState,
} from './types';

export interface PlaylistMeta {
  key: PlaylistKey;
  label: string;
  short: string;
}

export const ALL_PLAYLISTS: PlaylistMeta[] = [
  { key: 'ranked_1v1', label: 'Competitive 1v1', short: '1v1' },
  { key: 'ranked_2v2', label: 'Competitive 2v2', short: '2v2' },
  { key: 'ranked_3v3', label: 'Competitive 3v3', short: '3v3' },
  { key: 'casual', label: 'Casual', short: 'Casual' },
  { key: 'rumble', label: 'Rumble', short: 'Rumble' },
  { key: 'hoops', label: 'Hoops', short: 'Hoops' },
  { key: 'dropshot', label: 'Dropshot', short: 'Drop' },
  { key: 'snow_day', label: 'Snow Day', short: 'Snow' },
  { key: 'tournament', label: 'Tournament', short: 'Tourney' },
];

export function playlistLabel(key: PlaylistKey): string {
  return ALL_PLAYLISTS.find((p) => p.key === key)?.label ?? 'Auto-Detecting';
}

export function playlistShort(key: PlaylistKey): string {
  return ALL_PLAYLISTS.find((p) => p.key === key)?.short ?? 'Auto';
}

const ARENA_NAMES: Record<string, string> = {
  // DFH Stadium
  stadium_p: 'DFH Stadium',
  stadium_day_p: 'DFH Stadium (Day)',
  stadium_foggy_p: 'DFH Stadium (Stormy)',
  stadium_winter_p: 'DFH Stadium (Snowy)',
  stadium_race_day_p: 'DFH Stadium (Circuit)',
  // Mannfield
  eurostadium_p: 'Mannfield',
  eurostadium_night_p: 'Mannfield (Night)',
  eurostadium_rainy_p: 'Mannfield (Stormy)',
  eurostadium_snownight_p: 'Mannfield (Snowy)',
  // Beckwith Park
  park_p: 'Beckwith Park',
  park_night_p: 'Beckwith Park (Midnight)',
  park_rainy_p: 'Beckwith Park (Stormy)',
  park_snowy_p: 'Beckwith Park (Snowy)',
  // Urban Central
  trainstation_p: 'Urban Central',
  trainstation_night_p: 'Urban Central (Night)',
  trainstation_dawn_p: 'Urban Central (Dawn)',
  // Utopia Coliseum
  utopiastadium_p: 'Utopia Coliseum',
  utopiastadium_dusk_p: 'Utopia Coliseum (Dusk)',
  utopiastadium_snow_p: 'Utopia Coliseum (Snowy)',
  utopiastadium_lux_p: 'Utopia Coliseum (Gilded)',
  // Champions Field
  cs_p: 'Champions Field',
  cs_day_p: 'Champions Field (Day)',
  cs_hw_p: 'Rivals Arena',
  // Wasteland
  wasteland_s_p: 'Wasteland',
  wasteland_night_s_p: 'Wasteland (Night)',
  wasteland_grs_p: 'Wasteland (Pitched)',
  wasteland_p: 'Wasteland',
  wasteland_night_p: 'Wasteland (Night)',
  // Neo Tokyo
  neotokyo_standard_p: 'Neo Tokyo',
  neotokyo_toon_p: 'Neo Tokyo (Comic)',
  neotokyo_hax_p: 'Neo Tokyo (Hacked)',
  neotokyo_p: 'Neo Tokyo',
  // Starbase ARC
  arc_standard_p: 'Starbase ARC',
  arc_darc_p: 'Starbase ARC (Aftermath)',
  // Aquadome
  underwater_p: 'AquaDome',
  underwater_grs_p: 'AquaDome (Salty Shallows)',
  // Farmstead
  farm_p: 'Farmstead',
  farm_night_p: 'Farmstead (Night)',
  farm_grs_p: 'Farmstead (Pitched)',
  farm_hw_p: 'Farmstead (Spooky)',
  // Salty Shores
  beach_p: 'Salty Shores',
  beach_night_p: 'Salty Shores (Night)',
  beach_day_p: 'Salty Shores (Day)',
  // Forbidden Temple
  chn_stadium_p: 'Forbidden Temple',
  chn_stadium_day_p: 'Forbidden Temple (Day)',
  chn_stadium_fire_p: 'Forbidden Temple (Fire & Ice)',
  // Neon Fields & Deadeye Canyon
  music_p: 'Neon Fields',
  outlaw_p: 'Deadeye Canyon',
  outlaw_oasis_p: 'Deadeye Canyon (Oasis)',
  // Sovereign Heights, Estadio Vida, Drift Woods, Boostfield Mall, Futura Garden, Parc de Paris
  street_p: 'Sovereign Heights',
  ff_dusk_p: 'Estadio Vida (Dusk)',
  ff_day_p: 'Estadio Vida',
  uf_day_p: 'Futura Garden',
  mall_day_p: 'Boostfield Mall',
  woods_p: 'Drift Woods',
  woods_night_p: 'Drift Woods (Night)',
  paname_dusk_p: 'Parc de Paris',
  paname_day_p: 'Parc de Paris',
  fiero_p: 'Fiesta Field',
  // Extra Modes & Classics
  hoopsstadium_p: 'Dunk House',
  hoopsstreet_p: 'The Block',
  shattershot_p: 'Core 707',
  throwbackstadium_p: 'Throwback Stadium',
  swoosh_p: 'Badlands',
  labs_circlepillars_p: 'Pillars',
  labs_cosmic_p: 'Cosmic',
  labs_doublegoal_p: 'Double Goal',
  labs_octagon_p: 'Octagon',
  labs_underpass_p: 'Underpass',
  labs_utopia_p: 'Utopia Retro',
  labs_basin_p: 'Basin',
  labs_corridor_p: 'Corridor',
  labs_galleon_p: 'Galleon',
  labs_holyfield_p: 'Holyfield',
};

export function formatArenaName(raw?: string | null): string {
  const trimmed = raw?.trim();
  if (!trimmed) return '';
  const low = trimmed.toLowerCase();
  if (ARENA_NAMES[low]) return ARENA_NAMES[low];
  const withP = low.endsWith('_p') ? low : `${low}_p`;
  if (ARENA_NAMES[withP]) return ARENA_NAMES[withP];

  return trimmed
    .replace(/_standard_p$/i, '')
    .replace(/_p$/i, '')
    .replace(/[_-]+/g, ' ')
    .replace(/\s+/g, ' ')
    .trim()
    .replace(/\b\w/g, (c) => c.toUpperCase());
}

export function getRatingForPlaylist(
  playlists: PlaylistRating[] | undefined,
  target: PlaylistKey,
): PlaylistRating | undefined {
  if (!playlists || playlists.length === 0) return undefined;
  if (target !== 'unknown') {
    const exact = playlists.find((p) => p.key === target);
    if (exact) return exact;
  }
  for (const fallback of ['ranked_2v2', 'ranked_3v3', 'ranked_1v1'] as PlaylistKey[]) {
    const hit = playlists.find((p) => p.key === fallback);
    if (hit) return hit;
  }
  return [...playlists].sort((a, b) => b.rating - a.rating)[0];
}

export function formatShortTier(tierName: string, divisionName?: string, includeDiv = true): string {
  const clean = tierName
    .replace('Supersonic Legend', 'SSL')
    .replace('Grand Champion', 'GC')
    .replace('Champion', 'C')
    .replace('Diamond', 'D')
    .replace('Platinum', 'P')
    .replace('Gold', 'G')
    .replace('Silver', 'S')
    .replace('Bronze', 'B')
    .replace('Unranked', 'UR')
    .replace(/\bIII\b/g, '3')
    .replace(/\bII\b/g, '2')
    .replace(/\bI\b/g, '1')
    .replace(/\s+/g, '');
  if (!includeDiv || !divisionName || clean === 'SSL' || clean === 'UR') return clean;
  const divMatch = divisionName.match(/\b(I{1,3}|IV|[1-4])\b/i);
  if (!divMatch) return clean;
  const num = { I: '1', II: '2', III: '3', IV: '4' }[divMatch[1].toUpperCase()] ?? divMatch[1];
  return `${clean} d${num}`;
}

export function tierEmblemKey(tierName?: string | null): string {
  const low = (tierName ?? '').trim().toLowerCase();
  if (!low || low.includes('unranked')) return 'unranked';
  if (low.includes('supersonic')) return 'supersonic-legend';

  let base = 'unranked';
  if (low.includes('grand champion')) base = 'grand-champion';
  else if (low.includes('champion')) base = 'champion';
  else if (low.includes('diamond')) base = 'diamond';
  else if (low.includes('platinum')) base = 'platinum';
  else if (low.includes('gold')) base = 'gold';
  else if (low.includes('silver')) base = 'silver';
  else if (low.includes('bronze')) base = 'bronze';
  else return 'unranked';

  if (/\b(iii|3)\b/.test(low)) return `${base}-3`;
  if (/\b(ii|2)\b/.test(low)) return `${base}-2`;
  return `${base}-1`;
}

export function rankEmblemSrc(tierName?: string | null): string {
  return `/art/ranks/${tierEmblemKey(tierName)}.png`;
}

export function tierColorClass(tierName: string): string {
  const low = tierName.toLowerCase();
  if (low.includes('supersonic')) return 'text-pink-200 border-pink-300/40 bg-pink-400/15';
  if (low.includes('grand champion')) return 'text-rose-300 border-rose-400/40 bg-rose-500/15';
  if (low.includes('champion')) return 'text-purple-300 border-purple-400/40 bg-purple-500/15';
  if (low.includes('diamond')) return 'text-sky-300 border-sky-400/40 bg-sky-500/15';
  if (low.includes('platinum')) return 'text-cyan-200 border-cyan-300/35 bg-cyan-400/12';
  if (low.includes('gold')) return 'text-amber-300 border-amber-400/35 bg-amber-400/12';
  if (low.includes('silver')) return 'text-slate-200 border-slate-300/30 bg-slate-400/12';
  if (low.includes('bronze')) return 'text-orange-300 border-orange-400/30 bg-orange-500/12';
  return 'text-slate-300 border-slate-600/40 bg-slate-800/50';
}

export function averageTeamMmr(
  players: PlayerLiveEntry[],
  team: 'blue' | 'orange',
  playlist: PlaylistKey,
): number | null {
  const vals = players
    .filter((p) => p.team === team)
    .map((p) => getRatingForPlaylist(p.mmr?.playlists, playlist)?.rating)
    .filter((v): v is number => typeof v === 'number');
  if (vals.length === 0) return null;
  return Math.round(vals.reduce((a, b) => a + b, 0) / vals.length);
}

export function winRatePercent(wins: number, losses: number): number | null {
  const total = wins + losses;
  if (total === 0) return null;
  return Math.round((wins / total) * 100);
}

export function totalSessionTotals(session: SessionState): { wins: number; losses: number } {
  let wins = 0;
  let losses = 0;
  for (const rec of Object.values(session.records)) {
    wins += rec.wins;
    losses += rec.losses;
  }
  return { wins, losses };
}

export function totalSessionMmrDelta(session: SessionState): number {
  let delta = 0;
  for (const rec of Object.values(session.records)) {
    delta += rec.mmrDelta ?? 0;
  }
  return delta;
}

export function formatMmrDelta(delta: number): string {
  return delta > 0 ? `+${delta}` : `${delta}`;
}

export function sessionOverallStreak(session: SessionState): number {
  const recent = session.recentMatches;
  if (!recent || recent.length === 0) return 0;
  const firstWon = recent[0].won;
  let count = 0;
  for (const m of recent) {
    if (m.won !== firstWon) break;
    count += 1;
  }
  return firstWon ? count : -count;
}

export interface SquadMemberSessionStats {
  key: string;
  name: string;
  primaryId?: string | null;
  platform?: string | null;
  isLocal: boolean;
  games: number;
  wins: number;
  losses: number;
  score: number;
  goals: number;
  assists: number;
  saves: number;
  shots: number;
  demos: number;
  touches: number;
}

export function aggregateSquadSessionStats(
  matches: SessionMatchSummary[] | undefined,
  playlistFilter: PlaylistKey | 'all' = 'all',
  localPrimaryId?: string | null,
  localPlayerName?: string | null,
): SquadMemberSessionStats[] {
  if (!matches || matches.length === 0) return [];
  const byKey = new Map<string, SquadMemberSessionStats>();
  const localPidLow = localPrimaryId?.toLowerCase() ?? null;
  const localNameLow = localPlayerName?.toLowerCase() ?? null;

  for (const m of matches) {
    if (playlistFilter !== 'all' && m.playlist !== playlistFilter) continue;
    if (!m.players || m.players.length === 0) continue;
    for (const p of m.players) {
      if (p.team !== 'blue') continue;
      const key = (p.primaryId || p.name).trim().toLowerCase();
      if (!key) continue;
      const isLocal =
        Boolean(p.isLocal) ||
        (localPidLow != null && p.primaryId?.toLowerCase() === localPidLow) ||
        (localNameLow != null && p.name.toLowerCase() === localNameLow);
      const existing = byKey.get(key);
      if (existing) {
        existing.games += 1;
        if (m.won) existing.wins += 1;
        else existing.losses += 1;
        existing.score += p.score;
        existing.goals += p.goals;
        existing.assists += p.assists;
        existing.saves += p.saves;
        existing.shots += p.shots;
        existing.demos += p.demos ?? 0;
        existing.touches += p.touches ?? 0;
        if (isLocal) existing.isLocal = true;
      } else {
        byKey.set(key, {
          key,
          name: p.name,
          primaryId: p.primaryId ?? null,
          platform: p.platform ?? null,
          isLocal,
          games: 1,
          wins: m.won ? 1 : 0,
          losses: m.won ? 0 : 1,
          score: p.score,
          goals: p.goals,
          assists: p.assists,
          saves: p.saves,
          shots: p.shots,
          demos: p.demos ?? 0,
          touches: p.touches ?? 0,
        });
      }
    }
  }

  return Array.from(byKey.values()).sort((a, b) => {
    if (a.isLocal !== b.isLocal) return a.isLocal ? -1 : 1;
    if (b.games !== a.games) return b.games - a.games;
    return b.score - a.score;
  });
}

export const DEMO_BOOST: Record<string, PlayerBoostState> = {
  'steam|76561198025202947|0': { boost: 92, boosting: true, demolished: false },
  'steam|76561198136644944|0': { boost: 44, boosting: false, demolished: false },
};

/** Unit test & browser-only layout fixture (never loaded in the live desktop overlay). */
export const DEMO_SESSION: SessionState = {
  startedAtSec: Math.floor(Date.now() / 1000) - 3600,
  lastResultAtSec: Math.floor(Date.now() / 1000) - 180,
  records: {
    ranked_2v2: { wins: 4, losses: 2, streak: 2, startMmr: 1190, currentMmr: 1208, mmrDelta: 18 },
    ranked_3v3: { wins: 1, losses: 1, streak: -1, startMmr: 1090, currentMmr: 1088, mmrDelta: -2 },
    hoops: { wins: 2, losses: 0, streak: 2, startMmr: 680, currentMmr: 697, mmrDelta: 17 },
  },
  recentMatches: [
    {
      matchGuid: 'PREVIEW-1',
      playlist: 'ranked_2v2',
      won: true,
      myScore: 3,
      oppScore: 1,
      arena: 'Mannfield (Snowy)',
      overtime: false,
      endedAtSec: Math.floor(Date.now() / 1000) - 180,
      players: [
        {
          name: 'Soulzz',
          primaryId: 'Steam|76561198025202947|0',
          platform: 'steam',
          team: 'blue',
          isLocal: true,
          score: 540,
          goals: 2,
          assists: 1,
          saves: 2,
          shots: 5,
          demos: 1,
          touches: 34,
        },
        {
          name: 'KRAZYdako',
          primaryId: 'Steam|76561198136644944|0',
          platform: 'steam',
          team: 'blue',
          isLocal: false,
          score: 430,
          goals: 1,
          assists: 2,
          saves: 1,
          shots: 3,
          demos: 2,
          touches: 29,
        },
        {
          name: 'EpicOpponent',
          primaryId: 'Epic|65d79a42dd13466f94d2bbc9ddf131cf|0',
          platform: 'epic',
          team: 'orange',
          isLocal: false,
          score: 310,
          goals: 1,
          assists: 0,
          saves: 2,
          shots: 3,
          demos: 0,
          touches: 24,
        },
        {
          name: 'XboxRival',
          primaryId: 'XboxOne|2535406323093615|0',
          platform: 'xbl',
          team: 'orange',
          isLocal: false,
          score: 225,
          goals: 0,
          assists: 1,
          saves: 1,
          shots: 2,
          demos: 1,
          touches: 19,
        },
      ],
    },
    {
      matchGuid: 'PREVIEW-2',
      playlist: 'ranked_2v2',
      won: true,
      myScore: 4,
      oppScore: 3,
      arena: 'DFH Stadium',
      overtime: true,
      endedAtSec: Math.floor(Date.now() / 1000) - 620,
      players: [
        {
          name: 'Soulzz',
          primaryId: 'Steam|76561198025202947|0',
          platform: 'steam',
          team: 'blue',
          isLocal: true,
          score: 620,
          goals: 3,
          assists: 0,
          saves: 1,
          shots: 6,
          demos: 2,
          touches: 41,
        },
        {
          name: 'KRAZYdako',
          primaryId: 'Steam|76561198136644944|0',
          platform: 'steam',
          team: 'blue',
          isLocal: false,
          score: 510,
          goals: 1,
          assists: 3,
          saves: 3,
          shots: 4,
          demos: 0,
          touches: 36,
        },
      ],
    },
    {
      matchGuid: 'PREVIEW-3',
      playlist: 'hoops',
      won: true,
      myScore: 5,
      oppScore: 2,
      arena: 'Dunk House',
      overtime: false,
      endedAtSec: Math.floor(Date.now() / 1000) - 1140,
      players: [
        {
          name: 'Soulzz',
          primaryId: 'Steam|76561198025202947|0',
          platform: 'steam',
          team: 'blue',
          isLocal: true,
          score: 480,
          goals: 3,
          assists: 1,
          saves: 2,
          shots: 5,
          demos: 0,
          touches: 28,
        },
        {
          name: 'KRAZYdako',
          primaryId: 'Steam|76561198136644944|0',
          platform: 'steam',
          team: 'blue',
          isLocal: false,
          score: 390,
          goals: 2,
          assists: 2,
          saves: 1,
          shots: 4,
          demos: 1,
          touches: 25,
        },
      ],
    },
  ],
};

export const DEMO_SNAPSHOT: ScoreboardSnapshot = {
  playlist: 'ranked_2v2',
  playlistLabel: 'Competitive 2v2',
  playlistSource: 'stats_api',
  headerText: 'Competitive 2v2 · Mannfield (Snowy)',
  lobbySignature: 'preview-2v2',
  matchGuid: 'PREVIEW-2V2',
  arena: 'Mannfield (Snowy)',
  leftTeam: { name: 'KRAZY', primaryColor: '#C1ECF3', secondaryColor: '#29C5FF', score: 0 },
  rightTeam: { name: 'RIVALS', primaryColor: '#F34AEF', secondaryColor: '#A21CAF', score: 0 },
  inMatch: true,
  scannedAtMs: Date.now(),
  statusNote: 'Browser preview mode — run desktop overlay for live Rocket League data.',
  players: [
    {
      rawName: '[KRZY] Soulzz',
      lookupName: 'Soulzz',
      primaryId: 'Steam|76561198025202947|0',
      platform: 'steam',
      clanTag: 'KRZY',
      team: 'blue',
      confidence: 1,
      mmr: {
        lookupName: 'Soulzz',
        primaryId: 'Steam|76561198025202947|0',
        platform: 'steam',
        status: 'ok',
        provider: 'psynet_live',
        fetchedAtSec: Math.floor(Date.now() / 1000),
        fromCache: false,
        playlists: [
          { key: 'ranked_2v2', name: 'Ranked Doubles 2v2', rating: 1208, tierName: 'Champion II', divisionName: 'Division I', peakRating: 1208, peakSource: 'observed' },
          { key: 'ranked_3v3', name: 'Ranked Standard 3v3', rating: 1088, tierName: 'Champion I', divisionName: 'Division I', peakRating: 1088, peakSource: 'observed' },
          { key: 'ranked_1v1', name: 'Ranked Duel 1v1', rating: 623, tierName: 'Platinum I', divisionName: 'Division IV', peakRating: 623, peakSource: 'observed' },
          { key: 'tournament', name: 'Tournament Matches', rating: 1182, tierName: 'Champion II', divisionName: 'Division I', peakRating: 1182, peakSource: 'observed' },
          { key: 'casual', name: 'Casual', rating: 1316, tierName: 'Unranked', divisionName: '', peakRating: 1316, peakSource: 'observed' },
          { key: 'hoops', name: 'Hoops', rating: 697, tierName: 'Platinum III', divisionName: 'Division II', peakRating: 697, peakSource: 'observed' },
          { key: 'rumble', name: 'Rumble', rating: 775, tierName: 'Diamond I', divisionName: 'Division II', peakRating: 775, peakSource: 'observed' },
          { key: 'dropshot', name: 'Dropshot', rating: 878, tierName: 'Diamond III', divisionName: 'Division III', peakRating: 878, peakSource: 'observed' },
          { key: 'snow_day', name: 'Snow Day', rating: 816, tierName: 'Diamond II', divisionName: 'Division III', peakRating: 816, peakSource: 'observed' },
        ],
      },
    },
    {
      rawName: '[KRZY] KRAZYdako',
      lookupName: 'KRAZYdako',
      primaryId: 'Steam|76561198136644944|0',
      platform: 'steam',
      clanTag: 'KRZY',
      team: 'blue',
      confidence: 1,
      mmr: {
        lookupName: 'KRAZYdako',
        primaryId: 'Steam|76561198136644944|0',
        platform: 'steam',
        status: 'ok',
        provider: 'psynet_live',
        fetchedAtSec: Math.floor(Date.now() / 1000),
        fromCache: false,
        playlists: [
          { key: 'ranked_2v2', name: 'Ranked Doubles 2v2', rating: 1250, tierName: 'Champion II', divisionName: 'Division III', peakRating: 1250, peakSource: 'observed' },
          { key: 'ranked_3v3', name: 'Ranked Standard 3v3', rating: 1121, tierName: 'Champion I', divisionName: 'Division II', peakRating: 1121, peakSource: 'observed' },
          { key: 'ranked_1v1', name: 'Ranked Duel 1v1', rating: 828, tierName: 'Diamond II', divisionName: 'Division II', peakRating: 828, peakSource: 'observed' },
          { key: 'tournament', name: 'Tournament Matches', rating: 1286, tierName: 'Champion II', divisionName: 'Division IV', peakRating: 1286, peakSource: 'observed' },
          { key: 'casual', name: 'Casual', rating: 1660, tierName: 'Unranked', divisionName: '', peakRating: 1660, peakSource: 'observed' },
        ],
      },
    },
    {
      rawName: 'EpicOpponent',
      lookupName: 'EpicOpponent',
      primaryId: 'Epic|65d79a42dd13466f94d2bbc9ddf131cf|0',
      platform: 'epic',
      clanTag: null,
      team: 'orange',
      confidence: 1,
      mmr: {
        lookupName: 'EpicOpponent',
        primaryId: 'Epic|65d79a42dd13466f94d2bbc9ddf131cf|0',
        platform: 'epic',
        status: 'ok',
        provider: 'psynet_live',
        fetchedAtSec: Math.floor(Date.now() / 1000),
        fromCache: false,
        playlists: [
          { key: 'ranked_2v2', name: 'Ranked Doubles 2v2', rating: 985, tierName: 'Diamond III', divisionName: 'Division IV', peakRating: 985, peakSource: 'observed' },
          { key: 'ranked_3v3', name: 'Ranked Standard 3v3', rating: 937, tierName: 'Diamond III', divisionName: 'Division II', peakRating: 937, peakSource: 'observed' },
        ],
      },
    },
    {
      rawName: 'XboxRival',
      lookupName: 'XboxRival',
      primaryId: 'XboxOne|2535406323093615|0',
      platform: 'xbl',
      clanTag: null,
      team: 'orange',
      confidence: 1,
      mmr: {
        lookupName: 'XboxRival',
        primaryId: 'XboxOne|2535406323093615|0',
        platform: 'xbl',
        status: 'ok',
        provider: 'psynet_live',
        fetchedAtSec: Math.floor(Date.now() / 1000),
        fromCache: false,
        playlists: [
          { key: 'ranked_2v2', name: 'Ranked Doubles 2v2', rating: 1915, tierName: 'Supersonic Legend', divisionName: '', peakRating: 1915, peakSource: 'observed' },
          { key: 'ranked_1v1', name: 'Ranked Duel 1v1', rating: 1445, tierName: 'Supersonic Legend', divisionName: '', peakRating: 1445, peakSource: 'observed' },
        ],
      },
    },
  ],
};
