import type { PlayerLiveEntry, PlaylistKey, PlaylistRating, ScoreboardSnapshot, SessionState } from './types';

export interface PlaylistMeta {
  key: PlaylistKey;
  label: string;
  short: string;
}

export const ALL_PLAYLISTS: PlaylistMeta[] = [
  { key: 'ranked_1v1', label: 'Competitive 1v1', short: '1v1' },
  { key: 'ranked_2v2', label: 'Competitive 2v2', short: '2v2' },
  { key: 'ranked_3v3', label: 'Competitive 3v3', short: '3v3' },
  { key: 'rumble', label: 'Rumble', short: 'Rumble' },
  { key: 'hoops', label: 'Hoops', short: 'Hoops' },
  { key: 'dropshot', label: 'Dropshot', short: 'Drop' },
  { key: 'snow_day', label: 'Snow Day', short: 'Snow' },
  { key: 'tournament', label: 'Tournament', short: 'Tourney' },
  { key: 'casual', label: 'Casual', short: 'Casual' },
];

export function playlistLabel(key: PlaylistKey): string {
  return ALL_PLAYLISTS.find((p) => p.key === key)?.label ?? 'Auto-Detecting';
}

export function playlistShort(key: PlaylistKey): string {
  return ALL_PLAYLISTS.find((p) => p.key === key)?.short ?? 'Auto';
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
  // Fallback priority: 2v2 → 3v3 → 1v1 → highest available rating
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
    .replace(/\s+/g, '');
  if (!includeDiv || !divisionName || clean === 'SSL' || clean === 'UR') return clean;
  const divMatch = divisionName.match(/\b(I{1,3}|IV|[1-4])\b/i);
  if (!divMatch) return clean;
  const num = { I: '1', II: '2', III: '3', IV: '4' }[divMatch[1].toUpperCase()] ?? divMatch[1];
  return `${clean} d${num}`;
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
  return 'text-slate-400 border-slate-600/40 bg-slate-800/50';
}

export function averageTeamMmr(players: PlayerLiveEntry[], team: 'blue' | 'orange', playlist: PlaylistKey): number | null {
  const vals = players
    .filter((p) => p.team === team)
    .map((p) => getRatingForPlaylist(p.mmr?.playlists, playlist)?.rating)
    .filter((v): v is number => typeof v === 'number');
  if (vals.length === 0) return null;
  return Math.round(vals.reduce((a, b) => a + b, 0) / vals.length);
}

export const DEMO_SESSION: SessionState = {
  startedAtSec: Math.floor(Date.now() / 1000) - 3600,
  lastResultAtSec: Math.floor(Date.now() / 1000) - 180,
  records: {
    ranked_2v2: { wins: 4, losses: 2, streak: 2 },
    ranked_3v3: { wins: 1, losses: 1, streak: -1 },
    hoops: { wins: 2, losses: 0, streak: 2 },
  },
};

export function winRatePercent(wins: number, losses: number): number | null {
  const total = wins + losses;
  if (total === 0) return null;
  return Math.round((wins / total) * 100);
}

