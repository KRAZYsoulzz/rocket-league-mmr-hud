import { Flame, Maximize2 } from 'lucide-react';
import { buildWingSurfaceStyle, platformBadge } from '../lib/colors';
import {
  formatMmrDelta,
  getRatingForPlaylist,
  playlistShort,
  sessionOverallStreak,
  tierColorClass,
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

interface HudWingsProps {
  inDesktop: boolean;
  settings: AppSettings;
  snapshot: ScoreboardSnapshot;
  boostByPid: Record<string, PlayerBoostState>;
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
  boostByPid,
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
  const isSolo = Math.max(leftPlayers.length, rightPlayers.length) <= 1;

  const leftStyle = buildWingSurfaceStyle(snapshot.leftTeam?.primaryColor, 'left');
  const rightStyle = buildWingSurfaceStyle(snapshot.rightTeam?.primaryColor, 'right');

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
    ? `${playlistShort(displayPlaylist)} SESSION`
    : 'SESSION TOTAL';
  const showModeRecord = displayPlaylist != null;
  const activeWinPct = winRatePercent(displayRecord.wins, displayRecord.losses);

  const renderRow = (p: PlayerLiveEntry, align: 'left' | 'right', accentTextColor: string) => {
    const ratingObj = getRatingForPlaylist(p.mmr?.playlists, activePlaylist);
    const loading = p.mmr == null;
    const plat = platformBadge(p.platform ?? p.mmr?.platform);
    const ratingText = ratingObj ? String(ratingObj.rating) : loading ? '...' : '\u2014';

    const nameEl = (
      <span
        className={`truncate font-semibold text-slate-100 whitespace-nowrap drop-shadow-sm ${
          isSolo ? 'max-w-[156px] text-[14px]' : 'max-w-[124px] text-[11px]'
        }`}
      >
        {p.lookupName}
      </span>
    );
    const platEl = plat ? (
      <span
        title={plat.label}
        className={`rounded font-bold tracking-wider border leading-none shrink-0 ${
          isSolo ? 'px-1.5 py-[2px] text-[9.5px]' : 'px-1 py-[1px] text-[8px]'
        } ${plat.cls}`}
      >
        {plat.code}
      </span>
    ) : null;
    const rankEl =
      settings.showDivision && ratingObj ? (
        <span
          className={`font-semibold rounded border whitespace-nowrap shrink-0 leading-tight ${
            isSolo ? 'text-[11px] px-2 py-0.5' : 'text-[9.5px] px-1.5 py-px'
          } ${tierColorClass(ratingObj.tierName)}`}
        >
          {ratingObj.tierName}
          {ratingObj.divisionName ? ` \u00b7 ${ratingObj.divisionName.replace('Division ', 'Div ')}` : ''}
        </span>
      ) : null;
    const mmrEl = (
      <span
        className={`font-mono-num font-bold whitespace-nowrap shrink-0 ${
          isSolo ? 'text-[17px] min-w-[44px]' : 'text-[13px] min-w-[36px]'
        } ${loading ? 'animate-pulse text-slate-400' : ''}`}
        style={loading ? undefined : { color: accentTextColor }}
      >
        {ratingText}
      </span>
    );

    const boostState =
      settings.showBoost && p.primaryId ? boostByPid[p.primaryId.toLowerCase()] : undefined;
    const boostPct = boostState ? Math.max(0, Math.min(100, boostState.boost)) : 0;
    const boostColor = boostState?.demolished
      ? 'text-rose-400'
      : boostPct <= 15
        ? 'text-rose-300'
        : boostState?.boosting || boostPct >= 85
          ? 'text-amber-200'
          : 'text-amber-300/95';
    const boostBarGrad = boostState?.demolished
      ? 'bg-rose-500/50'
      : boostPct <= 15
        ? 'bg-gradient-to-r from-rose-500 to-amber-500'
        : boostState?.boosting
          ? 'bg-gradient-to-r from-orange-500 via-amber-300 to-yellow-100 shadow-[0_0_8px_rgba(251,191,36,0.75)]'
          : 'bg-gradient-to-r from-orange-500 via-amber-400 to-yellow-200';
    const boostNumEl = boostState ? (
      <span
        className={`font-mono-num font-bold whitespace-nowrap shrink-0 tabular-nums ${
          isSolo ? 'text-[11.5px] min-w-[26px]' : 'text-[9.5px] min-w-[22px]'
        } ${boostColor}`}
        title={`Live boost: ${boostState.demolished ? 'Demolished' : `${boostPct}`}`}
      >
        {boostState.demolished ? 'KO' : boostPct}
      </span>
    ) : null;

    return (
      <div
        key={`${align}-${p.primaryId ?? p.lookupName}`}
        className={`flex flex-col ${isSolo ? 'gap-[4px]' : 'gap-[2px]'}`}
      >
        <div
          className={`flex items-center leading-tight ${isSolo ? 'gap-2' : 'gap-1.5'} ${
            align === 'left' ? 'justify-end text-right' : 'justify-start text-left'
          }`}
        >
          {align === 'left' ? (
            <>
              {boostNumEl}
              {platEl}
              {nameEl}
              {rankEl}
              {mmrEl}
            </>
          ) : (
            <>
              {mmrEl}
              {rankEl}
              {nameEl}
              {platEl}
              {boostNumEl}
            </>
          )}
        </div>
        {boostState && (
          <div
            className={`w-full rounded-full bg-white/12 overflow-hidden flex ${
              isSolo ? 'h-[4px]' : 'h-[3px]'
            } ${align === 'left' ? 'justify-end' : 'justify-start'}`}
          >
            <div
              className={`h-full rounded-full transition-[width] duration-75 ease-linear ${boostBarGrad}`}
              style={{ width: `${boostState.demolished ? 0 : boostPct}%` }}
            />
          </div>
        )}
      </div>
    );
  };

  const statsConnected = telemetry?.statsApi?.connected ?? false;
  const hudScale = Math.min(1.3, Math.max(0.5, settings.hudScale ?? 1.0));
  const hudOffsetX = Math.min(120, Math.max(-120, settings.hudOffsetX ?? 0));
  const hudOffsetY = Math.min(80, Math.max(-40, settings.hudOffsetY ?? 0));
  // Pixel-verified against real Rocket League frames (75%–100% Interface Scale on 16:9):
  // - Top-inner corner sits at 10.10vw * hudScale; skewX(±6.5deg) shifts bottom-inner inward to ~9.60vw * hudScale (2–3px parallel outside score box)
  // - Top-outer corner sits at 0.36vw * hudScale from top edge
  // - Full score-box outer height is 4.40vw (unscaled; scaled by transform: scale(hudScale))
  const halfGapVw = +(10.10 * hudScale).toFixed(2);
  const topOffsetVw = +(0.36 * hudScale).toFixed(2);

  return (
    <div
      className={`relative w-screen h-screen overflow-hidden ${
        !inDesktop ? 'rl-preview-backdrop' : 'bg-transparent'
      }`}
      style={{ opacity: settings.opacity }}
    >
      {/* Center-flanking Rocket League Team MMR Wings (soft rounded 6.5° slanted shells matching RL's score boxes) */}
      {hasLobby && (
        <>
          {/* LEFT WING: My Team */}
          <div
            className="rl-wing-left absolute pointer-events-none flex flex-col justify-center pl-4 pr-4 py-1.5 min-w-[260px] max-w-[460px]"
            style={{
              ...leftStyle.container,
              top: `calc(${topOffsetVw}vw + ${hudOffsetY}px)`,
              minHeight: '4.40vw',
              right: `calc(50% + ${halfGapVw}vw + ${hudOffsetX}px)`,
              transform: `scale(${hudScale}) skewX(6.5deg)`,
              transformOrigin: 'top right',
            }}
          >
            <div style={{ transform: 'skewX(-6.5deg)' }}>
              <div className={`flex items-center justify-end gap-2 ${isSolo ? 'mb-1' : 'mb-0.5'}`}>
                <span
                  className={`font-display font-bold uppercase tracking-[0.14em] ${
                    isSolo ? 'text-[10.5px]' : 'text-[9.5px]'
                  }`}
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
          </div>

          {/* RIGHT WING: Opposing Team */}
          <div
            className="rl-wing-right absolute pointer-events-none flex flex-col justify-center pl-4 pr-4 py-1.5 min-w-[260px] max-w-[460px]"
            style={{
              ...rightStyle.container,
              top: `calc(${topOffsetVw}vw + ${hudOffsetY}px)`,
              minHeight: '4.40vw',
              left: `calc(50% + ${halfGapVw}vw + ${hudOffsetX}px)`,
              transform: `scale(${hudScale}) skewX(-6.5deg)`,
              transformOrigin: 'top left',
            }}
          >
            <div style={{ transform: 'skewX(6.5deg)' }}>
              <div className={`flex items-center justify-start gap-2 ${isSolo ? 'mb-1' : 'mb-0.5'}`}>
                <span
                  className={`font-display font-bold uppercase tracking-[0.14em] ${
                    isSolo ? 'text-[10.5px]' : 'text-[9.5px]'
                  }`}
                  style={{ color: rightStyle.textColor }}
                >
                  {playlistShort(activePlaylist)} MMR
                </span>
              </div>
              <div className="flex flex-col gap-[3px]">
                {rightPlayers.map((p) => renderRow(p, 'right', rightStyle.textColor))}
              </div>
            </div>
          </div>
        </>
      )}

      {/* TOP-RIGHT SESSION RECORD CARD */}
      <div
        className={`absolute right-3 flex items-center gap-1.5 ${
          clickThrough && inDesktop ? 'pointer-events-none' : 'pointer-events-auto'
        }`}
        style={{
          top: `${Math.max(4, Math.round(7 * hudScale))}px`,
          transform: `scale(${hudScale})`,
          transformOrigin: 'top right',
        }}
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
              {displayRecordLabel}
            </span>
            {displayRecord.streak > 0 && (
              <span
                className="inline-flex items-center gap-0.5 px-1.5 py-px rounded text-[9.5px] font-mono-num font-bold bg-emerald-500/20 border border-emerald-400/40 text-emerald-200 leading-none"
                title={`Current win streak: ${displayRecord.streak}`}
              >
                <Flame className="w-2.5 h-2.5 text-amber-300" />
                W{displayRecord.streak}
              </span>
            )}
            {displayRecord.streak < 0 && (
              <span
                className="inline-flex items-center gap-0.5 px-1.5 py-px rounded text-[9.5px] font-mono-num font-bold bg-rose-500/20 border border-rose-400/40 text-rose-200 leading-none"
                title={`Current loss streak: ${Math.abs(displayRecord.streak)}`}
              >
                L{Math.abs(displayRecord.streak)}
              </span>
            )}
          </div>
          <div className="flex items-baseline justify-end gap-2 mt-0.5">
            <span className="font-mono-num text-[15px] font-bold leading-none">
              <span className="text-emerald-300">{displayRecord.wins}W</span>
              <span className="text-slate-500 mx-1">-</span>
              <span className="text-rose-300">{displayRecord.losses}L</span>
            </span>
            {activeWinPct != null && (
              <span className="font-mono-num text-[10.5px] text-slate-300 font-semibold">
                {activeWinPct}%
              </span>
            )}
            {(displayRecord.mmrDelta ?? 0) !== 0 && (
              <span
                className={`font-mono-num text-[10.5px] font-bold leading-none ${
                  (displayRecord.mmrDelta ?? 0) > 0 ? 'text-emerald-300' : 'text-rose-300'
                }`}
                title={showModeRecord ? 'Session MMR change for active mode' : 'Total session MMR change'}
              >
                {formatMmrDelta(displayRecord.mmrDelta ?? 0)}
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
