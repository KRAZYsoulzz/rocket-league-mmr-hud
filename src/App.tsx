import { useEffect, useMemo, useState } from 'react';
import { motion, AnimatePresence } from 'framer-motion';
import {
  Activity,
  ChevronRight,
  Flame,
  KeyRound,
  Lock,
  Maximize2,
  Minimize2,
  Minus,
  RefreshCw,
  Search,
  Settings,
  Trash2,
  Unlock,
  X,
} from 'lucide-react';
import {
  ALL_PLAYLISTS,
  DEMO_SNAPSHOT,
  averageTeamMmr,
  formatShortTier,
  getRatingForPlaylist,
  playlistLabel,
  playlistShort,
  tierColorClass,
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

type DeckTab = 'playlists' | 'lookup' | 'settings';

export default function App() {
  const [settings, setSettings] = useState<AppSettings>(DEFAULT_SETTINGS);
  const [mode, setMode] = useState<'hud' | 'deck'>('hud');
  const [deckTab, setDeckTab] = useState<DeckTab>('playlists');
  const [clickThrough, setClickThrough] = useState(false);
  const [scanning, setScanning] = useState(false);
  const [rlForeground, setRlForeground] = useState(false);
  const [monitors, setMonitors] = useState<MonitorInfo[]>([]);
  const [ocrStatus, setOcrStatus] = useState<OcrStatus | null>(null);
  const [snapshot, setSnapshot] = useState<ScoreboardSnapshot>(DEMO_SNAPSHOT);
  const [isDemo, setIsDemo] = useState(true);
  const [selectedPlayer, setSelectedPlayer] = useState<string>(
    DEMO_SNAPSHOT.players[0].lookupName,
  );
  const [statusNote, setStatusNote] = useState(
    'Auto-scan ON · Open Tab in RL to read MMR',
  );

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
  const blueAvg = useMemo(
    () => averageTeamMmr(snapshot.players, 'blue', activePlaylist),
    [snapshot.players, activePlaylist],
  );
  const orangeAvg = useMemo(
    () => averageTeamMmr(snapshot.players, 'orange', activePlaylist),
    [snapshot.players, activePlaylist],
  );

  const focusedPlayer: PlayerLiveEntry | undefined = useMemo(
    () =>
      snapshot.players.find((p) => p.lookupName === selectedPlayer) ?? snapshot.players[0],
    [snapshot.players, selectedPlayer],
  );

  useEffect(() => {
    let unsubs: Array<() => void> = [];
    (async () => {
      if (!isTauri()) return;
      const saved = await bridge.loadState();
      if (saved) {
        setSettings((prev) => ({ ...prev, ...saved }));
      }
      const mons = await bridge.listMonitors();
      if (mons) setMonitors(mons);
      const ocr = await bridge.ocrStatus();
      if (ocr) setOcrStatus(ocr);

      unsubs = await Promise.all([
        listenSafe<ScoreboardSnapshot>('rl:scoreboard-update', (data) => {
          setSnapshot(data);
          setIsDemo(false);
          setStatusNote(data.statusNote);
          if (data.players[0]) {
            setSelectedPlayer((prev) => prev || data.players[0].lookupName);
          }
        }),
        listenSafe<{ scanning: boolean }>('rl:scan-state', (p) => setScanning(p.scanning)),
        listenSafe<{ note: string }>('rl:scan-note', (p) => setStatusNote(p.note)),
        listenSafe<{ present: boolean; foreground: boolean }>('rl:game-status', (p) => {
          setRlForeground(p.foreground);
        }),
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
  }, []);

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

  const toggleLock = () => {
    const next = !clickThrough;
    setClickThrough(next);
    void bridge.setClickThrough(next);
  };

  const openPlayerPlaylists = (name: string) => {
    setSelectedPlayer(name);
    setDeckTab('playlists');
    if (mode !== 'deck') {
      setMode('deck');
      void bridge.setMode('deck');
    }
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
    if (res) {
      setLookupResult(res);
    } else {
      setLookupResult({
        lookupName: name,
        status: 'error',
        error: 'Live lookups run inside the desktop overlay app.',
        playlists: [],
        fetchedAtSec: Math.floor(Date.now() / 1000),
        fromCache: false,
      });
    }
  };

  const renderPlayerRow = (p: PlayerLiveEntry) => {
    const rating = getRatingForPlaylist(p.mmr?.playlists, activePlaylist);
    const isBlue = p.team === 'blue';
    const isFallback =
      rating && activePlaylist !== 'unknown' && rating.key !== activePlaylist;
    const status = p.mmr?.status;

    return (
      <button
        key={`${p.team}-${p.lookupName}`}
        onClick={() => openPlayerPlaylists(p.lookupName)}
        className={`group w-full flex items-center justify-between gap-2 px-2.5 py-1.5 rounded-lg border text-left transition-all ${
          isBlue
            ? 'border-sky-400/15 bg-sky-500/[0.06] hover:bg-sky-500/[0.14]'
            : 'border-orange-400/15 bg-orange-500/[0.06] hover:bg-orange-500/[0.14]'
        }`}
      >
        <div className="min-w-0 flex-1">
          <div className="flex items-center gap-1.5 min-w-0">
            {p.clanTag && (
              <span className="shrink-0 text-[10px] font-mono-num px-1 rounded bg-white/10 text-slate-300">
                {p.clanTag}
              </span>
            )}
            <span className="truncate text-[13px] font-semibold text-slate-100">
              {p.lookupName}
            </span>
            {p.mmr?.platform && (
              <span className="shrink-0 text-[9px] uppercase tracking-wider px-1 py-px rounded bg-slate-800/90 text-slate-400 border border-white/5">
                {p.mmr.platform}
              </span>
            )}
          </div>
          {rating ? (
            <div className="flex items-center gap-1.5 mt-0.5">
              <span
                className={`text-[10px] font-semibold px-1.5 py-px rounded border ${tierColorClass(rating.tierName)}`}
              >
                {formatShortTier(rating.tierName, rating.divisionName, settings.showDivision)}
              </span>
              {isFallback && (
                <span className="text-[9px] text-amber-300/80 uppercase">
                  {playlistShort(rating.key)}
                </span>
              )}
              {settings.showPeak && rating.peakRating != null && (
                <span className="text-[10px] font-mono-num text-slate-400">
                  pk {rating.peakRating}
                </span>
              )}
              {rating.winStreak != null && rating.winStreak >= 2 && (
                <span className="inline-flex items-center gap-0.5 text-[10px] font-mono-num text-orange-300">
                  <Flame className="w-2.5 h-2.5" />
                  {rating.winStreak}
                </span>
              )}
            </div>
          ) : (
            <div className="text-[10px] text-slate-400 mt-0.5">
              {status === 'needs_api_key'
                ? 'Needs TRN API key'
                : status === 'not_found'
                  ? 'Profile not found'
                  : status === 'rate_limited'
                    ? 'Rate limited'
                    : status === 'blocked'
                      ? 'Lookup blocked (403)'
                      : 'Looking up...'}
            </div>
          )}
        </div>

        <div className="flex items-center gap-1 shrink-0">
          <div className="text-right">
            <div
              className={`font-mono-num text-[15px] font-bold leading-none ${
                isBlue ? 'text-sky-300' : 'text-orange-300'
              }`}
            >
              {rating ? rating.rating : '—'}
            </div>
            <div className="text-[9px] uppercase tracking-wider text-slate-400 mt-0.5">
              MMR
            </div>
          </div>
          <ChevronRight className="w-3.5 h-3.5 text-slate-600 group-hover:text-slate-300 transition-colors" />
        </div>
      </button>
    );
  };

  return (
    <div className="h-screen w-screen flex flex-col bg-[#070b12] text-slate-100 rounded-2xl border border-white/10 overflow-hidden shadow-2xl">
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
              <span
                className={`inline-flex items-center gap-1 px-1.5 py-0.5 rounded-full text-[9px] font-semibold uppercase tracking-wider border ${
                  scanning
                    ? 'border-sky-400/60 bg-sky-500/25 text-sky-200'
                    : settings.autoScan
                      ? rlForeground
                        ? 'border-emerald-400/50 bg-emerald-500/20 text-emerald-200'
                        : 'border-sky-400/35 bg-sky-500/15 text-sky-300'
                      : 'border-slate-600/50 bg-slate-800/70 text-slate-400'
                }`}
              >
                <span
                  className={`w-1.5 h-1.5 rounded-full ${
                    scanning
                      ? 'bg-sky-300 animate-ping'
                      : settings.autoScan
                        ? rlForeground
                          ? 'bg-emerald-400 animate-pulse'
                          : 'bg-sky-400'
                        : 'bg-slate-500'
                  }`}
                />
                {scanning ? 'SCAN' : settings.autoScan ? 'AUTO' : 'PAUSED'}
              </span>
            </div>
            <div className="flex items-center gap-1.5 mt-0.5 text-[11px] text-slate-300">
              <span className="font-semibold text-sky-300 truncate">
                {playlistLabel(activePlaylist)}
              </span>
              {isDemo && (
                <span className="text-[9px] px-1 rounded bg-amber-500/20 text-amber-200 border border-amber-400/30">
                  PREVIEW
                </span>
              )}
            </div>
          </div>
        </div>

        <div className="no-drag flex items-center gap-1 shrink-0">
          <button
            onClick={toggleLock}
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
            title={mode === 'hud' ? 'Open Full Deck (F10)' : 'Back to Compact HUD (F10)'}
            className="p-1.5 rounded-md border border-white/10 bg-black/40 text-slate-300 hover:bg-white/10 transition"
          >
            {mode === 'hud' ? (
              <Maximize2 className="w-3.5 h-3.5" />
            ) : (
              <Minimize2 className="w-3.5 h-3.5" />
            )}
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

      {/* Main Content */}
      <AnimatePresence mode="wait">
        {mode === 'hud' ? (
          <motion.main
            key="hud"
            initial={{ opacity: 0, y: 4 }}
            animate={{ opacity: 1, y: 0 }}
            exit={{ opacity: 0, y: -4 }}
            transition={{ duration: 0.14 }}
            className="flex-1 min-h-0 flex flex-col p-2.5 gap-2 overflow-y-auto rl-scroll"
          >
            {/* Team Average Comparison Strip */}
            <div className="flex items-center justify-between px-2.5 py-1.5 rounded-lg bg-white/[0.03] border border-white/10">
              <div className="flex items-center gap-1.5">
                <span className="w-2 h-2 rounded-full bg-sky-400" />
                <span className="text-[10px] uppercase tracking-wider text-slate-400">Blue</span>
                <span className="font-mono-num text-[13px] font-bold text-sky-300">
                  {blueAvg ?? '—'}
                </span>
              </div>
              {blueAvg != null && orangeAvg != null && (
                <span className="text-[10px] font-mono-num px-1.5 py-0.5 rounded bg-slate-800/80 text-slate-200 border border-white/5">
                  Δ {blueAvg - orangeAvg >= 0 ? `+${blueAvg - orangeAvg}` : blueAvg - orangeAvg}
                </span>
              )}
              <div className="flex items-center gap-1.5">
                <span className="font-mono-num text-[13px] font-bold text-orange-300">
                  {orangeAvg ?? '—'}
                </span>
                <span className="text-[10px] uppercase tracking-wider text-slate-400">Orange</span>
                <span className="w-2 h-2 rounded-full bg-orange-400" />
              </div>
            </div>

            {/* Blue Team */}
            <section className="flex flex-col gap-1">
              <div className="flex items-center justify-between px-1">
                <span className="text-[10px] font-semibold uppercase tracking-widest text-sky-400">
                  Blue Team
                </span>
                <span className="text-[10px] text-slate-400">{bluePlayers.length} players</span>
              </div>
              {bluePlayers.map(renderPlayerRow)}
            </section>

            {/* Orange Team */}
            <section className="flex flex-col gap-1">
              <div className="flex items-center justify-between px-1">
                <span className="text-[10px] font-semibold uppercase tracking-widest text-orange-400">
                  Orange Team
                </span>
                <span className="text-[10px] text-slate-400">{orangePlayers.length} players</span>
              </div>
              {orangePlayers.map(renderPlayerRow)}
            </section>
          </motion.main>
        ) : (
          <motion.main
            key="deck"
            initial={{ opacity: 0, y: 4 }}
            animate={{ opacity: 1, y: 0 }}
            exit={{ opacity: 0, y: -4 }}
            transition={{ duration: 0.14 }}
            className="flex-1 min-h-0 flex flex-col overflow-hidden"
          >
            {/* Deck Tabs */}
            <nav className="shrink-0 flex items-center gap-1 px-2.5 pt-2 pb-1.5 border-b border-white/10">
              {(
                [
                  { id: 'playlists', label: 'All Playlists', icon: Activity },
                  { id: 'lookup', label: 'Lookup', icon: Search },
                  { id: 'settings', label: 'Settings', icon: Settings },
                ] as const
              ).map(({ id, label, icon: Icon }) => (
                <button
                  key={id}
                  onClick={() => setDeckTab(id)}
                  className={`flex-1 flex items-center justify-center gap-1.5 py-1.5 rounded-md text-[11px] font-semibold transition border ${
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

            <div className="flex-1 min-h-0 overflow-y-auto rl-scroll p-3">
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
                              : 'border-orange-400/60 bg-orange-500/20 text-orange-100'
                            : 'border-white/10 bg-white/[0.03] text-slate-400 hover:text-slate-200'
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
                                  <span className="text-[10px] text-slate-500">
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
                                <div className="font-mono-num text-[10px] text-slate-400">
                                  pk {pl.peakRating}
                                </div>
                              )}
                            </div>
                          </div>
                        );
                      })}
                    </div>
                  ) : (
                    <div className="p-4 rounded-lg border border-white/10 bg-white/[0.02] text-center text-[12px] text-slate-400">
                      No playlist ratings loaded for this player yet.
                    </div>
                  )}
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
                      className="flex-1 px-2.5 py-1.5 rounded-lg bg-slate-900 border border-white/15 text-[12px] text-white placeholder:text-slate-500 focus:outline-none focus:border-sky-400"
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
                    className="w-full py-2 rounded-lg bg-gradient-to-r from-sky-500 to-orange-500 text-white text-[12px] font-bold tracking-wide hover:opacity-95 disabled:opacity-60 transition"
                  >
                    {lookupLoading ? 'Checking Tracker...' : 'Check MMR'}
                  </button>

                  {lookupResult && (
                    <div className="rounded-lg border border-white/10 bg-white/[0.03] p-2.5 flex flex-col gap-1.5">
                      <div className="flex items-center justify-between">
                        <span className="font-semibold text-[13px] text-white">
                          {lookupResult.lookupName}
                        </span>
                        <span className="text-[10px] uppercase px-1.5 py-0.5 rounded bg-slate-800 text-slate-300">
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
                          <span className="text-slate-300">{pl.name}</span>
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
                      <div className="text-[10px] text-slate-400">
                        Automatically watches RL — no button press needed.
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
                    <span className="text-[11px] font-semibold text-slate-300">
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
                      <span className="text-[11px] font-semibold text-slate-300">
                        Game Monitor
                      </span>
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
                      <span className="text-[11px] font-semibold text-slate-300 inline-flex items-center gap-1">
                        <KeyRound className="w-3 h-3 text-sky-400" />
                        Tracker Network API Key (optional)
                      </span>
                      <button
                        onClick={() =>
                          void bridge.openExternal('https://tracker.network/developers')
                        }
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
                      className="px-2.5 py-1.5 rounded-lg bg-slate-900 border border-white/15 text-[12px] text-white placeholder:text-slate-500"
                    />
                  </div>

                  <div className="flex items-center justify-between gap-3">
                    <label className="flex items-center gap-1.5 text-[11px] text-slate-300">
                      <input
                        type="checkbox"
                        checked={settings.showPeak}
                        onChange={(e) => updateSettings({ showPeak: e.target.checked })}
                        className="accent-sky-400"
                      />
                      Show peak
                    </label>
                    <label className="flex items-center gap-1.5 text-[11px] text-slate-300">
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
                    <div className="flex items-center justify-between text-[11px] text-slate-300">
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

                  <div className="text-[10px] text-slate-500 leading-relaxed">
                    OCR Engine:{' '}
                    <span className="text-slate-300">
                      {ocrStatus?.ready
                        ? `Ready (${ocrStatus.initMs}ms)`
                        : ocrStatus?.loading
                          ? 'Loading PP-OCRv4...'
                          : isTauri()
                            ? 'Idle'
                            : 'Browser Preview'}
                    </span>
                  </div>
                </div>
              )}
            </div>
          </motion.main>
        )}
      </AnimatePresence>

      {/* Footer Status Strip */}
      <footer className="shrink-0 px-3 py-1.5 border-t border-white/10 bg-black/40 flex items-center justify-between gap-2 text-[10px] text-slate-300">
        <span className="truncate">{statusNote}</span>
        <span className="shrink-0 font-mono-num text-slate-400">F8 · F10</span>
      </footer>
    </div>
  );
}
