import {
  Flame,
  Layers,
  Minus,
  Radio,
  Settings,
  Trophy,
  UserCheck,
  X,
} from 'lucide-react';
import { buildClubPalette, platformBadge } from '../lib/colors';
import {
  formatArenaName,
  formatMmrDelta,
  getRatingForPlaylist,
  playlistLabel,
  playlistShort,
  sessionOverallStreak,
  totalSessionMmrDelta,
  totalSessionTotals,
  winRatePercent,
} from '../lib/playlists';
import type {
  AppSettings,
  PlayerBoostState,
  PlayerLiveEntry,
  PlaylistKey,
  ScoreboardSnapshot,
  SessionState,
  SystemTelemetryStatus,
} from '../lib/types';
import { RankEmblem } from './RankEmblem';

interface DashboardViewProps {
  settings: AppSettings;
  updateSettings: (patch: Partial<AppSettings>) => void;
  snapshot: ScoreboardSnapshot;
  boostByPid: Record<string, PlayerBoostState>;
  session: SessionState;
  telemetry: SystemTelemetryStatus | null;
  activePlaylist: PlaylistKey;
  onOpenDeck: (tab?: 'playlists' | 'record' | 'lookup' | 'settings') => void;
  onMinimize: () => void;
  onClose: () => void;
}

const COMP_OPTIONS: Array<{ key: PlaylistKey; label: string }> = [
  { key: 'ranked_1v1', label: '1v1' },
  { key: 'ranked_2v2', label: '2v2' },
  { key: 'ranked_3v3', label: '3v3' },
];

