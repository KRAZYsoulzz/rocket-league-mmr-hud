import { Flame, Maximize2 } from 'lucide-react';
import { buildWingSurfaceStyle, platformBadge } from '../lib/colors';
import {
  averageTeamMmr,
  formatShortTier,
  getRatingForPlaylist,
  playlistShort,
  winRatePercent,
} from '../lib/playlists';
import type {
  AppSettings,
  PlayerLiveEntry,
  PlaylistKey,
  ScoreboardSnapshot,
  SessionState,
  SystemTelemetryStatus,
} from '../lib/types';

interface HudWingsProps {
  inDesktop: boolean;
  settings: AppSettings;
  snapshot: ScoreboardSnapshot;
  session: SessionState;
  telemetry: SystemTelemetryStatus | null;
  activePlaylist: PlaylistKey;
  scanning: boolean;
  clickThrough: boolean;
  onOpenDeck: (tab?: 'playlists' | 'record' | 'lookup' | 'settings') => void;
}

export function HudWings({
  inDesktop,
  settings,
  snapshot,
  session,
  telemetry,
  activePlaylist,
  scanning,
  clickThrough,
  onOpenDeck,
}: HudWingsProps) {
  const leftPlayers = snapshot.players.filter((p) => p.team === 'blue');
  const rightPlayers = snapshot.players.filter((p) => p.team === 'orange');
  const hasLobby = leftPlayers.length > 0 || rightPlayers.length > 0;

  const leftStyle = buildWingSurfaceStyle(snapshot.leftTeam?.primaryColor, 'left');
  const rightStyle = buildWingSurfaceStyle(snapshot.rightTeam?.primaryColor, 'right');

  const leftAvg = averageTeamMmr(snapshot.players, 'blue', activePlaylist);
  const rightAvg = averageTeamMmr(snapshot.players, 'orange', activePlaylist);

  const activeRecord = session.records[activePlaylist] ?? { wins: 0, losses: 0, streak: 0 };
  const activeWinPct = winRatePercent(activeRecord.wins, activeRecord.losses);

  const renderRow = (p: PlayerLiveEntry, align: 'left' | 'right', accentTextColor: string) => {
    const ratingObj = getRatingForPlaylist(p.mmr?.playlists, activePlaylist);
    const loading = p.mmr == null;
    const plat = platformBadge(p.platform ?? p.mmr?.platform);
    const ratingText = ratingObj ? String(ratingObj.rating) : loading ? '...' : '\u2014';
    const peakTag = ratingObj?.peakSource === 'tracker' ? 'PK' : 'HI';
    const rankChip =
      settings.showDivision && ratingObj && ratingObj.tierName !== 'Unranked'
        ? formatShortTier(ratingObj.tierName, ratingObj.divisionName, true)
        : null;

    const nameEl = (
      <span className="truncate max-w-[116px] text-[11px] font-semibold text-slate-100 whitespace-nowrap drop-shadow-sm">
        {p.lookupName}
      </span>
    );
    const platEl = plat ? (
      <span
        title={plat.label}
        className={`px-1 py-[1px] rounded text-[8px] font-bold tracking-wider border leading-none shrink-0 ${plat.cls}`}
      >
        {plat.code}
      </span>
    ) : null;
    const peakEl =
      settings.showPeak && ratingObj?.peakRating != null ? (
        <span className="font-mono-num text-[9.5px] text-slate-300/85 whitespace-nowrap shrink-0">
          {peakTag} {ratingObj.peakRating}
        </span>
      ) : null;
    const rankEl = rankChip ? (
      <span className="font-mono-num text-[9px] text-slate-300/90 px-1 py-[1px] rounded bg-white/[0.07] whitespace-nowrap shrink-0">
        {rankChip}
      </span>
    ) : null;
    const mmrEl = (
      <span
        className={`font-mono-num text-[13px] font-bold min-w-[36px] whitespace-nowrap shrink-0 ${
          loading ? 'animate-pulse text-slate-400' : ''
        }`}
        style={loading ? undefined : { color: accentTextColor }}
      >
        {ratingText}
      </span>
    );

    return (
      <div
        key={`${align}-${p.primaryId ?? p.lookupName}`}
        className={`flex items-center gap-1.5 leading-tight ${
          align === 'left' ? 'justify-end text-right' : 'justify-start text-left'
        }`}
      >
        {align === 'left' ? (
          <>
            {platEl}
            {nameEl}
            {rankEl}
            {peakEl}
            {mmrEl}
          </>
        ) : (
          <>
            {mmrEl}
            {peakEl}
            {rankEl}
            {nameEl}
            {platEl}
          </>
        )}
      </div>
    );
  };

  const statsConnected = telemetry?.statsApi?.connected ?? false;

  return (
    <div
      className={`relative w-screen h-screen overflow-hidden ${
        !inDesktop ? 'rl-preview-backdrop' : 'bg-transparent'
      }`}
      style={{ opacity: settings.opacity }}
    >
      {/* Center-flanking Rocket League Team MMR Wings (calibrated strictly outside [score | 5:00 | score]) */}
      {hasLobby && (
        <div
          className="absolute top-[5px] left-1/2 -translate-x-1/2 flex items-start pointer-events-none"
          style={{ gap: 'clamp(268px, 16.8vw, 442px)' }}
        >
          {/* LEFT WING: My Team */}
          <div
            className="rl-wing-left pl-3.5 pr-4 py-1.5 min-w-[248px] max-w-[335px]"
            style={leftStyle.container}
          >
            <div className="flex items-center justify-end gap-2 mb-0.5">
              {leftAvg != null && (
                <span className="font-mono-num text-[9px] text-slate-300/80">AVG {leftAvg}</span>
              )}
              <span
                className="font-display text-[9.5px] font-bold uppercase tracking-[0.14em]"
                style={{ color: leftStyle.textColor }}
              >
                {playlistShort(activePlaylist)} MMR
              </span>
              {scanning && (
                <span
                  className="w-1.5 h-1.5 rounded-full animate-ping"
                  style={{ backgroundColor: leftStyle.railColor }}
                />
              )}
            </div>
            <div className="flex flex-col gap-[3px]">
              {leftPlayers.map((p) => renderRow(p, 'left', leftStyle.textColor))}
            </div>
          </div>

          {/* RIGHT WING: Opposing Team */}
          <div
            className="rl-wing-right pl-4 pr-3.5 py-1.5 min-w-[248px] max-w-[335px]"
            style={rightStyle.container}
          >
            <div className="flex items-center justify-start gap-2 mb-0.5">
              <span
                className="font-display text-[9.5px] font-bold uppercase tracking-[0.14em]"
                style={{ color: rightStyle.textColor }}
              >
                {playlistShort(activePlaylist)} MMR
              </span>
              {rightAvg != null && (
                <span className="font-mono-num text-[9px] text-slate-300/80">AVG {rightAvg}</span>
              )}
            </div>
            <div className="flex flex-col gap-[3px]">
              {rightPlayers.map((p) => renderRow(p, 'right', rightStyle.textColor))}
            </div>
          </div>
        </div>
      )}

      {/* TOP-RIGHT SESSION RECORD CARD */}
      <div
        className={`absolute top-[7px] right-3 flex items-center gap-1.5 ${
          clickThrough && inDesktop ? 'pointer-events-none' : 'pointer-events-auto'
        }`}
      >
        <button
          onClick={() => onOpenDeck('record')}
          title="Open Full Breakdown & Session Record (F10)"
          className="rl-record-card border-r-[3px] border-amber-400 px-3.5 py-1.5 text-right hover:brightness-110 transition"
        >
          <div className="flex items-center justify-end gap-1.5">
            <span
              className={`w-1.5 h-1.5 rounded-full ${
                statsConnected ? 'bg-emerald-400' : 'bg-sky-400/80'
              }`}
              title={statsConnected ? 'Rocket League Stats API Connected' : 'Visual Fallback Standby'}
            />
            <span className="font-display text-[9.5px] font-bold uppercase tracking-[0.14em] text-slate-200">
              {playlistShort(activePlaylist)} SESSION
            </span>
            {activeRecord.streak >= 2 && (
              <span className="inline-flex items-center gap-0.5 text-[10px] font-mono-num text-amber-300 font-bold">
                <Flame className="w-2.5 h-2.5" />W{activeRecord.streak}
              </span>
            )}
            {activeRecord.streak <= -2 && (
              <span className="text-[10px] font-mono-num text-rose-300 font-bold">
                L{Math.abs(activeRecord.streak)}
              </span>
            )}
          </div>
          <div className="flex items-baseline justify-end gap-2 mt-0.5">
            <span className="font-mono-num text-[15px] font-bold leading-none">
              <span className="text-emerald-300">{activeRecord.wins}W</span>
              <span className="text-slate-500 mx-1">-</span>
              <span className="text-rose-300">{activeRecord.losses}L</span>
            </span>
            {activeWinPct != null && (
              <span className="font-mono-num text-[10.5px] text-slate-300 font-semibold">
                {activeWinPct}%
              </span>
            )}
          </div>
        </button>

        {(!inDesktop || !clickThrough) && (
          <button
            onClick={() => onOpenDeck('playlists')}
            title="Open Full Breakdown (F10)"
            className="p-1.5 rounded-md bg-black/75 border border-white/15 text-slate-200 hover:bg-sky-500/25 hover:border-sky-400/50 transition"
          >
            <Maximize2 className="w-3.5 h-3.5" />
          </button>
        )}
      </div>

      {/* Browser-only preview hint */}
      {!inDesktop && (
        <div className="absolute bottom-3 left-1/2 -translate-x-1/2 px-3 py-1 rounded-full bg-black/75 border border-white/15 text-[11px] text-slate-200 backdrop-blur-sm">
          Press <span className="font-mono-num font-bold text-sky-300">F10</span> to toggle Full
          Breakdown Deck
        </div>
      )}
    </div>
  );
}
