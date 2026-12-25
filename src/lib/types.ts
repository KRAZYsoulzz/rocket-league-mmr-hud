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
  peakSource?: 'tracker' | 'observed' | string | null;
  matchesPlayed?: number | null;
  winStreak?: number | null;
}

export interface PlayerMmrRecord {
  lookupName: string;
  primaryId?: string | null;
  platform?: string | null;
  status: 'ok' | 'not_found' | 'rate_limited' | 'needs_id_or_key' | 'error' | string;
  error?: string | null;
  provider?: string | null;
  playlists: PlaylistRating[];
  fetchedAtSec: number;
  fromCache: boolean;
}

export interface PlayerLiveEntry {
  rawName: string;
  lookupName: string;
  primaryId?: string | null;
  platform?: string | null;
  clanTag?: string | null;
  team: TeamSide;
  confidence: number;
  mmr?: PlayerMmrRecord | null;
}

export interface TeamTheme {
  name: string;
  primaryColor: string;
  secondaryColor?: string | null;
  score?: number | null;
}

export interface ScoreboardSnapshot {
  playlist: PlaylistKey;
  playlistLabel: string;
  playlistSource: string;
  headerText: string;
  lobbySignature: string;
  matchGuid?: string | null;
  arena?: string | null;
  leftTeam: TeamTheme;
  rightTeam: TeamTheme;
  inMatch: boolean;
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

export interface HotkeyBindings {
  toggleDeck: string;
  toggleLock: string;
  realign: string;
}

export interface AppSettings {
  autoScan: boolean;
  /** -1 = Auto (follow Rocket League monitor), >= 0 = explicit monitor index */
  monitorIndex: number;
  /** 'overlay' = transparent top wings over RL; 'dashboard' = full at-a-glance window on secondary monitor */
  displayMode?: 'overlay' | 'dashboard';
  /** Monitor index for Second-Monitor Dashboard (-1 = auto-pick non-RL / secondary monitor) */
  dashboardMonitorIndex?: number;
  /** Run silently on Windows startup and automatically appear when Rocket League opens */
  launchWithRl?: boolean;
  /** Last app version whose changelog pop-up the user dismissed */
  lastSeenVersion?: string;
  mmrApiBase: string;
  rapidApiKey: string;
  opacity: number;
  hudScaleMode: 'auto' | 'manual';
  /** Rocket League Interface Scale (0.50 .. 1.30, e.g. 0.77 for 77%) */
  hudScale: number;
  /** Manual horizontal wing gap offset in px (-120 .. +120; positive = outward from score bug) */
  hudOffsetX: number;
  /** Manual vertical wing offset in px (-40 .. +80; positive = down) */
  hudOffsetY: number;
  /** Multiplier for the top-right Win/Loss session card (0.75 .. 1.80) */
  recordCardScale?: number;
  showPeak: boolean;
  showDivision: boolean;
  showBoost: boolean;
  /** When playing Casual / Extra Modes / Tournaments, show or swap in selected competitive rating(s). */
  extraModeCompDisplay: 'off' | 'alongside' | 'replace';
  /** Which competitive playlists to show alongside or in place of special modes. */
  extraModeCompPlaylists: PlaylistKey[];
  /** Customizable global hotkeys (defaults: F10 / F8 / F9). */
  hotkeys?: HotkeyBindings;
  playlistOverride: PlaylistKey | 'auto';
}

export interface PlayerBoostState {
  boost: number;
  boosting: boolean;
  demolished: boolean;
}

export interface OcrStatus {
  ready: boolean;
  loading: boolean;
  error?: string | null;
  initMs: number;
  engine: string;
}

export interface StatsApiStatus {
  iniFound: boolean;
  enabledInIni: boolean;
  configuredPort: number;
  connected: boolean;
  inMatch: boolean;
  lastEvent?: string | null;
}

export interface SystemTelemetryStatus {
  statsApi: StatsApiStatus;
  localPlayerName?: string | null;
  localPrimaryId?: string | null;
  activeSource: 'stats_api' | 'visual_ocr' | 'idle' | string;
  rlRunning: boolean;
  rlMonitorLabel: string;
  detectedHudScale?: number | null;
}

export interface PlaylistRecord {
  wins: number;
  losses: number;
  streak: number;
  startMmr?: number | null;
  currentMmr?: number | null;
  mmrDelta?: number;
}

export interface MatchPlayerStats {
  name: string;
  primaryId?: string | null;
  platform?: string | null;
  team: TeamSide;
  isLocal?: boolean;
  score: number;
  goals: number;
  assists: number;
  saves: number;
  shots: number;
  demos?: number;
  touches?: number;
}

export interface SessionMatchSummary {
  matchGuid?: string | null;
  playlist: PlaylistKey;
  won: boolean;
  myScore?: number | null;
  oppScore?: number | null;
  arena?: string | null;
  overtime: boolean;
  endedAtSec: number;
  mmrDelta?: number | null;
  players?: MatchPlayerStats[];
}

export interface SessionState {
  startedAtSec: number;
  lastResultAtSec: number;
  records: Record<string, PlaylistRecord>;
  recordedMatchGuids?: string[];
  recentMatches?: SessionMatchSummary[];
}

export interface UpdaterStatus {
  state: 'idle' | 'dev' | 'checking' | 'available' | 'downloading' | 'downloaded' | 'up-to-date' | 'error';
  version?: string;
  progress?: number;
  message?: string;
}