export function DashboardView({
  settings,
  updateSettings,
  snapshot,
  boostByPid,
  session,
  telemetry,
  activePlaylist,
  onOpenDeck,
  onMinimize,
  onClose,
}: DashboardViewProps) {
  const leftPlayers = snapshot.players.filter((p) => p.team === 'blue');
  const rightPlayers = snapshot.players.filter((p) => p.team === 'orange');
  const hasLobby = leftPlayers.length > 0 || rightPlayers.length > 0;

  const leftPal = buildClubPalette(snapshot.leftTeam?.primaryColor, '#29C5FF');
  const rightPal = buildClubPalette(snapshot.rightTeam?.primaryColor, '#FF7A1A');

  const statsConnected = telemetry?.statsApi?.connected ?? false;
  const localName = telemetry?.localPlayerName;

  // Match top-right badge behavior: hold last played mode when sitting on menu
  const lastPlayedPlaylist: PlaylistKey | null = (() => {
    const recent = session.recentMatches?.[0]?.playlist;
    if (recent && recent !== 'unknown') return recent;
    for (const [k, rec] of Object.entries(session.records)) {
      if (k !== 'unknown' && (rec.wins > 0 || rec.losses > 0)) return k as PlaylistKey;
    }
    return null;
  })();
  const displayPlaylist: PlaylistKey | null =
    (hasLobby || settings.playlistOverride !== 'auto') && activePlaylist !== 'unknown'
      ? activePlaylist
      : lastPlayedPlaylist;

  const overallTotals = totalSessionTotals(session);
  const displayRecord = displayPlaylist
    ? (session.records[displayPlaylist] ?? { wins: 0, losses: 0, streak: 0, mmrDelta: 0 })
    : {
        wins: overallTotals.wins,
        losses: overallTotals.losses,
        streak: sessionOverallStreak(session),
        mmrDelta: totalSessionMmrDelta(session),
      };
  const displayRecordLabel = displayPlaylist
    ? `${playlistLabel(displayPlaylist)} Session`
    : 'Total Session';
  const activeWinPct = winRatePercent(displayRecord.wins, displayRecord.losses);

  const altEnabled = (settings.extraModeCompDisplay ?? 'off') !== 'off';
  const altPlaylists = (settings.extraModeCompPlaylists ?? ['ranked_2v2']).filter(
    (k): k is PlaylistKey => k === 'ranked_1v1' || k === 'ranked_2v2' || k === 'ranked_3v3',
  );
  const showAltRanks = altEnabled && altPlaylists.length > 0;

  const isSpecialMode = !['ranked_1v1', 'ranked_2v2', 'ranked_3v3', 'unknown'].includes(
    activePlaylist,
  );
  const useReplace =
    isSpecialMode && settings.extraModeCompDisplay === 'replace' && altPlaylists.length > 0;
  const primaryDisplayPlaylist = useReplace ? altPlaylists[0] : activePlaylist;
  const extraColumns = useReplace
    ? altPlaylists.slice(1)
    : showAltRanks
      ? altPlaylists.filter((k) => k !== primaryDisplayPlaylist)
      : [];

  const recentMatches = (session.recentMatches ?? []).slice(0, 6);

  const renderTeamCard = (
    title: string,
    score: number | null | undefined,
    players: PlayerLiveEntry[],
    pal: ReturnType<typeof buildClubPalette>,
  ) => (
    <div
      className="rounded-2xl border flex flex-col overflow-hidden"
      style={{
        borderColor: pal.border,
        background: `linear-gradient(180deg, ${pal.tintSoft} 0%, rgba(8, 12, 21, 0.92) 48%)`,
        boxShadow: '0 10px 28px rgba(0, 0, 0, 0.45)',
      }}
    >
      <div
        className="px-4 py-2.5 border-b border-white/10 flex items-center justify-between"
        style={{ borderTop: `3px solid ${pal.rail}` }}
      >
        <span
          className="font-display text-[13px] font-bold uppercase tracking-[0.12em] truncate"
          style={{ color: pal.text }}
        >
          {title}
        </span>
        {score != null && (
          <span className="font-mono-num text-[22px] font-extrabold text-white leading-none tabular-nums">
            {score}
          </span>
        )}
      </div>

      <div className="p-2.5 flex flex-col gap-1.5">
        {players.length === 0 ? (
          <div className="py-4 text-center text-[12px] text-slate-500">Waiting for players...</div>
        ) : (
          players.map((p) => {
            const r = getRatingForPlaylist(p.mmr?.playlists, primaryDisplayPlaylist);
            const plat = platformBadge(p.platform ?? p.mmr?.platform);
            const boostState =
              settings.showBoost && p.primaryId ? boostByPid[p.primaryId.toLowerCase()] : undefined;
            const boostPct = boostState ? Math.max(0, Math.min(100, boostState.boost)) : 0;

            return (
              <div
                key={p.primaryId ?? p.lookupName}
                className="rounded-xl border border-white/10 bg-black/35 px-2.5 py-2 flex flex-col gap-1"
              >
                <div className="flex items-center justify-between gap-2.5">
                  <div className="flex items-center gap-2 min-w-0">
                    <RankEmblem
                      tierName={r?.tierName}
                      size={32}
                      title={
                        r
                          ? `${r.tierName}${r.divisionName ? ` · ${r.divisionName}` : ''} (${r.rating})`
                          : 'Unranked'
                      }
                    />
                    <div className="min-w-0">
                      <div className="flex items-center gap-1.5">
                        {plat && (
                          <span
                            className={`px-1.5 py-px rounded text-[8.5px] font-bold border leading-none shrink-0 ${plat.cls}`}
                          >
                            {plat.label === 'Epic Games'
                              ? 'Epic'
                              : plat.label === 'Nintendo Switch'
                                ? 'Switch'
                                : plat.label}
                          </span>
                        )}
                        <span className="text-[14px] font-bold text-white truncate">
                          {p.lookupName}
                        </span>
                      </div>
                      <div className="text-[10.5px] text-slate-300 mt-0.5 truncate">
                        {r ? (
                          <>
                            {r.tierName}
                            {r.divisionName ? ` · ${r.divisionName}` : ''}
                            {r.peakSource === 'tracker' && r.peakRating != null
                              ? ` · Peak ${r.peakRating}`
                              : ''}
                          </>
                        ) : p.mmr == null ? (
                          'Loading live MMR...'
                        ) : (
                          'Unranked'
                        )}
                      </div>
                    </div>
                  </div>

                  <div className="flex items-center gap-2.5 shrink-0">
                    {extraColumns.length > 0 && (
                      <div className="flex items-center gap-2 pr-2.5 border-r border-white/12">
                        {extraColumns.map((plKey) => {
                          const hit = p.mmr?.playlists?.find((pl) => pl.key === plKey);
                          return (
                            <div
                              key={plKey}
                              className="flex items-center gap-1.5 rounded-lg border border-white/10 bg-white/[0.04] px-2 py-1"
                              title={
                                hit
                                  ? `${playlistLabel(plKey)}: ${hit.tierName}${hit.divisionName ? ` · ${hit.divisionName}` : ''} (${hit.rating})`
                                  : `${playlistLabel(plKey)}: Unranked`
                              }
                            >
                              {hit && <RankEmblem tierName={hit.tierName} size={20} />}
                              <div className="flex flex-col leading-none">
                                <span
                                  className="font-display text-[8.5px] font-bold uppercase tracking-wider"
                                  style={{ color: pal.text }}
                                >
                                  {playlistShort(plKey)}
                                </span>
                                <span
                                  className={`font-mono-num text-[13px] font-bold tabular-nums mt-0.5 ${
                                    hit ? 'text-slate-100' : 'text-slate-500'
                                  }`}
                                >
                                  {hit ? hit.rating : '\u2014'}
                                </span>
                              </div>
                            </div>
                          );
                        })}
                      </div>
                    )}
                    <div className="text-right min-w-[50px]">
                      <div
                        className="font-mono-num text-[20px] font-extrabold leading-none tabular-nums"
                        style={{ color: pal.text }}
                      >
                        {r ? r.rating : p.mmr == null ? '...' : '\u2014'}
                      </div>
                      <div className="font-display text-[8.5px] uppercase tracking-wider text-slate-400 mt-0.5">
                        {playlistShort(primaryDisplayPlaylist)} MMR
                      </div>
                    </div>
                  </div>
                </div>

                {boostState && (
                  <div className="flex items-center gap-2 pt-0.5">
                    <div className="flex-1 h-[5px] rounded-full bg-white/12 overflow-hidden">
                      <div
                        className={`h-full rounded-full transition-[width] duration-75 ease-linear ${
                          boostState.demolished
                            ? 'bg-rose-500/50'
                            : boostPct <= 15
                              ? 'bg-gradient-to-r from-rose-500 to-amber-500'
                              : boostState.boosting
                                ? 'bg-gradient-to-r from-orange-500 via-amber-300 to-yellow-100'
                                : 'bg-gradient-to-r from-orange-500 via-amber-400 to-yellow-200'
                        }`}
                        style={{ width: `${boostState.demolished ? 0 : boostPct}%` }}
                      />
                    </div>
                    <span className="font-mono-num text-[11px] font-bold text-amber-200 min-w-[26px] text-right tabular-nums">
                      {boostState.demolished ? 'KO' : boostPct}
                    </span>
                  </div>
                )}
              </div>
            );
          })
        )}
      </div>
    </div>
  );

  return (
    <div className="w-screen h-screen bg-[#060910] text-slate-100 flex flex-col overflow-hidden select-none">
      {/* Header Bar */}
      <header className="hud-banner-bg drag-region shrink-0 px-4 py-2.5 border-b border-white/10 flex items-center justify-between gap-3">
        <div className="flex items-center gap-2.5 min-w-0">
          <img
            src="/art/rl-emblem.jpg"
            alt="ScoreWings"
            className="w-9 h-9 rounded-lg object-cover border border-sky-400/35 shadow-md shrink-0"
          />
          <div className="min-w-0">
            <div className="flex items-center gap-2 flex-wrap">
              <span className="font-display text-[17px] font-bold tracking-wider text-white leading-none">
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
                {statsConnected ? 'Stats API Live' : 'Standby'}
              </span>
              {localName && (
                <span className="inline-flex items-center gap-1 text-[11px] text-slate-300">
                  <UserCheck className="w-3.5 h-3.5 text-sky-300" />
                  {localName}
                </span>
              )}
            </div>
            <div className="text-[11.5px] text-slate-300 mt-0.5 truncate">
              <span className="font-semibold text-sky-300">{playlistLabel(activePlaylist)}</span>
              {snapshot.arena ? ` · ${formatArenaName(snapshot.arena)}` : ''}
            </div>
          </div>
        </div>

        <div className="no-drag flex items-center gap-1.5 shrink-0">
          <button
            onClick={() => updateSettings({ displayMode: 'overlay' })}
            title="Switch back to In-Game Overlay Wings"
            className="px-2.5 py-1.5 rounded-md border border-sky-400/40 bg-sky-500/15 text-sky-100 hover:bg-sky-500/25 text-[11px] font-semibold inline-flex items-center gap-1.5 transition"
          >
            <Layers className="w-3.5 h-3.5" />
            Overlay Mode
          </button>
          <button
            onClick={() => onOpenDeck('record')}
            title="Open Full Session Record & History"
            className="px-2.5 py-1.5 rounded-md border border-white/15 bg-white/5 text-slate-200 hover:bg-white/10 text-[11px] font-semibold inline-flex items-center gap-1.5 transition"
          >
            <Trophy className="w-3.5 h-3.5" />
            Session
          </button>
          <button
            onClick={() => onOpenDeck('settings')}
            title="Settings"
            className="p-1.5 rounded-md border border-white/15 bg-white/5 text-slate-200 hover:bg-white/10 transition"
          >
            <Settings className="w-3.5 h-3.5" />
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
            title="Close"
            className="p-1.5 rounded-md border border-white/10 bg-black/45 text-slate-300 hover:bg-rose-500/30 hover:text-rose-200 transition"
          >
            <X className="w-3.5 h-3.5" />
          </button>
        </div>
      </header>

      {/* Main Content */}
      <div className="flex-1 min-h-0 overflow-y-auto rl-scroll p-3 flex flex-col gap-3">
        {/* Session Hero + Quick Alt-Rank Controls */}
        <div className="rounded-xl border border-white/12 bg-white/[0.03] px-3.5 py-2 flex items-center justify-between gap-3 flex-wrap">
          <div className="flex items-center gap-4 flex-wrap">
            <div>
              <div className="font-display text-[10.5px] font-bold uppercase tracking-[0.14em] text-slate-400">
                {displayRecordLabel}
              </div>
              <div className="flex items-center gap-3 mt-0.5 flex-wrap">
                <span className="font-mono-num text-[26px] font-extrabold leading-none tabular-nums">
                  <span className="text-emerald-300">{displayRecord.wins}W</span>
                  <span className="text-slate-500 mx-1.5">-</span>
                  <span className="text-rose-300">{displayRecord.losses}L</span>
                </span>
                {activeWinPct != null && (
                  <span className="font-mono-num text-[14px] font-bold text-slate-300">
                    {activeWinPct}%
                  </span>
                )}
                {(displayRecord.mmrDelta ?? 0) !== 0 && (
                  <span
                    className={`px-2.5 py-0.5 rounded-full text-[13px] font-mono-num font-bold border leading-none ${
                      (displayRecord.mmrDelta ?? 0) > 0
                        ? 'bg-emerald-500/20 border-emerald-400/50 text-emerald-200'
                        : 'bg-rose-500/20 border-rose-400/50 text-rose-200'
                    }`}
                  >
                    {formatMmrDelta(displayRecord.mmrDelta ?? 0)} MMR
                  </span>
                )}
                {displayRecord.streak > 0 && (
                  <span className="inline-flex items-center gap-1 px-2.5 py-0.5 rounded-md text-[13px] font-mono-num font-extrabold bg-emerald-500/30 border border-emerald-300/70 text-emerald-100 shadow-[0_0_10px_rgba(16,185,129,0.35)] leading-none">
                    <Flame className="w-3.5 h-3.5 text-amber-300" />
                    W{displayRecord.streak}
                  </span>
                )}
                {displayRecord.streak < 0 && (
                  <span className="inline-flex items-center gap-1 px-2.5 py-0.5 rounded-md text-[13px] font-mono-num font-extrabold bg-rose-500/30 border border-rose-300/70 text-rose-100 shadow-[0_0_10px_rgba(244,63,94,0.35)] leading-none">
                    L{Math.abs(displayRecord.streak)}
                  </span>
                )}
              </div>
            </div>
          </div>

          {/* Quick Alt Rank Viewing Toggle */}
          <div className="flex items-center gap-2 flex-wrap">
            <span className="text-[11px] font-semibold text-slate-300">Alt Ranks:</span>
            <button
              type="button"
              onClick={() =>
                updateSettings({ extraModeCompDisplay: altEnabled ? 'off' : 'alongside' })
              }
              className={`px-2.5 py-1 rounded-md border text-[11px] font-semibold transition ${
                altEnabled
                  ? 'border-sky-400/50 bg-sky-500/20 text-sky-100'
                  : 'border-white/12 bg-black/35 text-slate-400 hover:text-slate-200'
              }`}
            >
              {altEnabled ? 'On' : 'Off'}
            </button>
            {altEnabled &&
              COMP_OPTIONS.map((opt) => {
                const active = altPlaylists.includes(opt.key);
                return (
                  <button
                    key={opt.key}
                    type="button"
                    onClick={() => {
                      const next = active
                        ? altPlaylists.filter((k) => k !== opt.key)
                        : [...altPlaylists, opt.key];
                      updateSettings({ extraModeCompPlaylists: next });
                    }}
                    className={`px-2 py-1 rounded-md border text-[11px] font-semibold transition ${
                      active
                        ? 'border-sky-400/50 bg-sky-500/20 text-sky-100'
                        : 'border-white/10 bg-black/30 text-slate-400 hover:text-slate-200'
                    }`}
                  >
                    {opt.label}
                  </button>
                );
              })}
          </div>
        </div>

        {/* Live Lobby Side-by-Side */}
        {hasLobby ? (
          <div className="grid grid-cols-1 lg:grid-cols-2 gap-3 items-start">
            {renderTeamCard(
              `${snapshot.leftTeam?.name || 'My Team'} (Your Team)`,
              snapshot.leftTeam?.score,
              leftPlayers,
              leftPal,
            )}
            {renderTeamCard(
              snapshot.rightTeam?.name || 'Opponents',
              snapshot.rightTeam?.score,
              rightPlayers,
              rightPal,
            )}
          </div>
        ) : (
          <div className="rounded-xl border border-white/10 bg-white/[0.02] flex flex-col items-center justify-center p-6 text-center gap-1.5">
            <div className="text-[15px] font-bold text-white">Waiting for a Rocket League Match</div>
            <p className="text-[12px] text-slate-400 max-w-md">
              Keep this window on your second monitor — players, real rank emblems, live MMR, boost
              bars, and alt comp ranks appear automatically the second a match starts.
            </p>
          </div>
        )}

        {/* Recent Matches Strip */}
        {recentMatches.length > 0 && (
          <div className="rounded-xl border border-white/10 bg-white/[0.02] p-2.5">
            <div className="flex items-center justify-between mb-1.5">
              <span className="font-display text-[10px] font-bold uppercase tracking-[0.14em] text-slate-400">
                Recent Matches
              </span>
              <button
                onClick={() => onOpenDeck('record')}
                className="text-[10.5px] text-sky-400 hover:underline font-semibold"
              >
                Full History &amp; Squad Stats
              </button>
            </div>
            <div className="grid grid-cols-[repeat(auto-fit,minmax(140px,1fr))] gap-1.5">
              {recentMatches.map((m, idx) => (
                <button
                  key={`${m.matchGuid ?? idx}-${m.endedAtSec}`}
                  onClick={() => onOpenDeck('record')}
                  className="rounded-lg border border-white/8 bg-black/35 hover:bg-white/[0.05] px-2.5 py-1.5 text-left transition flex flex-col gap-0.5"
                >
                  <div className="flex items-center justify-between gap-1">
                    <span
                      className={`text-[9.5px] font-bold uppercase ${
                        m.won ? 'text-emerald-300' : 'text-rose-300'
                      }`}
                    >
                      {m.won ? 'WIN' : 'LOSS'}
                    </span>
                    {m.mmrDelta != null && m.mmrDelta !== 0 && (
                      <span
                        className={`font-mono-num text-[10px] font-bold ${
                          m.mmrDelta > 0 ? 'text-emerald-300' : 'text-rose-300'
                        }`}
                      >
                        {formatMmrDelta(m.mmrDelta)}
                      </span>
                    )}
                  </div>
                  <div className="font-mono-num text-[13px] font-bold text-white leading-tight">
                    {m.myScore != null && m.oppScore != null
                      ? `${m.myScore} - ${m.oppScore}`
                      : playlistShort(m.playlist)}
                    {m.overtime && (
                      <span className="ml-1 text-[9px] text-amber-300 font-semibold">OT</span>
                    )}
                  </div>
                  <div className="text-[9.5px] text-slate-400 truncate">
                    {m.arena ? formatArenaName(m.arena) : playlistLabel(m.playlist)}
                  </div>
                </button>
              ))}
            </div>
          </div>
        )}
      </div>
    </div>
  );
}
