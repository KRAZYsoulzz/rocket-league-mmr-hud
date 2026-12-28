import { useMemo, useState } from 'react';
import { AnimatePresence, motion } from 'framer-motion';
import {
  Activity,
  CheckCircle2,
  ChevronDown,
  ChevronRight,
  Download,
  Flame,
  KeyRound,
  Lock,
  Minimize2,
  Minus,
  Radio,
  RefreshCw,
  RotateCcw,
  Search,
  Server,
  Settings,
  Trash2,
  Trophy,
  Unlock,
  UserCheck,
  Users,
  X,
} from 'lucide-react';
import { buildClubPalette, platformBadge } from '../lib/colors';
import { RankEmblem } from './RankEmblem';
import {
  ALL_PLAYLISTS,
  aggregateSquadSessionStats,
  formatArenaName,
  formatMmrDelta,
  getRatingForPlaylist,
  playlistLabel,
  sessionOverallStreak,
  tierColorClass,
  totalSessionMmrDelta,
  totalSessionTotals,
  winRatePercent,
} from '../lib/playlists';
import type {
  AppSettings,
  MonitorInfo,
  OcrStatus,
  PlayerLiveEntry,
  PlayerMmrRecord,
  PlaylistKey,
  ScoreboardSnapshot,
  SessionMatchSummary,
  SessionState,
  SystemTelemetryStatus,
  UpdaterStatus,
} from '../lib/types';

const EMPTY_MATCHES: SessionMatchSummary[] = [];

export type DeckTab = 'playlists' | 'record' | 'lookup' | 'settings';

interface BreakdownDeckProps {
  inDesktop: boolean;
  deckTab: DeckTab;
  setDeckTab: (tab: DeckTab) => void;
  settings: AppSettings;
  updateSettings: (patch: Partial<AppSettings>) => void;
  snapshot: ScoreboardSnapshot;
  session: SessionState;
  telemetry: SystemTelemetryStatus | null;
  localPlayerMmr: PlayerMmrRecord | null;
  ocrStatus: OcrStatus | null;
  monitors: MonitorInfo[];
  activePlaylist: PlaylistKey;
  selectedPlayer: string;
  setSelectedPlayer: (name: string) => void;
  clickThrough: boolean;
  onToggleClickThrough: () => void;
  onBackToHud: () => void;
  onMinimize: () => void;
  onClose: () => void;
  onAdjustRecord: (playlist: PlaylistKey, deltaW: number, deltaL: number) => void;
  onResetSession: () => void;
  onClearCache: () => void;
  onForceScan: () => void;
  onDetectHudScale: () => void;
  onOpenExternal: (url: string) => void;
  appVersion: string;
  updaterStatus: UpdaterStatus;
  onCheckUpdates: () => void;
  onInstallUpdate: () => void;
  lookupInput: string;
  setLookupInput: (v: string) => void;
  lookupPlatform: string;
  setLookupPlatform: (v: string) => void;
  lookupLoading: boolean;
  lookupResult: PlayerMmrRecord | null;
  onManualLookup: (overrideQuery?: string, overridePlat?: string) => void;
}

