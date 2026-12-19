export type PlaylistKey =
  | 'ranked_1v1'
  | 'ranked_2v2'
  | 'ranked_3v3'
  | 'rumble'
  | 'dropshot'
  | 'hoops'
  | 'snow_day'
  | 'tournament'
  | 'casual'
  | 'unknown';

export type TeamSide = 'blue' | 'orange';

export interface PlaylistRating {
  key: PlaylistKey;
  name: string;
  rating: number;
  tierName: string;
  divisionName: string;
  peakRating?: number | null;
  matchesPlayed?: number | null;
  winStreak?: number | null;
}

export interface PlayerMmrRecord {
  lookupName: string;
  platform?: string | null;
  status: 'ok' | 'not_found' | 'rate_limited' | 'blocked' | 'needs_api_key' | 'error';
  error?: string | null;
  playlists: PlaylistRating[];
  fetchedAtSec: number;
  fromCache: boolean;
}

export interface PlayerLiveEntry {
  rawName: string;
  lookupName: string;
  clanTag?: string | null;
  team: TeamSide;
  confidence: number;
  mmr?: PlayerMmrRecord | null;
}

export interface ScoreboardSnapshot {
  playlist: PlaylistKey;
  playlistLabel: string;
  playlistSource: string;
  headerText: string;
  lobbySignature: string;
  scannedAtMs: number;
  players: PlayerLiveEntry[];
  statusNote: string;
}

export interface MonitorInfo {
  index: number;
  id: number;
  label: string;
  primary: boolean;
  bounds: { x: number; y: number; width: number; height: number };
}

export interface AppSettings {
  autoScan: boolean;
  monitorIndex: number;
  trnApiKey: string;
  opacity: number;
  showPeak: boolean;
  showDivision: boolean;
  playlistOverride: PlaylistKey | 'auto';
}

export interface OcrStatus {
  ready: boolean;
  loading: boolean;
  error?: string | null;
  initMs: number;
  engine: string;
}

export interface PlaylistRecord {
  wins: number;
  losses: number;
  streak: number;
}

export interface SessionState {
  startedAtSec: number;
  lastResultAtSec: number;
  records: Record<string, PlaylistRecord>;
}
