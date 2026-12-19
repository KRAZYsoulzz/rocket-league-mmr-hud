import { useEffect, useMemo, useState } from 'react';
import { motion, AnimatePresence } from 'framer-motion';
import {
  Activity,
  Flame,
  KeyRound,
  Lock,
  Maximize2,
  Minimize2,
  Minus,
  RefreshCw,
  RotateCcw,
  Search,
  Settings,
  Trash2,
  Trophy,
  Unlock,
  X,
} from 'lucide-react';
import {
  ALL_PLAYLISTS,
  DEMO_SESSION,
  DEMO_SNAPSHOT,
  formatShortTier,
  getRatingForPlaylist,
  playlistLabel,
  playlistShort,
  tierColorClass,
  winRatePercent,
} from './lib/playlists';
import { bridge, isTauri, listenSafe } from './lib/tauriBridge';
import type {
  AppSettings,
  MonitorInfo,
  OcrStatus,
  PlayerLiveEntry,
  PlayerMmrRecord,
  PlaylistKey,
  ScoreboardSnapshot,
  SessionState,
} from './lib/types';

const DEFAULT_SETTINGS: AppSettings = {
  autoScan: true,
  monitorIndex: 0,
  trnApiKey: '',
  opacity: 0.96,
  showPeak: true,
  showDivision: true,
  playlistOverride: 'auto',
};

type DeckTab = 'playlists' | 'record' | 'lookup' | 'settings';

const EMPTY_SNAPSHOT: ScoreboardSnapshot = {
  playlist: 'unknown',
  playlistLabel: 'Waiting for Match',
  playlistSource: 'none',
  headerText: '',
  lobbySignature: '',
  scannedAtMs: 0,
  players: [],
  statusNote: 'Waiting for match-start panel or Tab scoreboard...',
};