export function BreakdownDeck({
  inDesktop,
  deckTab,
  setDeckTab,
  settings,
  updateSettings,
  snapshot,
  session,
  telemetry,
  localPlayerMmr,
  ocrStatus,
  monitors,
  activePlaylist,
  selectedPlayer,
  setSelectedPlayer,
  clickThrough,
  onToggleClickThrough,
  onBackToHud,
  onMinimize,
  onClose,
  onAdjustRecord,
  onResetSession,
  onClearCache,
  onForceScan,
  onDetectHudScale,
  onOpenExternal,
  appVersion,
  updaterStatus,
  onCheckUpdates,
  onInstallUpdate,
  lookupInput,
  setLookupInput,
  lookupPlatform,
  setLookupPlatform,
  lookupLoading,
  lookupResult,
  onManualLookup,
}: BreakdownDeckProps) {
  const leftPlayers = snapshot.players.filter((p) => p.team === 'blue');
  const rightPlayers = snapshot.players.filter((p) => p.team === 'orange');
  const focusedPlayer: PlayerLiveEntry | undefined =
    snapshot.players.find((p) => p.lookupName === selectedPlayer) ?? snapshot.players[0];

  const leftPal = buildClubPalette(snapshot.leftTeam?.primaryColor, '#29C5FF');
  const rightPal = buildClubPalette(snapshot.rightTeam?.primaryColor, '#FF7A1A');

  const [squadModeFilter, setSquadModeFilter] = useState<PlaylistKey | 'all'>('all');
  const [squadStatView, setSquadStatView] = useState<'totals' | 'avg'>('totals');
  const [squadRosterFilter, setSquadRosterFilter] = useState<'party' | 'all'>('party');
  const [expandedMatchKey, setExpandedMatchKey] = useState<string | null>(null);
  const [editingRecords, setEditingRecords] = useState(false);
  const [recordingHotkey, setRecordingHotkey] = useState<'toggleDeck' | 'toggleLock' | 'realign' | null>(null);
  const [hotkeyError, setHotkeyError] = useState<string | null>(null);

  const hotkeys = settings.hotkeys ?? { toggleDeck: 'F10', toggleLock: 'F8', realign: 'F9' };

  const normalizeHotkeyEvent = (e: KeyboardEvent): string | null => {
    const code = e.code;
    if (/^F([1-9]|1[0-2])$/.test(code)) return code;
    if (['Insert', 'Delete', 'Home', 'End', 'PageUp', 'PageDown', 'Pause', 'Backquote'].includes(code)) {
      return code === 'Backquote' ? '`' : code;
    }
    if (/^Numpad([0-9]|Multiply|Add|Subtract|Decimal|Divide)$/.test(code)) return code;
    return null;
  };

  const startHotkeyCapture = (field: 'toggleDeck' | 'toggleLock' | 'realign') => {
    setHotkeyError(null);
    setRecordingHotkey(field);
    void import('../lib/tauriBridge').then(({ bridge }) => bridge.setHotkeysPaused(true));
    const onKeyDown = (e: KeyboardEvent) => {
      e.preventDefault();
      e.stopPropagation();
      if (e.key === 'Escape') {
        cleanup();
        return;
      }
      const key = normalizeHotkeyEvent(e);
      if (!key) {
        setHotkeyError('Use F1–F12, Home/End/Ins/Del/PgUp/PgDn, Pause, `, or Numpad keys.');
        return;
      }
      const otherKeys = Object.entries(hotkeys)
        .filter(([k]) => k !== field)
        .map(([, v]) => v.toUpperCase());
      if (otherKeys.includes(key.toUpperCase())) {
        setHotkeyError(`${key} is already bound to another action.`);
        return;
      }
      updateSettings({ hotkeys: { ...hotkeys, [field]: key } });
      cleanup();
    };
    const cleanup = () => {
      window.removeEventListener('keydown', onKeyDown, true);
      setRecordingHotkey(null);
      void import('../lib/tauriBridge').then(({ bridge }) => bridge.setHotkeysPaused(false));
    };
    window.addEventListener('keydown', onKeyDown, true);
  };

  const totals = useMemo(() => totalSessionTotals(session), [session]);
  const totalPct = winRatePercent(totals.wins, totals.losses);
  const totalMmrDelta = useMemo(() => totalSessionMmrDelta(session), [session]);
  const overallStreak = useMemo(() => sessionOverallStreak(session), [session]);

  const statsConnected = telemetry?.statsApi?.connected ?? false;
  const localName = telemetry?.localPlayerName;
  const localPid = telemetry?.localPrimaryId;

  const recentMatches = session.recentMatches ?? EMPTY_MATCHES;
  const playedModes = useMemo(
    () =>
      Array.from(
        new Set(
          recentMatches
            .filter((m) => (m.players?.length ?? 0) > 0)
            .map((m) => m.playlist),
        ),
      ),
    [recentMatches],
  );
  const effectiveSquadFilter: PlaylistKey | 'all' =
    squadModeFilter === 'all' || playedModes.includes(squadModeFilter) ? squadModeFilter : 'all';
  const allSquadStats = useMemo(
    () => aggregateSquadSessionStats(recentMatches, effectiveSquadFilter, localPid, localName),
    [recentMatches, effectiveSquadFilter, localPid, localName],
  );
  const partySquadStats = useMemo(
    () => allSquadStats.filter((row) => row.isLocal || row.games >= 2),
    [allSquadStats],
  );
  const squadStats = squadRosterFilter === 'party' ? partySquadStats : allSquadStats;
  const hiddenRandomCount = allSquadStats.length - partySquadStats.length;
  const filteredMatches = useMemo(
    () =>
      effectiveSquadFilter === 'all'
        ? recentMatches
        : recentMatches.filter((m) => m.playlist === effectiveSquadFilter),
    [recentMatches, effectiveSquadFilter],
  );
  const fmtStat = (total: number, games: number, decimals = 1) =>
    squadStatView === 'totals'
      ? String(total)
      : games > 0
        ? decimals === 0
          ? String(Math.round(total / games))
          : (total / games).toFixed(decimals)
        : '0';
  const localLobbyEntry = snapshot.players.find(
    (p) =>
      (localPid && p.primaryId && p.primaryId.toLowerCase() === localPid.toLowerCase()) ||
      (localName && p.lookupName.toLowerCase() === localName.toLowerCase()),
  );
  const localPlaylists =
    localLobbyEntry?.mmr?.playlists ??
    localPlayerMmr?.playlists ??
    (!inDesktop ? snapshot.players[0]?.mmr?.playlists : undefined);

  const renderTeamBox = (
    title: string,
    players: PlayerLiveEntry[],
    pal: ReturnType<typeof buildClubPalette>,
  ) => (
    <div
      className="rounded-xl border p-2.5 flex flex-col gap-1.5"
      style={{
        borderColor: pal.border,
        background: `linear-gradient(180deg, ${pal.tintSoft} 0%, rgba(10, 15, 26, 0.72) 100%)`,
      }}
    >
      <div className="flex items-center justify-between text-[10px] font-bold uppercase tracking-wider">
        <span style={{ color: pal.text }}>{title}</span>
      </div>
      <div className="flex flex-col gap-1">
        {players.map((p) => {
          const r = getRatingForPlaylist(p.mmr?.playlists, activePlaylist);
          const plat = platformBadge(p.platform ?? p.mmr?.platform);
          const selected = focusedPlayer?.lookupName === p.lookupName;
          return (
            <button
              key={p.primaryId ?? p.lookupName}
              onClick={() => setSelectedPlayer(p.lookupName)}
              className={`w-full flex items-center justify-between gap-2 px-2 py-1.5 rounded-lg border text-left transition ${
                selected
                  ? 'bg-white/[0.1] border-white/30'
                  : 'bg-black/30 border-white/10 hover:bg-white/[0.06]'
              }`}
            >
              <div className="flex items-center gap-1.5 min-w-0">
                {plat && (
                  <span
                    className={`px-1.5 py-px rounded text-[8.5px] font-bold border leading-none shrink-0 ${plat.cls}`}
                  >
                    {plat.label === 'Epic Games' ? 'Epic' : plat.label === 'Nintendo Switch' ? 'Switch' : plat.label}
                  </span>
                )}
                {p.clanTag && (
                  <span className="text-[10px] font-mono-num text-slate-400 shrink-0">
                    [{p.clanTag}]
                  </span>
                )}
                <span className="text-[12px] font-semibold text-white truncate">
                  {p.lookupName}
                </span>
              </div>
              <div className="flex items-center gap-1.5 shrink-0">
                {r?.peakSource === 'tracker' && r?.peakRating != null && (
                  <span className="font-mono-num text-[10px] text-slate-400">
                    Peak {r.peakRating}
                  </span>
                )}
                <RankEmblem
                  tierName={r?.tierName}
                  size={22}
                  title={
                    r
                      ? `${r.tierName}${r.divisionName ? ` · ${r.divisionName}` : ''}`
                      : 'Unranked'
                  }
                />
                <span
                  className="font-mono-num text-[13px] font-bold min-w-[36px] text-right"
                  style={{ color: pal.text }}
                >
                  {r ? r.rating : p.mmr == null ? '...' : '\u2014'}
                </span>
              </div>
            </button>
          );
        })}
      </div>
    </div>
  );

  return (
    <div className="pointer-events-auto w-full h-full max-w-[780px] max-h-[620px] flex flex-col bg-[#070b12]/96 text-slate-100 rounded-2xl border border-white/15 overflow-hidden shadow-2xl">
        {/* Header */}
        <header className="hud-banner-bg drag-region shrink-0 px-4 py-3 border-b border-white/10 flex items-center justify-between gap-3">
          <div className="flex items-center gap-2.5 min-w-0">
            <img
              src="/art/rl-emblem.jpg"
              alt="ScoreWings"
              className="w-9 h-9 rounded-lg object-cover border border-sky-400/35 shadow-md shrink-0"
            />
            <div className="min-w-0">
              <div className="flex items-center gap-2 flex-wrap">
                <span className="font-display text-[16px] font-bold tracking-wider text-white leading-none">
                  SCOREWINGS
                </span>
                <span
                  className={`inline-flex items-center gap-1 px-2 py-0.5 rounded-full text-[9.5px] font-semibold uppercase tracking-wider border ${
                    statsConnected
                      ? 'border-emerald-400/45 bg-emerald-500/15 text-emerald-200'
                      : 'border-sky-400/40 bg-sky-500/15 text-sky-200'
                  }`}
                >
                  <Radio className="w-2.5 h-2.5" />
                  {statsConnected ? 'STATS API LIVE' : 'VISUAL STANDBY'}
                </span>
                {localName && (
                  <span className="inline-flex items-center gap-1 text-[10.5px] text-slate-300">
                    <UserCheck className="w-3 h-3 text-sky-300" />
                    {localName}
                  </span>
                )}
              </div>
              <div className="text-[11.5px] text-slate-300 mt-0.5 truncate">
                <span className="font-semibold text-sky-300">{playlistLabel(activePlaylist)}</span>
                {snapshot.arena ? ` · ${formatArenaName(snapshot.arena)}` : ''}
                {telemetry?.rlMonitorLabel ? ` · ${telemetry.rlMonitorLabel}` : ''}
              </div>
            </div>
          </div>

          <div className="no-drag flex items-center gap-1.5 shrink-0">
            {updaterStatus.state === 'downloaded' && (
              <button
                onClick={onInstallUpdate}
                title={`Restart to install v${updaterStatus.version ?? 'latest'}`}
                className="px-2.5 py-1.5 rounded-md border border-emerald-400/50 bg-emerald-500/20 text-emerald-200 hover:bg-emerald-500/30 text-[10.5px] font-semibold inline-flex items-center gap-1 transition animate-pulse"
              >
                <Download className="w-3.5 h-3.5" />
                Update v{updaterStatus.version}
              </button>
            )}
            <button
              onClick={onToggleClickThrough}
              title={`Toggle Click-Through Lock (${hotkeys.toggleLock})`}
              className={`px-2 py-1.5 rounded-md border text-[10.5px] font-semibold inline-flex items-center gap-1 transition ${
                clickThrough
                  ? 'border-amber-400/50 bg-amber-500/20 text-amber-200'
                  : 'border-white/10 bg-black/45 text-slate-300 hover:bg-white/10'
              }`}
            >
              {clickThrough ? <Lock className="w-3.5 h-3.5" /> : <Unlock className="w-3.5 h-3.5" />}
              {hotkeys.toggleLock}
            </button>
            <button
              onClick={onBackToHud}
              title={`Return to In-Game Score Wings (${hotkeys.toggleDeck})`}
              className="px-2.5 py-1.5 rounded-md border border-sky-400/40 bg-sky-500/15 text-sky-200 hover:bg-sky-500/25 text-[10.5px] font-semibold inline-flex items-center gap-1 transition"
            >
              <Minimize2 className="w-3.5 h-3.5" />
              HUD ({hotkeys.toggleDeck})
            </button>
            <button
              onClick={onMinimize}
              title="Minimize"
              className="p-1.5 rounded-md border border-white/10 bg-black/45 text-slate-300 hover:bg-white/10 transition"
            >
              <Minus className="w-3.5 h-3.5" />
            </button>
            <button
              onClick={onClose}
              title="Close Overlay"
              className="p-1.5 rounded-md border border-white/10 bg-black/45 text-slate-300 hover:bg-rose-500/30 hover:text-rose-200 transition"
            >
              <X className="w-3.5 h-3.5" />
            </button>
          </div>
        </header>

        {/* Navigation Tabs */}
        <nav className="shrink-0 flex items-center gap-1.5 px-4 pt-2.5 pb-2 border-b border-white/10 bg-[#0a0f1a]/80">
          {(
            [
              { id: 'playlists', label: 'Lobby Breakdown', icon: Activity },
              { id: 'record', label: 'Session Record', icon: Trophy },
              { id: 'lookup', label: 'Manual Lookup', icon: Search },
              { id: 'settings', label: 'Settings', icon: Settings },
            ] as const
          ).map(({ id, label, icon: Icon }) => (
            <button
              key={id}
              onClick={() => setDeckTab(id)}
              className={`flex-1 flex items-center justify-center gap-1.5 py-2 rounded-lg text-[11.5px] font-semibold transition border ${
                deckTab === id
                  ? 'bg-sky-500/20 border-sky-400/45 text-sky-100'
                  : 'bg-transparent border-transparent text-slate-400 hover:text-slate-200 hover:bg-white/5'
              }`}
            >
              <Icon className="w-3.5 h-3.5" />
              {label}
            </button>
          ))}
        </nav>

        {/* Main Content */}
        <AnimatePresence mode="wait">
          <motion.div
            key={deckTab}
            initial={{ opacity: 0, y: 4 }}
            animate={{ opacity: 1, y: 0 }}
            exit={{ opacity: 0, y: -4 }}
            transition={{ duration: 0.12 }}
            className="flex-1 min-h-0 overflow-y-auto rl-scroll p-4"
          >
            {/* TAB 1: LOBBY BREAKDOWN */}
            {deckTab === 'playlists' && (
              <div className="flex flex-col gap-3.5">
                {snapshot.players.length > 0 ? (
                  <>
                    <div className="grid grid-cols-1 md:grid-cols-2 gap-3">
                      {renderTeamBox(
                        `${snapshot.leftTeam?.name || 'MY TEAM'} (YOUR TEAM)`,
                        leftPlayers,
                        leftPal,
                      )}
                      {renderTeamBox(
                        `${snapshot.rightTeam?.name || 'OPPONENTS'}`,
                        rightPlayers,
                        rightPal,
                      )}
                    </div>

                    {focusedPlayer && (
                      <div className="rounded-xl border border-white/12 bg-white/[0.025] p-3">
                        <div className="flex items-center justify-between gap-2 pb-2.5 mb-2.5 border-b border-white/10">
                          <div className="flex items-center gap-2 min-w-0">
                            <span className="font-display text-[15px] font-bold text-white truncate">
                              {focusedPlayer.lookupName}
                            </span>
                            {platformBadge(focusedPlayer.platform ?? focusedPlayer.mmr?.platform) && (
                              <span
                                className={`px-1.5 py-0.5 rounded text-[9px] font-bold border ${
                                  platformBadge(
                                    focusedPlayer.platform ?? focusedPlayer.mmr?.platform,
                                  )!.cls
                                }`}
                              >
                                {
                                  platformBadge(
                                    focusedPlayer.platform ?? focusedPlayer.mmr?.platform,
                                  )!.label
                                }
                              </span>
                            )}
                            {focusedPlayer.mmr?.fromCache && (
                              <span className="text-[9.5px] px-1.5 py-0.5 rounded bg-slate-800 text-slate-300">
                                Cached
                              </span>
                            )}
                          </div>
                          {focusedPlayer.primaryId && (
                            <span className="font-mono-num text-[10px] text-slate-400 truncate max-w-[260px]">
                              {focusedPlayer.primaryId}
                            </span>
                          )}
                        </div>

                        {focusedPlayer.mmr?.playlists?.length ? (
                          <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-2">
                            {focusedPlayer.mmr.playlists.map((pl) => {
                              const isCurrent = pl.key === activePlaylist;
                              return (
                                <div
                                  key={`${pl.key}-${pl.name}`}
                                  className={`px-2.5 py-2 rounded-lg border flex items-center justify-between gap-2 ${
                                    isCurrent
                                      ? 'border-sky-400/50 bg-sky-500/15'
                                      : 'border-white/10 bg-black/30'
                                  }`}
                                >
                                  <div className="flex items-center gap-2 min-w-0">
                                    <RankEmblem tierName={pl.tierName} size={30} />
                                    <div className="min-w-0">
                                      <div className="flex items-center gap-1.5">
                                        <span className="text-[11.5px] font-semibold text-white truncate">
                                          {pl.name.replace(/^Ranked\s+/i, '').replace(/\s+Matches$/i, '')}
                                        </span>
                                        {isCurrent && (
                                          <span className="text-[8.5px] font-bold uppercase px-1 py-px rounded bg-sky-400/25 text-sky-200 shrink-0">
                                            Live
                                          </span>
                                        )}
                                      </div>
                                      <div className="flex items-center gap-1.5 mt-1 flex-wrap">
                                        <span
                                          className={`text-[9.5px] font-semibold px-1.5 py-px rounded border ${tierColorClass(
                                            pl.tierName,
                                          )}`}
                                        >
                                          {pl.tierName}
                                          {pl.divisionName ? ` · ${pl.divisionName}` : ''}
                                        </span>
                                        {pl.matchesPlayed != null && (
                                          <span className="text-[9.5px] text-slate-400 font-mono-num">
                                            {pl.matchesPlayed} {pl.matchesPlayed === 1 ? 'Game' : 'Games'}
                                          </span>
                                        )}
                                        {pl.winStreak != null && pl.winStreak !== 0 && (
                                          <span
                                            className={`text-[9.5px] font-mono-num font-semibold ${
                                              pl.winStreak > 0 ? 'text-emerald-300' : 'text-rose-300'
                                            }`}
                                          >
                                            {pl.winStreak > 0
                                              ? `${pl.winStreak} Win Streak`
                                              : `${Math.abs(pl.winStreak)} Loss Streak`}
                                          </span>
                                        )}
                                      </div>
                                    </div>
                                  </div>
                                  <div className="text-right shrink-0">
                                    <div className="font-mono-num text-[15px] font-bold text-white">
                                      {pl.rating}
                                    </div>
                                    {pl.peakSource === 'tracker' && pl.peakRating != null && (
                                      <div className="font-mono-num text-[9.5px] text-slate-300">
                                        Peak {pl.peakRating}
                                      </div>
                                    )}
                                  </div>
                                </div>
                              );
                            })}
                          </div>
                        ) : (
                          <div className="py-5 text-center text-[12px] text-slate-300">
                            {focusedPlayer.mmr?.error ||
                              (focusedPlayer.mmr == null
                                ? 'Loading live PsyNet MMR...'
                                : 'No playlist ratings available for this player.')}
                          </div>
                        )}
                      </div>
                    )}
                  </>
                ) : (
                  <div className="rounded-xl border border-white/10 bg-white/[0.025] p-6 text-center flex flex-col items-center gap-3">
                    <div className="text-[14px] font-semibold text-white">
                      Ready — Waiting for a Rocket League Match
                    </div>
                    <p className="text-[12px] text-slate-400 max-w-md leading-relaxed">
                      Join any online match and ScoreWings will automatically read every player's
                      exact platform ID, custom club colors, playlist, and live MMR — zero buttons
                      required.
                    </p>
                    <div className="flex items-center gap-2 flex-wrap justify-center">
                      {localPid && (
                        <button
                          onClick={() => {
                            setDeckTab('lookup');
                            setLookupInput(localPid);
                            setLookupPlatform('auto');
                            onManualLookup(localPid, 'auto');
                          }}
                          className="px-3.5 py-2 rounded-lg bg-sky-500/20 border border-sky-400/45 text-sky-100 text-[12px] font-semibold hover:bg-sky-500/30 transition"
                        >
                          Check My Live Ranks ({localName ?? 'Me'})
                        </button>
                      )}
                      <button
                        onClick={onForceScan}
                        className="px-3.5 py-2 rounded-lg bg-white/5 border border-white/15 text-slate-200 text-[12px] font-semibold hover:bg-white/10 inline-flex items-center gap-1.5 transition"
                      >
                        <RefreshCw className="w-3.5 h-3.5" />
                        Visual Scan (F9)
                      </button>
                    </div>
                  </div>
                )}
              </div>
            )}

            {/* TAB 2: SESSION RECORD */}
            {deckTab === 'record' && (
              <div className="flex flex-col gap-3.5">
                <div className="flex items-center justify-between px-3.5 py-2.5 rounded-xl border border-white/12 bg-white/[0.03]">
                  <div className="flex items-center gap-4">
                    <div>
                      <div className="text-[10px] uppercase tracking-wider text-slate-400 font-semibold">
                        Total Session
                      </div>
                      <div className="font-mono-num text-[18px] font-bold flex items-center gap-2">
                        <span>
                          <span className="text-emerald-300">{totals.wins}W</span>
                          <span className="text-slate-500 mx-1.5">-</span>
                          <span className="text-rose-300">{totals.losses}L</span>
                        </span>
                        {totalPct != null && (
                          <span className="text-[12px] text-slate-300">{totalPct}%</span>
                        )}
                        {totalMmrDelta !== 0 && (
                          <span
                            className={`inline-flex items-center px-2 py-0.5 rounded-full text-[11px] font-bold border leading-none ${
                              totalMmrDelta > 0
                                ? 'bg-emerald-500/18 border-emerald-400/40 text-emerald-200'
                                : 'bg-rose-500/18 border-rose-400/40 text-rose-200'
                            }`}
                          >
                            {formatMmrDelta(totalMmrDelta)} MMR
                          </span>
                        )}
                        {overallStreak > 0 && (
                          <span className="inline-flex items-center gap-1 px-2 py-0.5 rounded-full text-[11px] font-bold bg-emerald-500/18 border border-emerald-400/40 text-emerald-200 leading-none">
                            <Flame className="w-3 h-3 text-amber-300" />
                            {overallStreak} Win Streak
                          </span>
                        )}
                        {overallStreak < 0 && (
                          <span className="inline-flex items-center gap-1 px-2 py-0.5 rounded-full text-[11px] font-bold bg-rose-500/18 border border-rose-400/40 text-rose-200 leading-none">
                            {Math.abs(overallStreak)} Loss Streak
                          </span>
                        )}
                      </div>
                    </div>
                  </div>
                  <div className="flex items-center gap-1.5 shrink-0">
                    <button
                      onClick={() => setEditingRecords((v) => !v)}
                      className={`inline-flex items-center gap-1 px-2.5 py-1.5 rounded-lg border text-[11px] font-semibold transition ${
                        editingRecords
                          ? 'border-sky-400/50 bg-sky-500/20 text-sky-100'
                          : 'border-white/15 bg-white/5 hover:bg-white/10 text-slate-200'
                      }`}
                    >
                      {editingRecords ? 'Done' : 'Adjust'}
                    </button>
                    <button
                      onClick={onResetSession}
                      className="inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded-lg border border-rose-400/35 bg-rose-500/12 hover:bg-rose-500/25 text-[11px] font-semibold text-rose-200 transition"
                    >
                      <RotateCcw className="w-3.5 h-3.5" />
                      Reset
                    </button>
                  </div>
                </div>

                <div className="grid grid-cols-1 sm:grid-cols-2 md:grid-cols-3 gap-1.5">
                  {ALL_PLAYLISTS.map((pl) => {
                    const rec = session.records[pl.key] ?? { wins: 0, losses: 0, streak: 0 };
                    const hasGames = rec.wins > 0 || rec.losses > 0;
                    const pct = winRatePercent(rec.wins, rec.losses);
                    const isCurrent = pl.key === activePlaylist;
                    const myRank = localPlaylists?.find((p) => p.key === pl.key);
                    return (
                      <div
                        key={pl.key}
                        className={`flex flex-col gap-1.5 px-2.5 py-1.5 rounded-lg border transition ${
                          isCurrent
                            ? 'border-amber-400/45 bg-amber-500/10'
                            : hasGames
                              ? 'border-white/15 bg-white/[0.04]'
                              : 'border-white/[0.07] bg-white/[0.015] opacity-75'
                        }`}
                      >
                        <div className="flex items-center gap-2 min-w-0">
                          <RankEmblem
                            tierName={myRank?.tierName}
                            size={26}
                            title={
                              myRank
                                ? `${myRank.tierName}${myRank.divisionName ? ` · ${myRank.divisionName}` : ''} (${myRank.rating})`
                                : 'Unranked'
                            }
                          />
                          <div className="min-w-0 flex-1">
                            <div className="flex items-center gap-1">
                              <span className="text-[11.5px] font-semibold text-white truncate">
                                {pl.label}
                              </span>
                              {isCurrent && (
                                <span className="text-[8px] uppercase px-1 rounded bg-amber-400/25 text-amber-200 font-bold shrink-0">
                                  Active
                                </span>
                              )}
                            </div>
                            <div className="flex items-center gap-1.5 mt-0.5 text-[10.5px] font-mono-num flex-wrap leading-tight">
                              <span className="text-emerald-300 font-bold">{rec.wins}W</span>
                              <span className="text-rose-300 font-bold">{rec.losses}L</span>
                              {pct != null && <span className="text-slate-300">{pct}%</span>}
                              {rec.streak > 0 && (
                                <span
                                  className={`inline-flex items-center gap-0.5 px-1 py-px rounded text-[9px] font-bold border leading-none ${
                                    rec.streak >= 2
                                      ? 'bg-amber-500/18 border-amber-400/40 text-amber-200'
                                      : 'bg-emerald-500/15 border-emerald-400/35 text-emerald-200'
                                  }`}
                                >
                                  {rec.streak >= 2 && <Flame className="w-2.5 h-2.5" />}Win {rec.streak}
                                </span>
                              )}
                              {rec.streak < 0 && (
                                <span className="inline-flex items-center px-1 py-px rounded text-[9px] font-bold border bg-rose-500/18 border-rose-400/40 text-rose-200 leading-none">
                                  Loss {Math.abs(rec.streak)}
                                </span>
                              )}
                              {myRank && (
                                <span className="text-[9.5px] text-slate-400 font-semibold">
                                  {myRank.rating}
                                </span>
                              )}
                              {(rec.mmrDelta ?? 0) !== 0 && (
                                <span
                                  className={`text-[9.5px] font-bold ${
                                    (rec.mmrDelta ?? 0) > 0 ? 'text-emerald-300' : 'text-rose-300'
                                  }`}
                                >
                                  ({formatMmrDelta(rec.mmrDelta ?? 0)})
                                </span>
                              )}
                            </div>
                          </div>
                        </div>

                        {editingRecords && (
                          <div className="flex items-center gap-1.5 pt-1 border-t border-white/10">
                            <div className="flex-1 inline-flex items-center justify-between rounded border border-emerald-400/25 bg-black/35 overflow-hidden">
                              <span className="px-1.5 text-[9px] font-bold text-emerald-300/80 border-r border-white/10">
                                Win
                              </span>
                              <div className="flex items-center">
                                <button
                                  onClick={() => onAdjustRecord(pl.key, -1, 0)}
                                  disabled={rec.wins === 0}
                                  title="Subtract 1 win"
                                  className="w-[20px] h-[20px] text-[11px] font-bold text-slate-300 hover:bg-white/10 disabled:opacity-25 transition leading-none"
                                >
                                  -
                                </button>
                                <button
                                  onClick={() => onAdjustRecord(pl.key, 1, 0)}
                                  title="Add 1 win"
                                  className="w-[20px] h-[20px] text-[11px] font-bold text-emerald-200 bg-emerald-500/15 hover:bg-emerald-500/30 transition leading-none"
                                >
                                  +
                                </button>
                              </div>
                            </div>
                            <div className="flex-1 inline-flex items-center justify-between rounded border border-rose-400/25 bg-black/35 overflow-hidden">
                              <span className="px-1.5 text-[9px] font-bold text-rose-300/80 border-r border-white/10">
                                Loss
                              </span>
                              <div className="flex items-center">
                                <button
                                  onClick={() => onAdjustRecord(pl.key, 0, -1)}
                                  disabled={rec.losses === 0}
                                  title="Subtract 1 loss"
                                  className="w-[20px] h-[20px] text-[11px] font-bold text-slate-300 hover:bg-white/10 disabled:opacity-25 transition leading-none"
                                >
                                  -
                                </button>
                                <button
                                  onClick={() => onAdjustRecord(pl.key, 0, 1)}
                                  title="Add 1 loss"
                                  className="w-[20px] h-[20px] text-[11px] font-bold text-rose-200 bg-rose-500/15 hover:bg-rose-500/30 transition leading-none"
                                >
                                  +
                                </button>
                              </div>
                            </div>
                          </div>
                        )}
                      </div>
                    );
                  })}
                </div>

                {/* Nightly Squad Scoreboard Totals & Averages */}
                <div className="rounded-xl border border-white/12 bg-white/[0.025] p-3 flex flex-col gap-2.5">
                  <div className="flex items-center justify-between gap-2 flex-wrap">
                    <div className="flex items-center gap-1.5">
                      <Users className="w-3.5 h-3.5 text-sky-400" />
                      <span className="text-[11px] font-semibold uppercase tracking-wider text-slate-200">
                        Nightly Squad Stats
                      </span>
                      {squadStats.length > 0 && (() => {
                        const gameCount = filteredMatches.filter(
                          (m) => (m.players?.length ?? 0) > 0,
                        ).length;
                        return (
                          <span className="text-[10px] font-mono-num text-slate-400">
                            ({gameCount} {gameCount === 1 ? 'Game' : 'Games'})
                          </span>
                        );
                      })()}
                    </div>
                    <div className="flex items-center gap-1.5 flex-wrap">
                      <div className="inline-flex rounded-md border border-white/12 bg-black/40 p-0.5 text-[10px] font-semibold">
                        <button
                          onClick={() => setSquadRosterFilter('party')}
                          className={`px-2 py-0.5 rounded transition ${
                            squadRosterFilter === 'party'
                              ? 'bg-sky-500/25 text-sky-200'
                              : 'text-slate-400 hover:text-slate-200'
                          }`}
                          title="Show you and repeat teammates (2+ games together)"
                        >
                          Party Only{hiddenRandomCount > 0 && squadRosterFilter === 'party' ? ` (-${hiddenRandomCount})` : ''}
                        </button>
                        <button
                          onClick={() => setSquadRosterFilter('all')}
                          className={`px-2 py-0.5 rounded transition ${
                            squadRosterFilter === 'all'
                              ? 'bg-sky-500/25 text-sky-200'
                              : 'text-slate-400 hover:text-slate-200'
                          }`}
                        >
                          All Teammates
                        </button>
                      </div>
                      <div className="inline-flex rounded-md border border-white/12 bg-black/40 p-0.5 text-[10px] font-semibold">
                        <button
                          onClick={() => setSquadStatView('totals')}
                          className={`px-2 py-0.5 rounded transition ${
                            squadStatView === 'totals'
                              ? 'bg-sky-500/25 text-sky-200'
                              : 'text-slate-400 hover:text-slate-200'
                          }`}
                        >
                          Totals
                        </button>
                        <button
                          onClick={() => setSquadStatView('avg')}
                          className={`px-2 py-0.5 rounded transition ${
                            squadStatView === 'avg'
                              ? 'bg-sky-500/25 text-sky-200'
                              : 'text-slate-400 hover:text-slate-200'
                          }`}
                        >
                          Per-Game Avg
                        </button>
                      </div>
                    </div>
                  </div>

                  {playedModes.length > 0 && (
                    <div className="flex items-center gap-1 flex-wrap">
                      <button
                        onClick={() => setSquadModeFilter('all')}
                        className={`px-2 py-0.5 rounded text-[10px] font-semibold border transition ${
                          effectiveSquadFilter === 'all'
                            ? 'border-sky-400/50 bg-sky-500/20 text-sky-200'
                            : 'border-white/10 bg-white/[0.03] text-slate-400 hover:text-slate-200'
                        }`}
                      >
                        All Modes
                      </button>
                      {playedModes.map((modeKey) => (
                        <button
                          key={modeKey}
                          onClick={() => setSquadModeFilter(modeKey)}
                          className={`px-2 py-0.5 rounded text-[10px] font-semibold border transition ${
                            effectiveSquadFilter === modeKey
                              ? 'border-sky-400/50 bg-sky-500/20 text-sky-200'
                              : 'border-white/10 bg-white/[0.03] text-slate-400 hover:text-slate-200'
                          }`}
                        >
                          {playlistLabel(modeKey)}
                        </button>
                      ))}
                    </div>
                  )}

                  {squadStats.length > 0 ? (
                    <div className="overflow-x-auto">
                      <table className="w-full text-left border-collapse text-[11px]">
                        <thead>
                          <tr className="text-[9.5px] uppercase tracking-wider text-slate-400 border-b border-white/10">
                            <th className="py-1 pr-2 font-semibold">Player</th>
                            <th className="py-1 px-1.5 text-right font-semibold">Games</th>
                            <th className="py-1 px-1.5 text-right font-semibold">Record</th>
                            <th className="py-1 px-1.5 text-right font-semibold">Score</th>
                            <th className="py-1 px-1.5 text-right font-semibold">Goals</th>
                            <th className="py-1 px-1.5 text-right font-semibold">Assists</th>
                            <th className="py-1 px-1.5 text-right font-semibold">Saves</th>
                            <th className="py-1 px-1.5 text-right font-semibold">Shots</th>
                            <th className="py-1 pl-1.5 text-right font-semibold">Demos</th>
                          </tr>
                        </thead>
                        <tbody className="divide-y divide-white/5 font-mono-num">
                          {squadStats.map((row) => {
                            const plat = platformBadge(row.platform);
                            return (
                              <tr key={row.key} className="hover:bg-white/[0.03]">
                                <td className="py-1.5 pr-2 font-sans">
                                  <div className="flex items-center gap-1.5 min-w-0">
                                    {plat && (
                                      <span
                                        className={`px-1.5 py-px rounded text-[8.5px] font-bold border leading-none shrink-0 ${plat.cls}`}
                                      >
                                        {plat.label === 'Epic Games' ? 'Epic' : plat.label === 'Nintendo Switch' ? 'Switch' : plat.label}
                                      </span>
                                    )}
                                    <span className="font-semibold text-white truncate max-w-[140px]">
                                      {row.name}
                                    </span>
                                    {row.isLocal && (
                                      <span className="text-[8.5px] uppercase px-1 py-px rounded bg-sky-400/20 text-sky-200 font-bold shrink-0">
                                        You
                                      </span>
                                    )}
                                  </div>
                                </td>
                                <td className="py-1.5 px-1.5 text-right text-slate-300">
                                  {row.games}
                                </td>
                                <td className="py-1.5 px-1.5 text-right whitespace-nowrap">
                                  <span className="text-emerald-300 font-semibold">{row.wins}</span>
                                  <span className="text-slate-500">-</span>
                                  <span className="text-rose-300 font-semibold">{row.losses}</span>
                                </td>
                                <td className="py-1.5 px-1.5 text-right font-bold text-white">
                                  {fmtStat(row.score, row.games, 0)}
                                </td>
                                <td className="py-1.5 px-1.5 text-right text-sky-200 font-semibold">
                                  {fmtStat(row.goals, row.games)}
                                </td>
                                <td className="py-1.5 px-1.5 text-right text-slate-200">
                                  {fmtStat(row.assists, row.games)}
                                </td>
                                <td className="py-1.5 px-1.5 text-right text-emerald-200">
                                  {fmtStat(row.saves, row.games)}
                                </td>
                                <td className="py-1.5 px-1.5 text-right text-slate-300">
                                  {fmtStat(row.shots, row.games)}
                                </td>
                                <td className="py-1.5 pl-1.5 text-right text-amber-300">
                                  {fmtStat(row.demos, row.games)}
                                </td>
                              </tr>
                            );
                          })}
                        </tbody>
                      </table>
                    </div>
                  ) : (
                    <div className="text-[11px] text-slate-400">
                      Finish a match with Stats API connected to auto-save squad scoreboards and
                      calculate nightly totals &amp; averages for you and your party.
                    </div>
                  )}
                </div>

                {filteredMatches.length > 0 && (
                  <div className="rounded-xl border border-white/10 bg-white/[0.02] p-3">
                    <div className="flex items-center justify-between mb-2">
                      <div className="text-[10.5px] font-semibold uppercase tracking-wider text-slate-400">
                        Match Scoreboard History
                      </div>
                      <span className="text-[10px] text-slate-500">
                        Click a match to inspect box score
                      </span>
                    </div>
                    <div className="flex flex-col gap-1.5">
                      {filteredMatches.slice(0, 15).map((m, i) => {
                        const rowKey = `${m.matchGuid ?? i}-${m.endedAtSec}`;
                        const hasBox = (m.players?.length ?? 0) > 0;
                        const isOpen = hasBox && expandedMatchKey === rowKey;
                        return (
                          <div
                            key={rowKey}
                            className="rounded-lg bg-black/30 border border-white/5 overflow-hidden"
                          >
                            <button
                              type="button"
                              disabled={!hasBox}
                              onClick={() =>
                                setExpandedMatchKey((prev) => (prev === rowKey ? null : rowKey))
                              }
                              className={`w-full flex items-center justify-between text-[11.5px] px-2.5 py-1.5 text-left transition ${
                                hasBox ? 'hover:bg-white/[0.04] cursor-pointer' : 'cursor-default'
                              }`}
                            >
                              <div className="flex items-center gap-2 min-w-0">
                                {hasBox &&
                                  (isOpen ? (
                                    <ChevronDown className="w-3 h-3 text-slate-400 shrink-0" />
                                  ) : (
                                    <ChevronRight className="w-3 h-3 text-slate-400 shrink-0" />
                                  ))}
                                <span
                                  className={`px-1.5 py-0.5 rounded text-[9.5px] font-bold uppercase shrink-0 ${
                                    m.won
                                      ? 'bg-emerald-500/20 text-emerald-300'
                                      : 'bg-rose-500/20 text-rose-300'
                                  }`}
                                >
                                  {m.won ? 'WIN' : 'LOSS'}
                                </span>
                                <span className="font-semibold text-white shrink-0">
                                  {playlistLabel(m.playlist)}
                                </span>
                                {m.arena && (
                                  <span className="text-slate-400 truncate">
                                    {formatArenaName(m.arena)}
                                  </span>
                                )}
                                {m.overtime && (
                                  <span className="text-[9.5px] px-1.5 py-px rounded bg-amber-500/20 text-amber-200 font-semibold shrink-0">
                                    Overtime
                                  </span>
                                )}
                              </div>
                              <div className="flex items-center gap-2 shrink-0 ml-2 font-mono-num">
                                {m.mmrDelta != null && m.mmrDelta !== 0 && (
                                  <span
                                    className={`text-[10.5px] font-bold ${
                                      m.mmrDelta > 0 ? 'text-emerald-300' : 'text-rose-300'
                                    }`}
                                  >
                                    {formatMmrDelta(m.mmrDelta)}
                                  </span>
                                )}
                                {m.myScore != null && m.oppScore != null && (
                                  <span className="font-bold text-slate-200">
                                    {m.myScore} - {m.oppScore}
                                  </span>
                                )}
                              </div>
                            </button>

                            {isOpen && m.players && (
                              <div className="px-2.5 pb-2 pt-1 border-t border-white/5 bg-black/35 overflow-x-auto">
                                <table className="w-full text-left border-collapse text-[10.5px]">
                                  <thead>
                                    <tr className="text-[9px] uppercase tracking-wider text-slate-500">
                                      <th className="py-1 pr-2">Player</th>
                                      <th className="py-1 px-1.5 text-right">Score</th>
                                      <th className="py-1 px-1.5 text-right">Goals</th>
                                      <th className="py-1 px-1.5 text-right">Assists</th>
                                      <th className="py-1 px-1.5 text-right">Saves</th>
                                      <th className="py-1 px-1.5 text-right">Shots</th>
                                      <th className="py-1 pl-1.5 text-right">Demos</th>
                                    </tr>
                                  </thead>
                                  <tbody className="divide-y divide-white/5 font-mono-num">
                                    {m.players.map((p, pi) => (
                                      <tr key={`${p.primaryId ?? p.name}-${pi}`}>
                                        <td className="py-1 pr-2 font-sans">
                                          <span
                                            className={`inline-block w-1.5 h-1.5 rounded-full mr-1.5 align-middle ${
                                              p.team === 'blue' ? 'bg-sky-400' : 'bg-orange-400'
                                            }`}
                                          />
                                          <span className="text-slate-100 font-medium">
                                            {p.name}
                                          </span>
                                          {p.isLocal && (
                                            <span className="ml-1 text-[8px] uppercase px-1 rounded bg-sky-500/20 text-sky-200 font-bold">
                                              You
                                            </span>
                                          )}
                                        </td>
                                        <td className="py-1 px-1.5 text-right font-semibold text-white">
                                          {p.score}
                                        </td>
                                        <td className="py-1 px-1.5 text-right text-sky-200">
                                          {p.goals}
                                        </td>
                                        <td className="py-1 px-1.5 text-right text-slate-200">
                                          {p.assists}
                                        </td>
                                        <td className="py-1 px-1.5 text-right text-emerald-200">
                                          {p.saves}
                                        </td>
                                        <td className="py-1 px-1.5 text-right text-slate-300">
                                          {p.shots}
                                        </td>
                                        <td className="py-1 pl-1.5 text-right text-amber-300">
                                          {p.demos ?? 0}
                                        </td>
                                      </tr>
                                    ))}
                                  </tbody>
                                </table>
                              </div>
                            )}
                          </div>
                        );
                      })}
                    </div>
                  </div>
                )}
              </div>
            )}

            {/* TAB 3: MANUAL LOOKUP */}
            {deckTab === 'lookup' && (
              <div className="flex flex-col gap-3">
                <div className="flex gap-2">
                  <input
                    value={lookupInput}
                    onChange={(e) => setLookupInput(e.target.value)}
                    onKeyDown={(e) => e.key === 'Enter' && onManualLookup()}
                    placeholder="Steam vanity, SteamID64, PrimaryId (Steam|...|0 / Epic|...|0 / XboxOne|...|0), or recent player"
                    className="flex-1 px-3 py-2 rounded-lg bg-slate-900 border border-white/15 text-[12px] text-white placeholder:text-slate-400 focus:outline-none focus:border-sky-400"
                  />
                  <select
                    value={lookupPlatform}
                    onChange={(e) => setLookupPlatform(e.target.value)}
                    className="px-2.5 py-2 rounded-lg bg-slate-900 border border-white/15 text-[11.5px] text-slate-200"
                  >
                    <option value="auto">Auto</option>
                    <option value="steam">Steam</option>
                    <option value="epic">Epic</option>
                    <option value="xbl">Xbox</option>
                    <option value="psn">PSN</option>
                    <option value="switch">Switch</option>
                  </select>
                  <button
                    onClick={() => onManualLookup()}
                    disabled={lookupLoading}
                    className="px-4 py-2 rounded-lg bg-gradient-to-r from-sky-500 to-cyan-500 text-slate-950 text-[12px] font-bold tracking-wide hover:brightness-110 disabled:opacity-60 transition shrink-0"
                  >
                    {lookupLoading ? 'Checking...' : 'Check MMR'}
                  </button>
                </div>

                {localPid && (
                  <div className="flex items-center gap-2 text-[11px] text-slate-400">
                    <span>Quick check:</span>
                    <button
                      onClick={() => {
                        setLookupInput(localPid);
                        setLookupPlatform('auto');
                        onManualLookup(localPid, 'auto');
                      }}
                      className="px-2 py-0.5 rounded bg-sky-500/15 border border-sky-400/35 text-sky-200 hover:bg-sky-500/25 font-semibold transition"
                    >
                      {localName ?? 'My Account'} ({localPid})
                    </button>
                  </div>
                )}

                {lookupResult && (
                  <div className="rounded-xl border border-white/12 bg-white/[0.03] p-3 flex flex-col gap-2.5">
                    <div className="flex items-center justify-between gap-2">
                      <div className="flex items-center gap-2">
                        <span className="font-display font-bold text-[15px] text-white">
                          {lookupResult.lookupName}
                        </span>
                        {platformBadge(lookupResult.platform) && (
                          <span
                            className={`px-1.5 py-0.5 rounded text-[9px] font-bold border ${
                              platformBadge(lookupResult.platform)!.cls
                            }`}
                          >
                            {platformBadge(lookupResult.platform)!.label}
                          </span>
                        )}
                      </div>
                      <span className="font-mono-num text-[10px] text-slate-400">
                        {lookupResult.primaryId ?? lookupResult.status}
                      </span>
                    </div>

                    {lookupResult.error && (
                      <div className="text-[11.5px] text-amber-200 bg-amber-500/10 border border-amber-400/30 rounded-lg px-3 py-2">
                        {lookupResult.error}
                      </div>
                    )}

                    {lookupResult.playlists.length > 0 && (
                      <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-2">
                        {lookupResult.playlists.map((pl) => (
                          <div
                            key={`${pl.key}-${pl.name}`}
                            className="flex items-center justify-between px-2.5 py-2 rounded-lg bg-black/35 border border-white/10"
                          >
                            <div className="flex items-center gap-2 min-w-0">
                              <RankEmblem tierName={pl.tierName} size={28} />
                              <div className="min-w-0">
                                <div className="text-[11.5px] font-semibold text-white truncate">
                                  {pl.name.replace(/^Ranked\s+/i, '').replace(/\s+Matches$/i, '')}
                                </div>
                                <div className="text-[10px] text-slate-400 mt-0.5">
                                  {pl.tierName}
                                  {pl.divisionName ? ` · ${pl.divisionName}` : ''}
                                  {pl.matchesPlayed != null
                                    ? ` · ${pl.matchesPlayed} ${pl.matchesPlayed === 1 ? 'Game' : 'Games'}`
                                    : ''}
                                </div>
                              </div>
                            </div>
                            <div className="text-right shrink-0">
                              <div className="font-mono-num text-[14px] font-bold text-sky-300">
                                {pl.rating}
                              </div>
                              {pl.peakSource === 'tracker' && pl.peakRating != null && (
                                <div className="font-mono-num text-[9.5px] text-slate-400">
                                  Peak {pl.peakRating}
                                </div>
                              )}
                            </div>
                          </div>
                        ))}
                      </div>
                    )}
                  </div>
                )}
              </div>
            )}

            {/* TAB 4: SETTINGS */}
            {deckTab === 'settings' && (
              <div className="grid grid-cols-1 md:grid-cols-2 gap-4 text-[12px]">
                {/* Left Column: Overlay & Monitor */}
                <div className="flex flex-col gap-3">
                  <div className="flex flex-col gap-1.5 p-2.5 rounded-lg bg-white/[0.03] border border-white/10">
                    <div className="flex items-center justify-between gap-2">
                      <span className="text-[11px] font-semibold text-slate-200">
                        Display Mode
                      </span>
                      <div className="inline-flex rounded-md border border-white/12 bg-black/40 p-0.5 text-[10px] font-semibold">
                        <button
                          type="button"
                          onClick={() => updateSettings({ displayMode: 'overlay' })}
                          className={`px-2 py-0.5 rounded transition ${
                            (settings.displayMode ?? 'overlay') === 'overlay'
                              ? 'bg-sky-500/25 text-sky-100'
                              : 'text-slate-400 hover:text-slate-200'
                          }`}
                        >
                          In-Game Overlay
                        </button>
                        <button
                          type="button"
                          onClick={() => updateSettings({ displayMode: 'dashboard' })}
                          className={`px-2 py-0.5 rounded transition ${
                            settings.displayMode === 'dashboard'
                              ? 'bg-sky-500/25 text-sky-100'
                              : 'text-slate-400 hover:text-slate-200'
                          }`}
                        >
                          Second Monitor
                        </button>
                      </div>
                    </div>
                    {settings.displayMode === 'dashboard' && (
                      <select
                        value={settings.dashboardMonitorIndex ?? -1}
                        onChange={(e) =>
                          updateSettings({ dashboardMonitorIndex: Number(e.target.value) })
                        }
                        className="px-2 py-1.5 rounded-md bg-slate-900 border border-white/15 text-[11px] text-white"
                      >
                        <option value={-1}>Auto (Secondary / Non-RL Monitor)</option>
                        {monitors.map((m) => (
                          <option key={m.index} value={m.index}>
                            {m.label}
                          </option>
                        ))}
                      </select>
                    )}
                  </div>

                  <label className="flex items-center justify-between gap-3 p-2.5 rounded-lg bg-white/[0.03] border border-white/10 cursor-pointer">
                    <div className="min-w-0">
                      <div className="font-semibold text-white text-[11.5px]">
                        Launch with Rocket League
                      </div>
                      <div className="text-[10px] text-slate-400">
                        Wait silently on Windows startup &amp; appear when RL opens.
                      </div>
                    </div>
                    <input
                      type="checkbox"
                      checked={settings.launchWithRl ?? false}
                      onChange={(e) => updateSettings({ launchWithRl: e.target.checked })}
                      className="w-4 h-4 shrink-0 accent-sky-400"
                    />
                  </label>

                  <div className="flex flex-col gap-1">
                    <span className="text-[11px] font-semibold text-slate-200">
                      Overlay Monitor
                    </span>
                    <select
                      value={settings.monitorIndex}
                      onChange={(e) => updateSettings({ monitorIndex: Number(e.target.value) })}
                      className="px-2.5 py-2 rounded-lg bg-slate-900 border border-white/15 text-[12px] text-white"
                    >
                      <option value={-1}>Auto (Follow Rocket League Window)</option>
                      {monitors.map((m) => (
                        <option key={m.index} value={m.index}>
                          {m.label}
                        </option>
                      ))}
                    </select>
                  </div>

                  <div className="flex flex-col gap-1">
                    <span className="text-[11px] font-semibold text-slate-200">
                      Playlist Override
                    </span>
                    <select
                      value={settings.playlistOverride}
                      onChange={(e) =>
                        updateSettings({
                          playlistOverride: e.target.value as PlaylistKey | 'auto',
                        })
                      }
                      className="px-2.5 py-2 rounded-lg bg-slate-900 border border-white/15 text-[12px] text-white"
                    >
                      <option value="auto">Auto-Detect from Match (Recommended)</option>
                      {ALL_PLAYLISTS.map((p) => (
                        <option key={p.key} value={p.key}>
                          {p.label}
                        </option>
                      ))}
                    </select>
                  </div>

                  <div className="flex flex-col gap-1.5 p-2 rounded-lg bg-white/[0.03] border border-white/10">
                    <div className="flex items-center justify-between gap-2 text-[10.5px]">
                      <span className="font-semibold text-slate-200 inline-flex items-center gap-1.5">
                        HUD Alignment
                        <span
                          className={`text-[8.5px] uppercase px-1.5 py-px rounded font-bold ${
                            settings.hudScaleMode === 'auto'
                              ? 'bg-emerald-500/20 text-emerald-300'
                              : 'bg-amber-500/20 text-amber-200'
                          }`}
                        >
                          {settings.hudScaleMode === 'auto' ? 'Auto' : 'Manual'}
                        </span>
                      </span>
                      <div className="flex items-center gap-1">
                        <button
                          type="button"
                          onClick={onDetectHudScale}
                          title="Measure Rocket League's score bug right now (F9)"
                          className="px-1.5 py-0.5 rounded border border-sky-400/35 bg-sky-500/15 hover:bg-sky-500/25 text-[9.5px] font-semibold text-sky-200 transition"
                        >
                          Auto-Detect
                        </button>
                        {((settings.hudOffsetX ?? 0) !== 0 || (settings.hudOffsetY ?? 0) !== 0) && (
                          <button
                            type="button"
                            onClick={() => updateSettings({ hudOffsetX: 0, hudOffsetY: 0 })}
                            title="Reset X/Y offsets to 0px"
                            className="px-1.5 py-0.5 rounded border border-white/15 bg-white/5 hover:bg-white/10 text-[9.5px] font-semibold text-slate-300 transition"
                          >
                            Reset
                          </button>
                        )}
                      </div>
                    </div>

                    <div className="grid grid-cols-2 gap-x-3 gap-y-1.5">
                      <label className="flex flex-col gap-0.5">
                        <div className="flex items-center justify-between text-[10px]">
                          <span className="text-slate-300 font-medium">Size</span>
                          <span className="font-mono-num text-sky-300 font-bold">
                            {Math.round((settings.hudScale ?? 1.0) * 100)}%
                          </span>
                        </div>
                        <input
                          type="range"
                          min={0.5}
                          max={1.3}
                          step={0.01}
                          value={settings.hudScale ?? 1.0}
                          onChange={(e) =>
                            updateSettings({
                              hudScaleMode: 'manual',
                              hudScale: Number(e.target.value),
                            })
                          }
                          className="w-full h-1.5 accent-sky-400 cursor-pointer"
                        />
                      </label>

                      <label className="flex flex-col gap-0.5">
                        <div className="flex items-center justify-between text-[10px]">
                          <span className="text-slate-300 font-medium">Opacity</span>
                          <span className="font-mono-num text-sky-300 font-bold">
                            {Math.round(settings.opacity * 100)}%
                          </span>
                        </div>
                        <input
                          type="range"
                          min={0.45}
                          max={1}
                          step={0.02}
                          value={settings.opacity}
                          onChange={(e) => updateSettings({ opacity: Number(e.target.value) })}
                          className="w-full h-1.5 accent-sky-400 cursor-pointer"
                        />
                      </label>

                      <label className="flex flex-col gap-0.5">
                        <div className="flex items-center justify-between text-[10px]">
                          <span className="text-slate-300 font-medium">X Offset</span>
                          <span className="font-mono-num text-sky-300 font-bold">
                            {(settings.hudOffsetX ?? 0) > 0
                              ? `+${settings.hudOffsetX}`
                              : (settings.hudOffsetX ?? 0)}
                            px
                          </span>
                        </div>
                        <input
                          type="range"
                          min={-120}
                          max={120}
                          step={1}
                          value={settings.hudOffsetX ?? 0}
                          onChange={(e) =>
                            updateSettings({
                              hudScaleMode: 'manual',
                              hudOffsetX: Number(e.target.value),
                            })
                          }
                          className="w-full h-1.5 accent-sky-400 cursor-pointer"
                        />
                      </label>

                      <label className="flex flex-col gap-0.5">
                        <div className="flex items-center justify-between text-[10px]">
                          <span className="text-slate-300 font-medium">Y Offset</span>
                          <span className="font-mono-num text-sky-300 font-bold">
                            {(settings.hudOffsetY ?? 0) > 0
                              ? `+${settings.hudOffsetY}`
                              : (settings.hudOffsetY ?? 0)}
                            px
                          </span>
                        </div>
                        <input
                          type="range"
                          min={-40}
                          max={80}
                          step={1}
                          value={settings.hudOffsetY ?? 0}
                          onChange={(e) =>
                            updateSettings({
                              hudScaleMode: 'manual',
                              hudOffsetY: Number(e.target.value),
                            })
                          }
                          className="w-full h-1.5 accent-sky-400 cursor-pointer"
                        />
                      </label>

                      <label className="col-span-2 flex flex-col gap-0.5 pt-0.5 border-t border-white/10">
                        <div className="flex items-center justify-between text-[10px]">
                          <span className="text-slate-300 font-medium">Session Card Size</span>
                          <span className="font-mono-num text-sky-300 font-bold">
                            {Math.round((settings.recordCardScale ?? 1.15) * 100)}%
                          </span>
                        </div>
                        <input
                          type="range"
                          min={0.75}
                          max={1.8}
                          step={0.05}
                          value={settings.recordCardScale ?? 1.15}
                          onChange={(e) =>
                            updateSettings({ recordCardScale: Number(e.target.value) })
                          }
                          className="w-full h-1.5 accent-sky-400 cursor-pointer"
                        />
                      </label>
                    </div>
                  </div>

                  <label className="flex items-center justify-between gap-3 p-2.5 rounded-lg bg-white/[0.03] border border-white/10 cursor-pointer">
                    <div className="min-w-0">
                      <div className="font-semibold text-white text-[11.5px]">Rank Tag</div>
                      <div className="text-[10px] text-slate-400">
                        Show colored rank &amp; division tags on overlay wings.
                      </div>
                    </div>
                    <input
                      type="checkbox"
                      checked={settings.showDivision}
                      onChange={(e) => updateSettings({ showDivision: e.target.checked })}
                      className="w-4 h-4 shrink-0 accent-sky-400"
                    />
                  </label>

                  <label className="flex items-center justify-between gap-3 p-2.5 rounded-lg bg-white/[0.03] border border-white/10 cursor-pointer">
                    <div className="min-w-0">
                      <div className="font-semibold text-white text-[11.5px]">
                        Live Boost Trackers
                      </div>
                      <div className="text-[10px] text-slate-400">
                        Live teammate boost bars on wings (all players in replays/spectator).
                      </div>
                    </div>
                    <input
                      type="checkbox"
                      checked={settings.showBoost}
                      onChange={(e) => updateSettings({ showBoost: e.target.checked })}
                      className="w-4 h-4 shrink-0 accent-sky-400"
                    />
                  </label>

                  <div className="flex flex-col gap-1.5 p-2.5 rounded-lg bg-white/[0.03] border border-white/10">
                    <div className="flex items-center justify-between gap-2">
                      <div className="min-w-0">
                        <div className="font-semibold text-white text-[11.5px]">
                          Special Modes Comp Rating
                        </div>
                        <div className="text-[10px] text-slate-400">
                          In Casual, Extra Modes &amp; Tournaments.
                        </div>
                      </div>
                      <div className="inline-flex rounded-md border border-white/12 bg-black/40 p-0.5 text-[9.5px] font-semibold shrink-0">
                        {(
                          [
                            { id: 'off', label: 'Off' },
                            { id: 'alongside', label: 'Side Pill' },
                            { id: 'replace', label: 'Replace' },
                          ] as const
                        ).map((opt) => (
                          <button
                            key={opt.id}
                            type="button"
                            onClick={() => updateSettings({ extraModeCompDisplay: opt.id })}
                            className={`px-2 py-0.5 rounded transition ${
                              (settings.extraModeCompDisplay ?? 'off') === opt.id
                                ? 'bg-sky-500/25 text-sky-200'
                                : 'text-slate-400 hover:text-slate-200'
                            }`}
                          >
                            {opt.label}
                          </button>
                        ))}
                      </div>
                    </div>
                    {(settings.extraModeCompDisplay ?? 'off') !== 'off' && (
                      <div className="flex items-center gap-1.5 pt-0.5">
                        <span className="text-[10px] text-slate-400 mr-0.5">Show:</span>
                        {(
                          [
                            { key: 'ranked_1v1', label: '1v1' },
                            { key: 'ranked_2v2', label: '2v2' },
                            { key: 'ranked_3v3', label: '3v3' },
                          ] as const
                        ).map((opt) => {
                          const current = settings.extraModeCompPlaylists ?? ['ranked_2v2'];
                          const active = current.includes(opt.key);
                          return (
                            <button
                              key={opt.key}
                              type="button"
                              onClick={() => {
                                const next = active
                                  ? current.filter((k) => k !== opt.key)
                                  : [...current, opt.key];
                                updateSettings({ extraModeCompPlaylists: next });
                              }}
                              className={`px-2 py-0.5 rounded border text-[10px] font-semibold transition ${
                                active
                                  ? 'border-sky-400/50 bg-sky-500/20 text-sky-100'
                                  : 'border-white/10 bg-black/30 text-slate-400 hover:text-slate-200'
                              }`}
                            >
                              {opt.label}
                            </button>
                          );
                        })}
                        {(settings.extraModeCompPlaylists?.length ?? 0) === 0 && (
                          <span className="text-[9.5px] text-amber-300 ml-1">Pick at least one</span>
                        )}
                      </div>
                    )}
                  </div>

                  <label className="flex items-center justify-between gap-3 p-2.5 rounded-lg bg-white/[0.03] border border-white/10 cursor-pointer">
                    <div className="min-w-0">
                      <div className="font-semibold text-white text-[11.5px]">
                        Visual OCR Fallback
                      </div>
                      <div className="text-[10px] text-slate-400">
                        Only runs if Stats API isn't connected.
                      </div>
                    </div>
                    <input
                      type="checkbox"
                      checked={settings.autoScan}
                      onChange={(e) => updateSettings({ autoScan: e.target.checked })}
                      className="w-4 h-4 shrink-0 accent-sky-400"
                    />
                  </label>
                </div>

                {/* Right Column: Live MMR Backend & Telemetry */}
                <div className="flex flex-col gap-3">
                  {/* Live Status Card */}
                  <div className="p-3 rounded-xl bg-white/[0.03] border border-white/10 flex flex-col gap-1.5 text-[11px]">
                    <div className="font-semibold text-slate-200 mb-0.5">Live Pipeline Status</div>
                    <div className="flex items-center justify-between">
                      <span className="text-slate-400">Official Stats API (TCP)</span>
                      <span
                        className={`font-semibold inline-flex items-center gap-1 ${
                          statsConnected ? 'text-emerald-300' : 'text-amber-300'
                        }`}
                      >
                        <CheckCircle2 className="w-3 h-3" />
                        {statsConnected
                          ? `Connected :${telemetry?.statsApi.configuredPort}`
                          : telemetry?.statsApi.enabledInIni
                            ? `Ready :${telemetry.statsApi.configuredPort} (Launch RL)`
                            : 'TAStatsAPI.ini Off'}
                      </span>
                    </div>
                    <div className="flex items-center justify-between">
                      <span className="text-slate-400">Launch.log Identity</span>
                      <span className="text-slate-200 font-mono-num">
                        {localName ?? 'Not detected'}
                      </span>
                    </div>
                    <div className="flex items-center justify-between">
                      <span className="text-slate-400">PaddleOCR Fallback</span>
                      <span className="text-slate-200">
                        {ocrStatus?.ready ? `Ready (${ocrStatus.initMs}ms)` : 'Standby'}
                      </span>
                    </div>
                  </div>

                  <div className="flex flex-col gap-1">
                    <span className="text-[11px] font-semibold text-slate-200 inline-flex items-center gap-1">
                      <Server className="w-3 h-3 text-sky-400" />
                      Live PsyNet MMR Server (Free, Zero-Key)
                    </span>
                    <input
                      value={settings.mmrApiBase}
                      onChange={(e) => updateSettings({ mmrApiBase: e.target.value })}
                      placeholder="https://mmr.kmdw.dev"
                      className="px-2.5 py-1.5 rounded-lg bg-slate-900 border border-white/15 text-[11.5px] text-white font-mono-num"
                    />
                  </div>

                  <div className="flex flex-col gap-1">
                    <div className="flex items-center justify-between">
                      <span className="text-[11px] font-semibold text-slate-200 inline-flex items-center gap-1">
                        <KeyRound className="w-3 h-3 text-amber-300" />
                        RapidAPI Key (Optional Enrichment)
                      </span>
                      <button
                        onClick={() =>
                          onOpenExternal('https://rapidapi.com/anga-blue/api/rocket-league1')
                        }
                        className="text-[10px] text-sky-400 hover:underline"
                      >
                        RapidAPI Docs
                      </button>
                    </div>
                    <input
                      type="password"
                      value={settings.rapidApiKey}
                      onChange={(e) => updateSettings({ rapidApiKey: e.target.value })}
                      placeholder="Optional — unlocks external GP/Streak & Epic name search"
                      className="px-2.5 py-1.5 rounded-lg bg-slate-900 border border-white/15 text-[11.5px] text-white placeholder:text-slate-400"
                    />
                    <span className="text-[10px] text-slate-400 leading-snug">
                      Live MMR &amp; ranks already work free without any key.
                    </span>
                  </div>

                  {/* Customizable Hotkeys Card */}
                  <div className="p-2.5 rounded-xl bg-white/[0.03] border border-white/10 flex flex-col gap-1.5 text-[11px]">
                    <div className="flex items-center justify-between">
                      <span className="font-semibold text-slate-200">Hotkeys</span>
                      {(hotkeys.toggleDeck !== 'F10' ||
                        hotkeys.toggleLock !== 'F8' ||
                        hotkeys.realign !== 'F9') && (
                        <button
                          type="button"
                          onClick={() => {
                            setHotkeyError(null);
                            updateSettings({
                              hotkeys: { toggleDeck: 'F10', toggleLock: 'F8', realign: 'F9' },
                            });
                          }}
                          className="text-[9.5px] text-sky-400 hover:underline"
                        >
                          Reset Defaults
                        </button>
                      )}
                    </div>
                    {(
                      [
                        { field: 'toggleDeck', label: 'Toggle Full Panel' },
                        { field: 'toggleLock', label: 'Click-Through Lock' },
                        { field: 'realign', label: 'Realign HUD / Scan' },
                      ] as const
                    ).map(({ field, label }) => {
                      const active = recordingHotkey === field;
                      return (
                        <div key={field} className="flex items-center justify-between gap-2">
                          <span className="text-slate-300">{label}</span>
                          <button
                            type="button"
                            onClick={() => startHotkeyCapture(field)}
                            className={`px-2 py-0.5 min-w-[74px] rounded border font-mono-num text-[10.5px] font-bold transition ${
                              active
                                ? 'border-amber-400 bg-amber-500/20 text-amber-200 animate-pulse'
                                : 'border-white/15 bg-black/40 text-sky-200 hover:border-sky-400/50'
                            }`}
                          >
                            {active ? 'Press key...' : hotkeys[field]}
                          </button>
                        </div>
                      );
                    })}
                    {hotkeyError && (
                      <div className="text-[9.5px] text-amber-300 leading-tight pt-0.5">
                        {hotkeyError}
                      </div>
                    )}
                  </div>

                  {/* Auto-Updater Card */}
                  <div className="p-2.5 rounded-xl bg-white/[0.03] border border-white/10 flex items-center justify-between gap-2">
                    <div className="min-w-0">
                      <div className="flex items-center gap-1.5 text-[11px] font-semibold text-slate-200">
                        <span>Auto-Update</span>
                        <span className="font-mono-num text-[10px] px-1.5 py-px rounded bg-white/10 text-slate-300">
                          v{appVersion}
                        </span>
                      </div>
                      <div className="text-[10px] text-slate-400 truncate mt-0.5">
                        {updaterStatus.state === 'checking' && 'Checking for updates...'}
                        {updaterStatus.state === 'available' &&
                          `Update v${updaterStatus.version} found...`}
                        {updaterStatus.state === 'downloading' &&
                          `Downloading v${updaterStatus.version} (${updaterStatus.progress ?? 0}%)`}
                        {updaterStatus.state === 'downloaded' &&
                          `Ready to install v${updaterStatus.version}`}
                        {updaterStatus.state === 'up-to-date' && 'Up to date'}
                        {updaterStatus.state === 'dev' && 'Dev build (checks run in release)'}
                        {updaterStatus.state === 'error' &&
                          (updaterStatus.message || 'Update check failed')}
                        {updaterStatus.state === 'idle' &&
                          'Checks automatically on startup & every 4h'}
                      </div>
                    </div>
                    {updaterStatus.state === 'downloaded' ? (
                      <button
                        onClick={onInstallUpdate}
                        className="px-2.5 py-1.5 rounded-lg border border-emerald-400/50 bg-emerald-500/20 hover:bg-emerald-500/30 text-[10.5px] font-semibold text-emerald-200 inline-flex items-center gap-1 shrink-0 transition"
                      >
                        <Download className="w-3 h-3" />
                        Install &amp; Restart
                      </button>
                    ) : (
                      <button
                        onClick={onCheckUpdates}
                        disabled={
                          updaterStatus.state === 'checking' ||
                          updaterStatus.state === 'downloading'
                        }
                        className="px-2.5 py-1.5 rounded-lg border border-white/15 bg-white/5 hover:bg-white/10 disabled:opacity-50 text-[10.5px] font-semibold text-slate-200 inline-flex items-center gap-1 shrink-0 transition"
                      >
                        <RefreshCw
                          className={`w-3 h-3 ${
                            updaterStatus.state === 'checking' ? 'animate-spin' : ''
                          }`}
                        />
                        Check
                      </button>
                    )}
                  </div>

                  <div className="grid grid-cols-2 gap-2 pt-1">
                    <button
                      onClick={onClearCache}
                      className="py-2 rounded-lg border border-white/15 bg-white/5 hover:bg-white/10 text-[11px] font-semibold text-slate-200 inline-flex items-center justify-center gap-1.5 transition"
                    >
                      <Trash2 className="w-3.5 h-3.5" />
                      Clear Cache
                    </button>
                    <button
                      onClick={onResetSession}
                      className="py-2 rounded-lg border border-rose-400/35 bg-rose-500/12 hover:bg-rose-500/25 text-[11px] font-semibold text-rose-200 inline-flex items-center justify-center gap-1.5 transition"
                    >
                      <RotateCcw className="w-3.5 h-3.5" />
                      Reset Session
                    </button>
                  </div>
                </div>
              </div>
            )}
          </motion.div>
        </AnimatePresence>

        {/* Footer Status Bar */}
        <footer className="shrink-0 px-4 py-2 border-t border-white/10 bg-[#05080f] flex items-center justify-between text-[10.5px] text-slate-400">
          <span className="truncate">{snapshot.statusNote}</span>
          <span className="font-mono-num shrink-0 ml-3">
            {hotkeys.toggleDeck} Toggle · {hotkeys.toggleLock} Lock · {hotkeys.realign} Realign · Esc Close
          </span>
        </footer>
    </div>
  );
}
