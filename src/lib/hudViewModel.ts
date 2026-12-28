import {
  sessionOverallStreak,
  totalSessionMmrDelta,
  totalSessionTotals,
  winRatePercent,
} from './playlists';
import type {
  AppSettings,
  HotkeyBindings,
  PlayerBoostState,
  PlayerLiveEntry,
  PlaylistKey,
  PlaylistRecord,
  SessionState,
} from './types';

export const DEFAULT_HOTKEYS: HotkeyBindings = {
  toggleDeck: 'F10',
  toggleLock: 'F8',
  realign: 'F9',
};

export const COMP_PLAYLIST_OPTIONS: ReadonlyArray<{ key: PlaylistKey; label: string }> = [
  { key: 'ranked_1v1', label: '1v1' },
  { key: 'ranked_2v2', label: '2v2' },
  { key: 'ranked_3v3', label: '3v3' },
];

export function findLocalPlayer(
  players: PlayerLiveEntry[],
  localPrimaryId?: string | null,
  localPlayerName?: string | null,
): PlayerLiveEntry | undefined {
  const pidLow = localPrimaryId ? localPrimaryId.toLowerCase() : null;
  const nameLow = localPlayerName ? localPlayerName.toLowerCase() : null;
  if (!pidLow && !nameLow) return undefined;
  return players.find(
    (p) =>
      (pidLow != null && p.primaryId != null && p.primaryId.toLowerCase() === pidLow) ||
      (nameLow != null && p.lookupName.toLowerCase() === nameLow),
  );
}

export interface SessionDisplayInput {
  session: SessionState;
  activePlaylist: PlaylistKey;
  hasLobby: boolean;
  playlistOverride: PlaylistKey | 'auto';
}

export interface SessionDisplayResult {
  lastPlayedPlaylist: PlaylistKey | null;
  displayPlaylist: PlaylistKey | null;
  displayRecord: PlaylistRecord;
  activeWinPct: number | null;
}

export function resolveSessionDisplay({
  session,
  activePlaylist,
  hasLobby,
  playlistOverride,
}: SessionDisplayInput): SessionDisplayResult {
  let lastPlayedPlaylist: PlaylistKey | null = null;
  const recent = session.recentMatches?.[0]?.playlist;
  if (recent && recent !== 'unknown') {
    lastPlayedPlaylist = recent;
  } else {
    for (const [k, rec] of Object.entries(session.records)) {
      if (k !== 'unknown' && (rec.wins > 0 || rec.losses > 0)) {
        lastPlayedPlaylist = k as PlaylistKey;
        break;
      }
    }
  }

  const displayPlaylist: PlaylistKey | null =
    (hasLobby || playlistOverride !== 'auto') && activePlaylist !== 'unknown'
      ? activePlaylist
      : lastPlayedPlaylist;

  const overallTotals = totalSessionTotals(session);
  const displayRecord: PlaylistRecord = displayPlaylist
    ? (session.records[displayPlaylist] ?? { wins: 0, losses: 0, streak: 0, mmrDelta: 0 })
    : {
        wins: overallTotals.wins,
        losses: overallTotals.losses,
        streak: sessionOverallStreak(session),
        mmrDelta: totalSessionMmrDelta(session),
      };

  const activeWinPct = winRatePercent(displayRecord.wins, displayRecord.losses);

  return {
    lastPlayedPlaylist,
    displayPlaylist,
    displayRecord,
    activeWinPct,
  };
}

export interface SpecialModePlaylistResult {
  isSpecialMode: boolean;
  selectedCompPlaylists: PlaylistKey[];
  useCompReplace: boolean;
  primaryDisplayPlaylist: PlaylistKey;
  sidePillPlaylists: PlaylistKey[];
  extraColumns: PlaylistKey[];
}

export function resolveSpecialModePlaylists(
  activePlaylist: PlaylistKey,
  extraModeCompDisplay?: AppSettings['extraModeCompDisplay'],
  extraModeCompPlaylists?: PlaylistKey[],
): SpecialModePlaylistResult {
  const isSpecialMode = !['ranked_1v1', 'ranked_2v2', 'ranked_3v3', 'unknown'].includes(
    activePlaylist,
  );
  const compDisplayMode = extraModeCompDisplay ?? 'off';
  const selectedCompPlaylists = (extraModeCompPlaylists ?? ['ranked_2v2']).filter(
    (k): k is PlaylistKey => k === 'ranked_1v1' || k === 'ranked_2v2' || k === 'ranked_3v3',
  );
  const useCompReplace =
    isSpecialMode && compDisplayMode === 'replace' && selectedCompPlaylists.length > 0;
  const primaryDisplayPlaylist: PlaylistKey = useCompReplace
    ? selectedCompPlaylists[0]
    : activePlaylist;
  const sidePillPlaylists: PlaylistKey[] =
    isSpecialMode && compDisplayMode === 'alongside'
      ? selectedCompPlaylists
      : useCompReplace
        ? selectedCompPlaylists.slice(1)
        : [];
  const altEnabled = compDisplayMode !== 'off';
  const extraColumns: PlaylistKey[] = useCompReplace
    ? selectedCompPlaylists.slice(1)
    : altEnabled && selectedCompPlaylists.length > 0
      ? selectedCompPlaylists.filter((k) => k !== primaryDisplayPlaylist)
      : [];

  return {
    isSpecialMode,
    selectedCompPlaylists,
    useCompReplace,
    primaryDisplayPlaylist,
    sidePillPlaylists,
    extraColumns,
  };
}

export interface BoostDisplay {
  pct: number;
  widthPct: number;
  label: string;
  title: string;
  textClass: string;
  barClass: string;
  demolished: boolean;
  boosting: boolean;
}

export function formatBoostState(
  state: PlayerBoostState | undefined,
  options?: { boostingGlow?: boolean },
): BoostDisplay | null {
  if (!state) return null;

  const pct = Math.max(0, Math.min(100, state.boost));
  const widthPct = state.demolished ? 0 : pct;
  const label = state.demolished ? 'KO' : String(pct);
  const title = `Live boost: ${state.demolished ? 'Demolished' : `${pct}`}`;
  const textClass = state.demolished
    ? 'text-rose-400'
    : pct <= 15
      ? 'text-rose-300'
      : state.boosting || pct >= 85
        ? 'text-amber-200'
        : 'text-amber-300/95';
  const boostingBarClass = options?.boostingGlow
    ? 'bg-gradient-to-r from-orange-500 via-amber-300 to-yellow-100 shadow-[0_0_8px_rgba(251,191,36,0.75)]'
    : 'bg-gradient-to-r from-orange-500 via-amber-300 to-yellow-100';
  const barClass = state.demolished
    ? 'bg-rose-500/50'
    : pct <= 15
      ? 'bg-gradient-to-r from-rose-500 to-amber-500'
      : state.boosting
        ? boostingBarClass
        : 'bg-gradient-to-r from-orange-500 via-amber-400 to-yellow-200';

  return {
    pct,
    widthPct,
    label,
    title,
    textClass,
    barClass,
    demolished: state.demolished,
    boosting: state.boosting,
  };
}

export function formatBoostDisplay(
  boostByPid: Record<string, PlayerBoostState>,
  primaryId: string | null | undefined,
  enabled: boolean,
  options?: { boostingGlow?: boolean },
): BoostDisplay | null {
  if (!enabled || !primaryId) return null;
  return formatBoostState(boostByPid[primaryId.toLowerCase()], options);
}
