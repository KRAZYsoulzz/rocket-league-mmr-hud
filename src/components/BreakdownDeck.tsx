import { AnimatePresence, motion } from 'framer-motion';
import {
  Activity,
  CheckCircle2,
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
  X,
} from 'lucide-react';
import { buildClubPalette, platformBadge } from '../lib/colors';
import {
  ALL_PLAYLISTS,
  formatShortTier,
  getRatingForPlaylist,
  playlistLabel,
  playlistShort,
  tierColorClass,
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
  SessionState,
  SystemTelemetryStatus,
  UpdaterStatus,
} from '../lib/types';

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

  const totals = totalSessionTotals(session);
  const totalPct = winRatePercent(totals.wins, totals.losses);

  const statsConnected = telemetry?.statsApi?.connected ?? false;
  const localName = telemetry?.localPlayerName;
  const localPid = telemetry?.localPrimaryId;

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
                    className={`px-1 py-px rounded text-[8px] font-bold border leading-none shrink-0 ${plat.cls}`}
                  >
                    {plat.code}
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
              <div className="flex items-center gap-2 shrink-0">
                {r?.peakSource === 'tracker' && r?.peakRating != null && (
                  <span className="font-mono-num text-[10px] text-slate-400">
                    PK {r.peakRating}
                  </span>
                )}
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
    <div
      className={`w-screen h-screen flex items-center justify-center ${
        !inDesktop ? 'bg-[#05080f]/95 p-4' : 'bg-transparent'
      }`}
    >
      <div className="w-full h-full max-w-[780px] max-h-[620px] flex flex-col bg-[#070b12] text-slate-100 rounded-2xl border border-white/15 overflow-hidden shadow-2xl">
        {/* Header */}
        <header className="hud-banner-bg drag-region shrink-0 px-4 py-3 border-b border-white/10 flex items-center justify-between gap-3">
          <div className="flex items-center gap-2.5 min-w-0">
            <img
              src="/art/rl-emblem.jpg"
              alt="BoostRead"
              className="w-9 h-9 rounded-lg object-cover border border-sky-400/35 shadow-md shrink-0"
            />
            <div className="min-w-0">
              <div className="flex items-center gap-2 flex-wrap">
                <span className="font-display text-[16px] font-bold tracking-wider text-white leading-none">
                  BOOSTREAD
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
                {snapshot.arena ? ` · ${snapshot.arena}` : ''}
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
              title="Toggle Click-Through Lock (F8)"
              className={`px-2 py-1.5 rounded-md border text-[10.5px] font-semibold inline-flex items-center gap-1 transition ${
                clickThrough
                  ? 'border-amber-400/50 bg-amber-500/20 text-amber-200'
                  : 'border-white/10 bg-black/45 text-slate-300 hover:bg-white/10'
              }`}
            >
              {clickThrough ? <Lock className="w-3.5 h-3.5" /> : <Unlock className="w-3.5 h-3.5" />}
              F8
            </button>
            <button
              onClick={onBackToHud}
              title="Return to In-Game Score Wings (F10)"
              className="px-2.5 py-1.5 rounded-md border border-sky-400/40 bg-sky-500/15 text-sky-200 hover:bg-sky-500/25 text-[10.5px] font-semibold inline-flex items-center gap-1 transition"
            >
              <Minimize2 className="w-3.5 h-3.5" />
              HUD (F10)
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
                                  <div className="min-w-0">
                                    <div className="flex items-center gap-1.5">
                                      <span className="text-[11.5px] font-semibold text-white truncate">
                                        {pl.name}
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
                                        {pl.divisionName ? ` · ${pl.divisionName.replace('Division ', 'Div ')}` : ''}
                                      </span>
                                      {pl.matchesPlayed != null && (
                                        <span className="text-[9.5px] text-slate-400 font-mono-num">
                                          {pl.matchesPlayed} GP
                                        </span>
                                      )}
                                      {pl.winStreak != null && pl.winStreak !== 0 && (
                                        <span
                                          className={`text-[9.5px] font-mono-num font-semibold ${
                                            pl.winStreak > 0 ? 'text-emerald-300' : 'text-rose-300'
                                          }`}
                                        >
                                          {pl.winStreak > 0
                                            ? `W${pl.winStreak}`
                                            : `L${Math.abs(pl.winStreak)}`}
                                        </span>
                                      )}
                                    </div>
                                  </div>
                                  <div className="text-right shrink-0">
                                    <div className="font-mono-num text-[15px] font-bold text-white">
                                      {pl.rating}
                                    </div>
                                    {pl.peakSource === 'tracker' && pl.peakRating != null && (
                                      <div className="font-mono-num text-[9.5px] text-slate-300">
                                        PK {pl.peakRating}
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
                      Join any online match and BoostRead will automatically read every player's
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
                      <div className="font-mono-num text-[18px] font-bold">
                        <span className="text-emerald-300">{totals.wins}W</span>
                        <span className="text-slate-500 mx-1.5">-</span>
                        <span className="text-rose-300">{totals.losses}L</span>
                        {totalPct != null && (
                          <span className="text-[12px] text-slate-300 ml-2">{totalPct}%</span>
                        )}
                      </div>
                    </div>
                  </div>
                  <button
                    onClick={onResetSession}
                    className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg border border-rose-400/35 bg-rose-500/12 hover:bg-rose-500/25 text-[11px] font-semibold text-rose-200 transition"
                  >
                    <RotateCcw className="w-3.5 h-3.5" />
                    Reset Session
                  </button>
                </div>

                <div className="grid grid-cols-1 sm:grid-cols-2 gap-2">
                  {ALL_PLAYLISTS.map((pl) => {
                    const rec = session.records[pl.key] ?? { wins: 0, losses: 0, streak: 0 };
                    const pct = winRatePercent(rec.wins, rec.losses);
                    const isCurrent = pl.key === activePlaylist;
                    return (
                      <div
                        key={pl.key}
                        className={`flex items-center justify-between px-3 py-2 rounded-lg border ${
                          isCurrent
                            ? 'border-amber-400/45 bg-amber-500/10'
                            : 'border-white/10 bg-white/[0.025]'
                        }`}
                      >
                        <div>
                          <div className="flex items-center gap-1.5">
                            <span className="text-[12px] font-semibold text-white">
                              {pl.label}
                            </span>
                            {isCurrent && (
                              <span className="text-[8.5px] uppercase px-1 rounded bg-amber-400/25 text-amber-200 font-bold">
                                Active
                              </span>
                            )}
                          </div>
                          <div className="flex items-center gap-2 mt-0.5 text-[11.5px] font-mono-num">
                            <span className="text-emerald-300 font-bold">{rec.wins}W</span>
                            <span className="text-rose-300 font-bold">{rec.losses}L</span>
                            {pct != null && <span className="text-slate-300">{pct}%</span>}
                            {rec.streak >= 2 && (
                              <span className="text-amber-300 inline-flex items-center gap-0.5 font-bold">
                                <Flame className="w-3 h-3" />W{rec.streak}
                              </span>
                            )}
                            {rec.streak <= -2 && (
                              <span className="text-rose-300 font-bold">
                                L{Math.abs(rec.streak)}
                              </span>
                            )}
                          </div>
                        </div>

                        <div className="flex items-center gap-1">
                          <button
                            onClick={() => onAdjustRecord(pl.key, -1, 0)}
                            disabled={rec.wins === 0}
                            title="Subtract 1 win"
                            className="px-1.5 py-1 rounded bg-white/5 border border-white/10 text-slate-300 text-[10px] font-bold hover:bg-white/10 disabled:opacity-30 transition"
                          >
                            -W
                          </button>
                          <button
                            onClick={() => onAdjustRecord(pl.key, 1, 0)}
                            title="Add 1 win"
                            className="px-2 py-1 rounded bg-emerald-500/15 border border-emerald-400/35 text-emerald-200 text-[10px] font-bold hover:bg-emerald-500/25 transition"
                          >
                            +W
                          </button>
                          <button
                            onClick={() => onAdjustRecord(pl.key, 0, 1)}
                            title="Add 1 loss"
                            className="px-2 py-1 rounded bg-rose-500/15 border border-rose-400/35 text-rose-200 text-[10px] font-bold hover:bg-rose-500/25 transition"
                          >
                            +L
                          </button>
                          <button
                            onClick={() => onAdjustRecord(pl.key, 0, -1)}
                            disabled={rec.losses === 0}
                            title="Subtract 1 loss"
                            className="px-1.5 py-1 rounded bg-white/5 border border-white/10 text-slate-300 text-[10px] font-bold hover:bg-white/10 disabled:opacity-30 transition"
                          >
                            -L
                          </button>
                        </div>
                      </div>
                    );
                  })}
                </div>

                {session.recentMatches && session.recentMatches.length > 0 && (
                  <div className="rounded-xl border border-white/10 bg-white/[0.02] p-3">
                    <div className="text-[10.5px] font-semibold uppercase tracking-wider text-slate-400 mb-2">
                      Recent Auto-Tracked Matches
                    </div>
                    <div className="flex flex-col gap-1.5">
                      {session.recentMatches.slice(0, 8).map((m, i) => (
                        <div
                          key={`${m.matchGuid ?? i}-${m.endedAtSec}`}
                          className="flex items-center justify-between text-[11.5px] px-2.5 py-1.5 rounded-lg bg-black/30 border border-white/5"
                        >
                          <div className="flex items-center gap-2">
                            <span
                              className={`px-1.5 py-0.5 rounded text-[9.5px] font-bold uppercase ${
                                m.won
                                  ? 'bg-emerald-500/20 text-emerald-300'
                                  : 'bg-rose-500/20 text-rose-300'
                              }`}
                            >
                              {m.won ? 'WIN' : 'LOSS'}
                            </span>
                            <span className="font-semibold text-white">
                              {playlistShort(m.playlist)}
                            </span>
                            {m.arena && <span className="text-slate-400">{m.arena}</span>}
                            {m.overtime && (
                              <span className="text-[9.5px] px-1 rounded bg-amber-500/20 text-amber-200 font-semibold">
                                OT
                              </span>
                            )}
                          </div>
                          {m.myScore != null && m.oppScore != null && (
                            <span className="font-mono-num font-bold text-slate-200">
                              {m.myScore} - {m.oppScore}
                            </span>
                          )}
                        </div>
                      ))}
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
                            <div className="min-w-0">
                              <div className="text-[11.5px] font-semibold text-white truncate">
                                {pl.name}
                              </div>
                              <div className="text-[10px] text-slate-400 mt-0.5">
                                {formatShortTier(pl.tierName, pl.divisionName, true)}
                                {pl.matchesPlayed != null ? ` · ${pl.matchesPlayed} GP` : ''}
                              </div>
                            </div>
                            <div className="text-right shrink-0">
                              <div className="font-mono-num text-[14px] font-bold text-sky-300">
                                {pl.rating}
                              </div>
                              {pl.peakSource === 'tracker' && pl.peakRating != null && (
                                <div className="font-mono-num text-[9.5px] text-slate-400">
                                  PK {pl.peakRating}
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

                  <div className="flex flex-col gap-1 p-2.5 rounded-lg bg-white/[0.03] border border-white/10">
                    <div className="flex items-center justify-between text-[11px]">
                      <span className="font-semibold text-slate-200">HUD Opacity</span>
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
                      className="w-full accent-sky-400"
                    />
                  </div>

                  <div className="grid grid-cols-2 gap-2">
                    <label className="flex items-center justify-between p-2.5 rounded-lg bg-white/[0.03] border border-white/10 cursor-pointer">
                      <span className="text-[11px] font-semibold text-white">Show Peak MMR</span>
                      <input
                        type="checkbox"
                        checked={settings.showPeak}
                        onChange={(e) => updateSettings({ showPeak: e.target.checked })}
                        className="w-4 h-4 accent-sky-400"
                      />
                    </label>
                    <label className="flex items-center justify-between p-2.5 rounded-lg bg-white/[0.03] border border-white/10 cursor-pointer">
                      <span className="text-[11px] font-semibold text-white">Rank Chip</span>
                      <input
                        type="checkbox"
                        checked={settings.showDivision}
                        onChange={(e) => updateSettings({ showDivision: e.target.checked })}
                        className="w-4 h-4 accent-sky-400"
                      />
                    </label>
                  </div>

                  <label className="flex items-center justify-between p-2.5 rounded-lg bg-white/[0.03] border border-white/10 cursor-pointer">
                    <div>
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
                      className="w-4 h-4 accent-sky-400"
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
                      placeholder="Optional — unlocks external Peak/GP/Streak & Epic name search"
                      className="px-2.5 py-1.5 rounded-lg bg-slate-900 border border-white/15 text-[11.5px] text-white placeholder:text-slate-400"
                    />
                    <span className="text-[10px] text-slate-400 leading-snug">
                      Live MMR &amp; ranks already work free without any key.
                    </span>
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
            F10 Toggle · F8 Lock · F9 Scan · Esc Close
          </span>
        </footer>
      </div>
    </div>
  );
}
