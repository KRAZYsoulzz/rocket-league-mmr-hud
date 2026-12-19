import type {
  PlayerLiveEntry,
  PlaylistKey,
  PlaylistRating,
  ScoreboardSnapshot,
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

/** Unit test & browser-only layout fixture (never loaded in the live desktop overlay). */
export const DEMO_SESSION: SessionState = {
  startedAtSec: Math.floor(Date.now() / 1000) - 3600,
  lastResultAtSec: Math.floor(Date.now() / 1000) - 180,
  records: {
    ranked_2v2: { wins: 4, losses: 2, streak: 2 },
    ranked_3v3: { wins: 1, losses: 1, streak: -1 },
    hoops: { wins: 2, losses: 0, streak: 2 },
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