export default function App() {
  const inDesktop = isTauri();
  const [settings, setSettings] = useState<AppSettings>(DEFAULT_SETTINGS);
  const [mode, setMode] = useState<'hud' | 'deck'>('hud');
  const [deckTab, setDeckTab] = useState<DeckTab>('playlists');
  const [clickThrough, setClickThrough] = useState(inDesktop);
  const [scanning, setScanning] = useState(false);
  const [monitors, setMonitors] = useState<MonitorInfo[]>([]);
  const [ocrStatus, setOcrStatus] = useState<OcrStatus | null>(null);
  const [snapshot, setSnapshot] = useState<ScoreboardSnapshot>(
    inDesktop ? EMPTY_SNAPSHOT : DEMO_SNAPSHOT,
  );
  const [session, setSession] = useState<SessionState>(
    inDesktop ? { startedAtSec: Math.floor(Date.now() / 1000), lastResultAtSec: 0, records: {} } : DEMO_SESSION,
  );
  const [selectedPlayer, setSelectedPlayer] = useState<string>(
    inDesktop ? '' : DEMO_SNAPSHOT.players[0].lookupName,
  );
  const [statusNote, setStatusNote] = useState('Auto-scan ON · F10 Breakdown');

  // Manual lookup state
  const [lookupInput, setLookupInput] = useState('');
  const [lookupPlatform, setLookupPlatform] = useState('auto');
  const [lookupLoading, setLookupLoading] = useState(false);
  const [lookupResult, setLookupResult] = useState<PlayerMmrRecord | null>(null);

  const activePlaylist: PlaylistKey = useMemo(() => {
    if (settings.playlistOverride !== 'auto') return settings.playlistOverride;
    return snapshot.playlist;
  }, [settings.playlistOverride, snapshot.playlist]);

  const bluePlayers = useMemo(
    () => snapshot.players.filter((p) => p.team === 'blue'),
    [snapshot.players],
  );
  const orangePlayers = useMemo(
    () => snapshot.players.filter((p) => p.team === 'orange'),
    [snapshot.players],
  );

  const activeRecord = session.records[activePlaylist] ?? { wins: 0, losses: 0, streak: 0 };
  const activeWinPct = winRatePercent(activeRecord.wins, activeRecord.losses);

  const focusedPlayer: PlayerLiveEntry | undefined = useMemo(
    () => snapshot.players.find((p) => p.lookupName === selectedPlayer) ?? snapshot.players[0],
    [snapshot.players, selectedPlayer],
  );

  useEffect(() => {
    let unsubs: Array<() => void> = [];
    (async () => {
      if (!inDesktop) return;
      const saved = await bridge.loadState();
      if (saved) setSettings((prev) => ({ ...prev, ...saved }));
      const sess = await bridge.getSession();
      if (sess) setSession(sess);
      const mons = await bridge.listMonitors();
      if (mons) setMonitors(mons);
      const ocr = await bridge.ocrStatus();
      if (ocr) setOcrStatus(ocr);

      unsubs = await Promise.all([
        listenSafe<ScoreboardSnapshot>('rl:scoreboard-update', (data) => {
          setSnapshot(data);
          setStatusNote(data.statusNote);
          if (data.players[0]) {
            setSelectedPlayer((prev) => prev || data.players[0].lookupName);
          }
        }),
        listenSafe<SessionState>('rl:session-update', (s) => setSession(s)),
        listenSafe<{ scanning: boolean }>('rl:scan-state', (p) => setScanning(p.scanning)),
        listenSafe<{ note: string }>('rl:scan-note', (p) => setStatusNote(p.note)),
        listenSafe<boolean>('hud:click-through-changed', (locked) => setClickThrough(locked)),
        listenSafe<void>('hud:toggle-mode', () => {
          setMode((prev) => {
            const next = prev === 'hud' ? 'deck' : 'hud';
            void bridge.setMode(next);
            return next;
          });
        }),
      ]);

      const timer = window.setInterval(async () => {
        const s = await bridge.ocrStatus();
        if (s) setOcrStatus(s);
        if (s?.ready) window.clearInterval(timer);
      }, 1500);
    })();

    return () => {
      unsubs.forEach((fn) => fn());
    };
  }, [inDesktop]);

  useEffect(() => {
    if (inDesktop) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'F10') {
        e.preventDefault();
        setMode((prev) => (prev === 'hud' ? 'deck' : 'hud'));
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [inDesktop]);

  const updateSettings = (patch: Partial<AppSettings>) => {
    setSettings((prev) => {
      const next = { ...prev, ...patch };
      void bridge.saveState(next);
      if ('autoScan' in patch || 'monitorIndex' in patch) {
        void bridge.setAutoScan(next.autoScan, next.monitorIndex);
      }
      if ('trnApiKey' in patch) {
        void bridge.setApiKey(next.trnApiKey.trim() || null);
      }
      if ('opacity' in patch) {
        void bridge.setOpacity(next.opacity);
      }
      return next;
    });
  };

  const toggleMode = () => {
    const next = mode === 'hud' ? 'deck' : 'hud';
    setMode(next);
    void bridge.setMode(next);
  };

  const handleRecordNudge = async (playlist: PlaylistKey, won: boolean) => {
    const updated = await bridge.recordResult(playlist, won);
    if (updated) {
      setSession(updated);
    } else {
      setSession((prev) => {
        const cur = prev.records[playlist] ?? { wins: 0, losses: 0, streak: 0 };
        const nextRec = won
          ? { wins: cur.wins + 1, losses: cur.losses, streak: cur.streak >= 0 ? cur.streak + 1 : 1 }
          : { wins: cur.wins, losses: cur.losses + 1, streak: cur.streak <= 0 ? cur.streak - 1 : -1 };
        return { ...prev, records: { ...prev.records, [playlist]: nextRec } };
      });
    }
  };

  const handleResetSession = async () => {
    const updated = await bridge.resetSession();
    setSession(
      updated ?? {
        startedAtSec: Math.floor(Date.now() / 1000),
        lastResultAtSec: 0,
        records: {},
      },
    );
  };

  const handleManualLookup = async () => {
    const name = lookupInput.trim();
    if (!name) return;
    setLookupLoading(true);
    setLookupResult(null);
    const res = await bridge.lookupPlayer(
      name,
      lookupPlatform === 'auto' ? undefined : lookupPlatform,
      settings.trnApiKey || undefined,
      true,
    );
    setLookupLoading(false);
    setLookupResult(
      res ?? {
        lookupName: name,
        status: 'error',
        error: 'Live lookups run inside the desktop overlay app.',
        playlists: [],
        fetchedAtSec: Math.floor(Date.now() / 1000),
        fromCache: false,
      },
    );
  };

  const renderWingRow = (p: PlayerLiveEntry, align: 'left' | 'right') => {
    const r = getRatingForPlaylist(p.mmr?.playlists, activePlaylist);
    const needsKey = p.mmr?.status === 'needs_api_key';
    const ratingText = r ? String(r.rating) : needsKey ? 'KEY' : '—';
    const ratingColor = needsKey
      ? 'text-amber-300'
      : align === 'left'
        ? 'text-sky-300'
        : 'text-fuchsia-300';
    const isBlue = align === 'left';
    return (
      <div
        key={`${align}-${p.lookupName}`}
        className={`flex items-center gap-2 text-[11px] leading-tight ${
          isBlue ? 'justify-end text-right' : 'justify-start text-left'
        }`}
      >
        {isBlue ? (
          <>
            <span className="truncate max-w-[116px] text-slate-200 font-medium whitespace-nowrap">
              {p.lookupName}
            </span>
            {settings.showPeak && r?.peakRating != null && (
              <span className="font-mono-num text-[10px] text-slate-300/85 whitespace-nowrap">
                PK {r.peakRating}
              </span>
            )}
            <span
              className={`font-mono-num text-[13px] font-bold min-w-[36px] whitespace-nowrap ${ratingColor}`}
            >
              {ratingText}
            </span>
          </>
        ) : (
          <>
            <span
              className={`font-mono-num text-[13px] font-bold min-w-[36px] whitespace-nowrap ${ratingColor}`}
            >
              {ratingText}
            </span>
            {settings.showPeak && r?.peakRating != null && (
              <span className="font-mono-num text-[10px] text-slate-300/85 whitespace-nowrap">
                PK {r.peakRating}
              </span>
            )}
            <span className="truncate max-w-[116px] text-slate-200 font-medium whitespace-nowrap">
              {p.lookupName}
            </span>
          </>
        )}
      </div>
    );
  };

  // LIVE IN-GAME TOP BAR OVERLAY (transparent full-width strip flanking RL's top score bug)
  if (mode === 'hud') {
    return (
      <div
        className={`relative w-screen h-screen overflow-hidden ${
          !inDesktop ? 'rl-preview-backdrop' : 'bg-transparent'
        }`}
      >
        {/* Top Score Wings anchored strictly flanking RL's center [score | 5:00 | score] bug */}
        <div
          className="absolute top-[6px] left-1/2 -translate-x-1/2 flex items-start pointer-events-none"
          style={{ gap: '17.2vw' }}
        >
          {/* LEFT (Blue) TEAM MMR WING */}
          <div className="rl-wing-left border-l-[3px] border-sky-400 pl-4 pr-4 py-1.5 min-w-[238px]">
            <div className="flex items-center justify-end gap-1.5 mb-0.5">
              <span className="font-display text-[9px] font-bold uppercase tracking-[0.14em] text-sky-300">
                {playlistShort(activePlaylist)} MMR
              </span>
              {scanning && <span className="w-1.5 h-1.5 rounded-full bg-sky-300 animate-ping" />}
            </div>
            <div className="flex flex-col gap-0.5">
              {bluePlayers.length > 0 ? (
                bluePlayers.map((p) => renderWingRow(p, 'left'))
              ) : (
                <div className="text-[10px] text-slate-400 text-right whitespace-nowrap">
                  Waiting...
                </div>
              )}
            </div>
          </div>

          {/* RIGHT (Orange / Opponent) TEAM MMR WING */}
          <div className="rl-wing-right border-r-[3px] border-fuchsia-400 pl-4 pr-4 py-1.5 min-w-[238px]">
            <div className="flex items-center justify-start gap-1.5 mb-0.5">
              <span className="font-display text-[9px] font-bold uppercase tracking-[0.14em] text-fuchsia-300">
                {playlistShort(activePlaylist)} MMR
              </span>
            </div>
            <div className="flex flex-col gap-0.5">
              {orangePlayers.length > 0 ? (
                orangePlayers.map((p) => renderWingRow(p, 'right'))
              ) : (
                <div className="text-[10px] text-slate-400 text-left whitespace-nowrap">
                  Waiting...
                </div>
              )}
            </div>
          </div>
        </div>

        {/* TOP-RIGHT SESSION RECORD TRACKER (per mode) */}
        <div className="absolute top-[8px] right-3 pointer-events-auto flex items-center gap-1.5">
          <button
            onClick={() => {
              setDeckTab('record');
              toggleMode();
            }}
            title="Open full breakdown & session record (F10)"
            className="rl-record-card border-r-[3px] border-amber-400 px-3.5 py-1.5 text-right hover:brightness-110 transition"
          >
            <div className="flex items-center justify-end gap-1.5">
              <span className="font-display text-[9px] font-bold uppercase tracking-[0.14em] text-slate-300">
                {playlistShort(activePlaylist)} SESSION
              </span>
              {activeRecord.streak >= 2 && (
                <span className="inline-flex items-center gap-0.5 text-[10px] font-mono-num text-amber-300">
                  <Flame className="w-2.5 h-2.5" />W{activeRecord.streak}
                </span>
              )}
              {activeRecord.streak <= -2 && (
                <span className="text-[10px] font-mono-num text-rose-300">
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
                <span className="font-mono-num text-[10px] text-slate-300">{activeWinPct}%</span>
              )}
            </div>
          </button>

          {/* Tiny click-to-open Deck badge in preview / unlocked state */}
          {(!inDesktop || !clickThrough) && (
            <button
              onClick={toggleMode}
              title="Open Full Breakdown (F10)"
              className="p-1.5 rounded-md bg-black/70 border border-white/15 text-slate-200 hover:bg-sky-500/25 hover:border-sky-400/50 transition"
            >
              <Maximize2 className="w-3.5 h-3.5" />
            </button>
          )}
        </div>

        {/* Subtle F10 hint only in browser preview */}
        {!inDesktop && (
          <div className="absolute bottom-3 left-1/2 -translate-x-1/2 px-3 py-1 rounded-full bg-black/70 border border-white/15 text-[11px] text-slate-200 backdrop-blur-sm">
            Press <span className="font-mono-num font-bold text-sky-300">F10</span> (or click the
            record card) for full breakdown &amp; all playlists
          </div>
        )}
      </div>
    );
  }

  // FULL BREAKDOWN DECK (toggled by F10)
  return (
    <div
      className={`w-screen h-screen flex items-center justify-center ${
        !inDesktop ? 'bg-[#05080f]/95' : 'bg-transparent'
      }`}
    >
      <div className="w-full h-full max-w-[420px] max-h-[580px] flex flex-col bg-[#070b12] text-slate-100 rounded-2xl border border-white/15 overflow-hidden shadow-2xl">
        {/* Header Banner */}
        <header className="hud-banner-bg drag-region shrink-0 px-3 py-2.5 border-b border-white/10 flex items-center justify-between gap-2">
          <div className="flex items-center gap-2 min-w-0">
            <img
              src="/art/rl-emblem.jpg"
              alt="BoostRead"
              className="w-8 h-8 rounded-lg object-cover border border-sky-400/30 shadow-md shrink-0"
            />
            <div className="min-w-0">
              <div className="flex items-center gap-1.5">
                <span className="font-display text-[15px] font-bold tracking-wide text-white leading-none">
                  BOOSTREAD
                </span>
                <span className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded-full text-[9px] font-semibold uppercase tracking-wider border border-sky-400/40 bg-sky-500/15 text-sky-200">
                  {settings.autoScan ? 'AUTO' : 'PAUSED'}
                </span>
              </div>
              <div className="text-[11px] font-semibold text-sky-300 mt-0.5 truncate">
                {playlistLabel(activePlaylist)}
              </div>
            </div>
          </div>

          <div className="no-drag flex items-center gap-1 shrink-0">
            <button
              onClick={() => {
                const next = !clickThrough;
                setClickThrough(next);
                void bridge.setClickThrough(next);
              }}
              title="Toggle Click-Through (F8)"
              className={`p-1.5 rounded-md border transition ${
                clickThrough
                  ? 'border-amber-400/50 bg-amber-500/20 text-amber-200'
                  : 'border-white/10 bg-black/40 text-slate-300 hover:bg-white/10'
              }`}
            >
              {clickThrough ? <Lock className="w-3.5 h-3.5" /> : <Unlock className="w-3.5 h-3.5" />}
            </button>
            <button
              onClick={toggleMode}
              title="Back to In-Game Score Wings (F10)"
              className="p-1.5 rounded-md border border-white/10 bg-black/40 text-slate-300 hover:bg-white/10 transition"
            >
              <Minimize2 className="w-3.5 h-3.5" />
            </button>
            <button
              onClick={() => void bridge.minimize()}
              title="Minimize"
              className="p-1.5 rounded-md border border-white/10 bg-black/40 text-slate-300 hover:bg-white/10 transition"
            >
              <Minus className="w-3.5 h-3.5" />
            </button>
            <button
              onClick={() => void bridge.close()}
              title="Close"
              className="p-1.5 rounded-md border border-white/10 bg-black/40 text-slate-300 hover:bg-rose-500/30 hover:text-rose-200 transition"
            >
              <X className="w-3.5 h-3.5" />
            </button>
          </div>
        </header>

        {/* Deck Tabs */}
        <nav className="shrink-0 flex items-center gap-1 px-2.5 pt-2 pb-1.5 border-b border-white/10">
          {(
            [
              { id: 'playlists', label: 'Playlists', icon: Activity },
              { id: 'record', label: 'Record', icon: Trophy },
              { id: 'lookup', label: 'Lookup', icon: Search },
              { id: 'settings', label: 'Settings', icon: Settings },
            ] as const
          ).map(({ id, label, icon: Icon }) => (
            <button
              key={id}
              onClick={() => setDeckTab(id)}
              className={`flex-1 flex items-center justify-center gap-1 py-1.5 rounded-md text-[11px] font-semibold transition border ${
                deckTab === id
                  ? 'bg-sky-500/20 border-sky-400/40 text-sky-200'
                  : 'bg-transparent border-transparent text-slate-400 hover:text-slate-200 hover:bg-white/5'
              }`}
            >
              <Icon className="w-3.5 h-3.5" />
              {label}
            </button>
          ))}
        </nav>

        <AnimatePresence mode="wait">
          <motion.div
            key={deckTab}
            initial={{ opacity: 0, y: 4 }}
            animate={{ opacity: 1, y: 0 }}
            exit={{ opacity: 0, y: -4 }}
            transition={{ duration: 0.12 }}
            className="flex-1 min-h-0 overflow-y-auto rl-scroll p-3"
          >
            {deckTab === 'playlists' && (
              <div className="flex flex-col gap-2.5">
                <div className="flex flex-wrap gap-1">
                  {snapshot.players.map((p) => (
                    <button
                      key={p.lookupName}
                      onClick={() => setSelectedPlayer(p.lookupName)}
                      className={`px-2 py-1 rounded-md text-[11px] font-semibold border transition ${
                        selectedPlayer === p.lookupName
                          ? p.team === 'blue'
                            ? 'border-sky-400/60 bg-sky-500/20 text-sky-100'
                            : 'border-fuchsia-400/60 bg-fuchsia-500/20 text-fuchsia-100'
                          : 'border-white/10 bg-white/[0.03] text-slate-300 hover:text-white'
                      }`}
                    >
                      {p.lookupName}
                    </button>
                  ))}
                </div>

                {focusedPlayer?.mmr?.playlists?.length ? (
                  <div className="flex flex-col gap-1.5">
                    {focusedPlayer.mmr.playlists.map((pl) => {
                      const isCurrent = pl.key === activePlaylist;
                      return (
                        <div
                          key={`${pl.key}-${pl.name}`}
                          className={`flex items-center justify-between px-2.5 py-2 rounded-lg border ${
                            isCurrent
                              ? 'border-sky-400/45 bg-sky-500/12'
                              : 'border-white/10 bg-white/[0.03]'
                          }`}
                        >
                          <div>
                            <div className="flex items-center gap-1.5">
                              <span className="text-[12px] font-semibold text-slate-100">
                                {pl.name}
                              </span>
                              {isCurrent && (
                                <span className="text-[9px] font-semibold uppercase px-1 py-px rounded bg-sky-400/25 text-sky-200">
                                  Active
                                </span>
                              )}
                            </div>
                            <div className="flex items-center gap-1.5 mt-0.5">
                              <span
                                className={`text-[10px] font-semibold px-1.5 py-px rounded border ${tierColorClass(pl.tierName)}`}
                              >
                                {pl.tierName}
                                {pl.divisionName ? ` · ${pl.divisionName}` : ''}
                              </span>
                              {pl.matchesPlayed != null && (
                                <span className="text-[10px] text-slate-400">
                                  {pl.matchesPlayed} GP
                                </span>
                              )}
                            </div>
                          </div>
                          <div className="text-right">
                            <div className="font-mono-num text-[15px] font-bold text-white">
                              {pl.rating}
                            </div>
                            {pl.peakRating != null && (
                              <div className="font-mono-num text-[10px] text-slate-300">
                                PK {pl.peakRating}
                              </div>
                            )}
                          </div>
                        </div>
                      );
                    })}
                  </div>
                ) : (
                  <div className="p-4 rounded-lg border border-white/10 bg-white/[0.02] text-center text-[12px] text-slate-300">
                    No playlist ratings loaded for this player yet.
                  </div>
                )}
              </div>
            )}

            {deckTab === 'record' && (
              <div className="flex flex-col gap-2.5">
                <div className="flex items-center justify-between">
                  <span className="text-[11px] font-semibold uppercase tracking-wider text-slate-300">
                    Session Record by Mode
                  </span>
                  <button
                    onClick={() => void handleResetSession()}
                    className="inline-flex items-center gap-1 px-2 py-1 rounded-md border border-white/15 bg-white/5 hover:bg-rose-500/20 hover:border-rose-400/40 text-[10px] font-semibold text-slate-200 transition"
                  >
                    <RotateCcw className="w-3 h-3" />
                    Reset Session
                  </button>
                </div>

                <div className="flex flex-col gap-1.5">
                  {ALL_PLAYLISTS.map((pl) => {
                    const rec = session.records[pl.key] ?? { wins: 0, losses: 0, streak: 0 };
                    const pct = winRatePercent(rec.wins, rec.losses);
                    const isCurrent = pl.key === activePlaylist;
                    return (
                      <div
                        key={pl.key}
                        className={`flex items-center justify-between px-2.5 py-2 rounded-lg border ${
                          isCurrent
                            ? 'border-amber-400/45 bg-amber-500/10'
                            : 'border-white/10 bg-white/[0.03]'
                        }`}
                      >
                        <div>
                          <div className="flex items-center gap-1.5">
                            <span className="text-[12px] font-semibold text-white">
                              {pl.label}
                            </span>
                            {isCurrent && (
                              <span className="text-[9px] uppercase px-1 rounded bg-amber-400/25 text-amber-200 font-semibold">
                                Now
                              </span>
                            )}
                          </div>
                          <div className="flex items-center gap-2 mt-0.5 text-[11px] font-mono-num">
                            <span className="text-emerald-300 font-bold">{rec.wins}W</span>
                            <span className="text-rose-300 font-bold">{rec.losses}L</span>
                            {pct != null && <span className="text-slate-300">{pct}%</span>}
                            {rec.streak >= 2 && (
                              <span className="text-amber-300 inline-flex items-center gap-0.5">
                                <Flame className="w-3 h-3" />W{rec.streak}
                              </span>
                            )}
                          </div>
                        </div>

                        <div className="flex items-center gap-1">
                          <button
                            onClick={() => void handleRecordNudge(pl.key, true)}
                            className="px-2 py-1 rounded bg-emerald-500/15 border border-emerald-400/35 text-emerald-200 text-[10px] font-bold hover:bg-emerald-500/25 transition"
                          >
                            +W
                          </button>
                          <button
                            onClick={() => void handleRecordNudge(pl.key, false)}
                            className="px-2 py-1 rounded bg-rose-500/15 border border-rose-400/35 text-rose-200 text-[10px] font-bold hover:bg-rose-500/25 transition"
                          >
                            +L
                          </button>
                        </div>
                      </div>
                    );
                  })}
                </div>
              </div>
            )}

            {deckTab === 'lookup' && (
              <div className="flex flex-col gap-3">
                <div className="flex gap-1.5">
                  <input
                    value={lookupInput}
                    onChange={(e) => setLookupInput(e.target.value)}
                    onKeyDown={(e) => e.key === 'Enter' && void handleManualLookup()}
                    placeholder="Player name (Epic / Xbox / PSN / Steam)"
                    className="flex-1 px-2.5 py-1.5 rounded-lg bg-slate-900 border border-white/15 text-[12px] text-white placeholder:text-slate-400 focus:outline-none focus:border-sky-400"
                  />
                  <select
                    value={lookupPlatform}
                    onChange={(e) => setLookupPlatform(e.target.value)}
                    className="px-2 py-1.5 rounded-lg bg-slate-900 border border-white/15 text-[11px] text-slate-200"
                  >
                    <option value="auto">Auto</option>
                    <option value="epic">Epic</option>
                    <option value="xbl">Xbox</option>
                    <option value="psn">PSN</option>
                    <option value="steam">Steam</option>
                  </select>
                </div>
                <button
                  onClick={() => void handleManualLookup()}
                  disabled={lookupLoading}
                  className="w-full py-2 rounded-lg bg-gradient-to-r from-sky-500 to-fuchsia-500 text-white text-[12px] font-bold tracking-wide hover:opacity-95 disabled:opacity-60 transition"
                >
                  {lookupLoading ? 'Checking Tracker...' : 'Check MMR'}
                </button>

                {lookupResult && (
                  <div className="rounded-lg border border-white/10 bg-white/[0.03] p-2.5 flex flex-col gap-1.5">
                    <div className="flex items-center justify-between">
                      <span className="font-semibold text-[13px] text-white">
                        {lookupResult.lookupName}
                      </span>
                      <span className="text-[10px] uppercase px-1.5 py-0.5 rounded bg-slate-800 text-slate-200">
                        {lookupResult.platform ?? lookupResult.status}
                      </span>
                    </div>
                    {lookupResult.error && (
                      <div className="text-[11px] text-amber-300">{lookupResult.error}</div>
                    )}
                    {lookupResult.playlists.map((pl) => (
                      <div
                        key={pl.name}
                        className="flex items-center justify-between text-[11px] py-1 border-t border-white/5"
                      >
                        <span className="text-slate-200">{pl.name}</span>
                        <span className="font-mono-num font-bold text-sky-300">
                          {pl.rating} ({formatShortTier(pl.tierName, pl.divisionName)})
                        </span>
                      </div>
                    ))}
                  </div>
                )}
              </div>
            )}

            {deckTab === 'settings' && (
              <div className="flex flex-col gap-3 text-[12px]">
                <label className="flex items-center justify-between p-2.5 rounded-lg bg-white/[0.03] border border-white/10 cursor-pointer">
                  <div>
                    <div className="font-semibold text-white">Auto-Scan Scoreboard</div>
                    <div className="text-[10px] text-slate-300">
                      Watches loading screen, join feed &amp; Tab automatically.
                    </div>
                  </div>
                  <input
                    type="checkbox"
                    checked={settings.autoScan}
                    onChange={(e) => updateSettings({ autoScan: e.target.checked })}
                    className="w-4 h-4 accent-sky-400"
                  />
                </label>

                <div className="flex flex-col gap-1">
                  <span className="text-[11px] font-semibold text-slate-200">
                    Playlist Display Mode
                  </span>
                  <select
                    value={settings.playlistOverride}
                    onChange={(e) =>
                      updateSettings({ playlistOverride: e.target.value as PlaylistKey | 'auto' })
                    }
                    className="px-2.5 py-1.5 rounded-lg bg-slate-900 border border-white/15 text-[12px] text-white"
                  >
                    <option value="auto">Auto-Detect from Scoreboard</option>
                    {ALL_PLAYLISTS.map((p) => (
                      <option key={p.key} value={p.key}>
                        {p.label}
                      </option>
                    ))}
                  </select>
                </div>

                {monitors.length > 0 && (
                  <div className="flex flex-col gap-1">
                    <span className="text-[11px] font-semibold text-slate-200">Game Monitor</span>
                    <select
                      value={settings.monitorIndex}
                      onChange={(e) => updateSettings({ monitorIndex: Number(e.target.value) })}
                      className="px-2.5 py-1.5 rounded-lg bg-slate-900 border border-white/15 text-[12px] text-white"
                    >
                      {monitors.map((m) => (
                        <option key={m.index} value={m.index}>
                          {m.label}
                        </option>
                      ))}
                    </select>
                  </div>
                )}

                <div className="flex flex-col gap-1">
                  <div className="flex items-center justify-between">
                    <span className="text-[11px] font-semibold text-slate-200 inline-flex items-center gap-1">
                      <KeyRound className="w-3 h-3 text-sky-400" />
                      Tracker Network API Key (optional)
                    </span>
                    <button
                      onClick={() => void bridge.openExternal('https://tracker.network/developers')}
                      className="text-[10px] text-sky-400 hover:underline"
                    >
                      Get key
                    </button>
                  </div>
                  <input
                    type="password"
                    value={settings.trnApiKey}
                    onChange={(e) => updateSettings({ trnApiKey: e.target.value })}
                    placeholder="Stored locally on this PC"
                    className="px-2.5 py-1.5 rounded-lg bg-slate-900 border border-white/15 text-[12px] text-white placeholder:text-slate-400"
                  />
                </div>

                <div className="flex items-center justify-between gap-3">
                  <label className="flex items-center gap-1.5 text-[11px] text-slate-200">
                    <input
                      type="checkbox"
                      checked={settings.showPeak}
                      onChange={(e) => updateSettings({ showPeak: e.target.checked })}
                      className="accent-sky-400"
                    />
                    Show peak (PK)
                  </label>
                  <label className="flex items-center gap-1.5 text-[11px] text-slate-200">
                    <input
                      type="checkbox"
                      checked={settings.showDivision}
                      onChange={(e) => updateSettings({ showDivision: e.target.checked })}
                      className="accent-sky-400"
                    />
                    Show division
                  </label>
                </div>

                <div className="flex flex-col gap-1">
                  <div className="flex items-center justify-between text-[11px] text-slate-200">
                    <span>Overlay Opacity</span>
                    <span className="font-mono-num">{Math.round(settings.opacity * 100)}%</span>
                  </div>
                  <input
                    type="range"
                    min={0.45}
                    max={1}
                    step={0.05}
                    value={settings.opacity}
                    onChange={(e) => updateSettings({ opacity: Number(e.target.value) })}
                    className="accent-sky-400"
                  />
                </div>

                <div className="flex gap-2 pt-1">
                  <button
                    onClick={() => void bridge.clearCache()}
                    className="flex-1 flex items-center justify-center gap-1.5 py-1.5 rounded-lg border border-white/15 bg-white/5 hover:bg-white/10 text-[11px] font-semibold"
                  >
                    <Trash2 className="w-3.5 h-3.5" />
                    Clear Cache
                  </button>
                  <button
                    onClick={() => void bridge.triggerScan(settings.monitorIndex)}
                    className="flex-1 flex items-center justify-center gap-1.5 py-1.5 rounded-lg border border-sky-400/40 bg-sky-500/15 hover:bg-sky-500/25 text-sky-200 text-[11px] font-semibold"
                  >
                    <RefreshCw className="w-3.5 h-3.5" />
                    Force Scan (F9)
                  </button>
                </div>

                <div className="text-[10px] text-slate-400">
                  OCR Engine:{' '}
                  <span className="text-slate-200">
                    {ocrStatus?.ready
                      ? `Ready (${ocrStatus.initMs}ms)`
                      : ocrStatus?.loading
                        ? 'Loading PP-OCRv4...'
                        : inDesktop
                          ? 'Idle'
                          : 'Browser Preview'}
                  </span>
                </div>
              </div>
            )}
          </motion.div>
        </AnimatePresence>

        {/* Footer */}
        <footer className="shrink-0 px-3 py-1.5 border-t border-white/10 bg-black/40 flex items-center justify-between gap-2 text-[10px] text-slate-300">
          <span className="truncate">{statusNote}</span>
          <span className="shrink-0 font-mono-num text-slate-400">F8 · F10</span>
        </footer>
      </div>
    </div>
  );
}