/** Realistic preview snapshot used when inspecting layout outside live RL */
export const DEMO_SNAPSHOT: ScoreboardSnapshot = {
  playlist: 'ranked_2v2',
  playlistLabel: 'Competitive 2v2',
  playlistSource: 'header',
  headerText: 'COMPETITIVE 2v2 DOUBLES',
  lobbySignature: 'demo-2v2-hilltop',
  scannedAtMs: Date.now(),
  statusNote: 'Preview data — launch Rocket League to auto-scan live lobbies.',
  players: [
    {
      rawName: '[FLSD] KRAZYsoulzz',
      lookupName: 'KRAZYsoulzz',
      clanTag: 'FLSD',
      team: 'blue',
      confidence: 0.97,
      mmr: {
        lookupName: 'KRAZYsoulzz',
        platform: 'epic',
        status: 'ok',
        fetchedAtSec: Math.floor(Date.now() / 1000),
        fromCache: false,
        playlists: [
          { key: 'ranked_1v1', name: 'Ranked Duel 1v1', rating: 882, tierName: 'Diamond I', divisionName: 'Division II', peakRating: 915, matchesPlayed: 22, winStreak: 1 },
          { key: 'ranked_2v2', name: 'Ranked Doubles 2v2', rating: 1218, tierName: 'Champion II', divisionName: 'Division I', peakRating: 1264, matchesPlayed: 114, winStreak: 3 },
          { key: 'ranked_3v3', name: 'Ranked Standard 3v3', rating: 1134, tierName: 'Champion I', divisionName: 'Division III', peakRating: 1189, matchesPlayed: 68, winStreak: 0 },
          { key: 'rumble', name: 'Rumble', rating: 1090, tierName: 'Champion I', divisionName: 'Division I', peakRating: 1120, matchesPlayed: 19, winStreak: 2 },
          { key: 'hoops', name: 'Hoops', rating: 964, tierName: 'Diamond II', divisionName: 'Division IV', peakRating: 1002, matchesPlayed: 12, winStreak: 0 },
        ],
      },
    },
    {
      rawName: '[FLSD] DakRL',
      lookupName: 'DakRL',
      clanTag: 'FLSD',
      team: 'blue',
      confidence: 0.95,
      mmr: {
        lookupName: 'DakRL',
        platform: 'epic',
        status: 'ok',
        fetchedAtSec: Math.floor(Date.now() / 1000),
        fromCache: true,
        playlists: [
          { key: 'ranked_1v1', name: 'Ranked Duel 1v1', rating: 834, tierName: 'Platinum III', divisionName: 'Division IV', peakRating: 870, matchesPlayed: 15, winStreak: 0 },
          { key: 'ranked_2v2', name: 'Ranked Doubles 2v2', rating: 1196, tierName: 'Champion I', divisionName: 'Division IV', peakRating: 1241, matchesPlayed: 98, winStreak: 3 },
          { key: 'ranked_3v3', name: 'Ranked Standard 3v3', rating: 1102, tierName: 'Champion I', divisionName: 'Division II', peakRating: 1145, matchesPlayed: 41, winStreak: 1 },
          { key: 'snow_day', name: 'Snow Day', rating: 912, tierName: 'Diamond I', divisionName: 'Division III', peakRating: 940, matchesPlayed: 9, winStreak: 2 },
        ],
      },
    },
    {
      rawName: 'TurboReset99',
      lookupName: 'TurboReset99',
      clanTag: null,
      team: 'orange',
      confidence: 0.94,
      mmr: {
        lookupName: 'TurboReset99',
        platform: 'xbl',
        status: 'ok',
        fetchedAtSec: Math.floor(Date.now() / 1000),
        fromCache: false,
        playlists: [
          { key: 'ranked_2v2', name: 'Ranked Doubles 2v2', rating: 1242, tierName: 'Champion II', divisionName: 'Division II', peakRating: 1320, matchesPlayed: 162, winStreak: 4 },
          { key: 'ranked_3v3', name: 'Ranked Standard 3v3', rating: 1178, tierName: 'Champion II', divisionName: 'Division I', peakRating: 1210, matchesPlayed: 53, winStreak: 1 },
          { key: 'dropshot', name: 'Dropshot', rating: 880, tierName: 'Platinum III', divisionName: 'Division II', peakRating: 925, matchesPlayed: 14, winStreak: 0 },
        ],
      },
    },
    {
      rawName: '[APEX] BoostBandit',
      lookupName: 'BoostBandit',
      clanTag: 'APEX',
      team: 'orange',
      confidence: 0.91,
      mmr: {
        lookupName: 'BoostBandit',
        platform: 'psn',
        status: 'ok',
        fetchedAtSec: Math.floor(Date.now() / 1000),
        fromCache: false,
        playlists: [
          { key: 'ranked_2v2', name: 'Ranked Doubles 2v2', rating: 1205, tierName: 'Champion II', divisionName: 'Division I', peakRating: 1255, matchesPlayed: 88, winStreak: 0 },
          { key: 'ranked_3v3', name: 'Ranked Standard 3v3', rating: 1094, tierName: 'Champion I', divisionName: 'Division I', peakRating: 1118, matchesPlayed: 30, winStreak: 0 },
          { key: 'tournament', name: 'Tournament Matches', rating: 1298, tierName: 'Champion III', divisionName: 'Division II', peakRating: 1335, matchesPlayed: 27, winStreak: 2 },
        ],
      },
    },
  ],
};
