import { useEffect, useMemo, useRef, useState } from 'react';
import { BreakdownDeck, type DeckTab } from './components/BreakdownDeck';
import { ChangelogModal } from './components/ChangelogModal';
import { DashboardView } from './components/DashboardView';
import { HudWings } from './components/HudWings';
import { clearBoostStore, ensureBoostListener } from './lib/boostStore';
import { DEFAULT_HOTKEYS, findLocalPlayer } from './lib/hudViewModel';
import { DEMO_SESSION, DEMO_SNAPSHOT } from './lib/playlists';
import { bridge, isTauri, listenSafe } from './lib/tauriBridge';
import type {
  AppSettings,
  MonitorInfo,
  OcrStatus,
  PlayerMmrRecord,
  PlaylistKey,
  ScoreboardSnapshot,
  SessionState,
  SystemTelemetryStatus,
  UpdaterStatus,
} from './lib/types';

const DEFAULT_SETTINGS: AppSettings = {
  autoScan: true,
  monitorIndex: -1, // Auto-follow Rocket League monitor across 1080p / 1440p dual setup
  displayMode: 'overlay',
  dashboardMonitorIndex: -1,
  launchWithRl: false,
  mmrApiBase: 'https://mmr.kmdw.dev',
  rapidApiKey: '',
  opacity: 0.96,
  hudScaleMode: 'auto',
  hudScale: 1.0,
  hudOffsetX: 0,
  hudOffsetY: 0,
  recordCardScale: 1.15,
  showDivision: true,
  showBoost: true,
  extraModeCompDisplay: 'alongside',
  extraModeCompPlaylists: ['ranked_2v2'],
  hotkeys: { ...DEFAULT_HOTKEYS },
  playlistOverride: 'auto',
};

const EMPTY_SNAPSHOT: ScoreboardSnapshot = {
  playlist: 'unknown',
  playlistLabel: 'Waiting for Match',
  playlistSource: 'none',
  headerText: '',
  lobbySignature: '',
  leftTeam: { name: 'BLUE', primaryColor: '#29C5FF', secondaryColor: '#0D6EFD', score: null },
  rightTeam: { name: 'ORANGE', primaryColor: '#FF7A1A', secondaryColor: '#C2410C', score: null },
  inMatch: false,
  scannedAtMs: 0,
  players: [],
  statusNote: 'Listening for Rocket League match via official Stats API...',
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
  const [telemetry, setTelemetry] = useState<SystemTelemetryStatus | null>(null);
  const [appVersion, setAppVersion] = useState<string>('0.1.0');
  const [updaterStatus, setUpdaterStatus] = useState<UpdaterStatus>({ state: 'idle' });
  const [showChangelog, setShowChangelog] = useState(false);
  const changelogOpenedDeckRef = useRef(false);

  // Zero fake data in live desktop overlay; browser preview fixture only outside Tauri
  const [snapshot, setSnapshot] = useState<ScoreboardSnapshot>(
    inDesktop ? EMPTY_SNAPSHOT : DEMO_SNAPSHOT,
  );
  const [session, setSession] = useState<SessionState>(
    inDesktop
      ? { startedAtSec: Math.floor(Date.now() / 1000), lastResultAtSec: 0, records: {}, recentMatches: [] }
      : DEMO_SESSION,
  );
  const [selectedPlayer, setSelectedPlayer] = useState<string>(
    inDesktop ? '' : DEMO_SNAPSHOT.players[0].lookupName,
  );

  // Cached local player ratings (for Session Record rank emblems even outside a match)
  const [localPlayerMmr, setLocalPlayerMmr] = useState<PlayerMmrRecord | null>(null);
  const fetchedLocalPidRef = useRef<string>('');

  // Manual lookup state
  const [lookupInput, setLookupInput] = useState('');
  const [lookupPlatform, setLookupPlatform] = useState('auto');
  const [lookupLoading, setLookupLoading] = useState(false);
  const [lookupResult, setLookupResult] = useState<PlayerMmrRecord | null>(null);

  const activePlaylist: PlaylistKey = useMemo(() => {
    if (settings.playlistOverride !== 'auto') return settings.playlistOverride;
    return snapshot.playlist;
  }, [settings.playlistOverride, snapshot.playlist]);

  useEffect(() => {
    let unsubs: Array<() => void> = [];
    let cancelled = false;

    (async () => {
      if (!inDesktop) return;
      const unsubBoost = ensureBoostListener();
      let sawOcrEvent = false;
      let sawSystemEvent = false;
      let sawSessionEvent = false;
      let sawSnapshotEvent = false;

      // Subscribe before initial status fetches so one-shot startup events (e.g. rl:ocr-status)
      // cannot be missed between initial hydration and listener registration.
      const listeners = await Promise.all([
        listenSafe<ScoreboardSnapshot>('rl:scoreboard-update', (data) => {
          sawSnapshotEvent = true;
          setSnapshot(data);
          if (!data.inMatch && data.players.length === 0) {
            clearBoostStore();
          }
          if (data.players.length > 0) {
            setSelectedPlayer((prev) =>
              data.players.some((p) => p.lookupName === prev) ? prev : data.players[0].lookupName,
            );
          } else {
            setSelectedPlayer('');
          }
        }),
        listenSafe<SessionState>('rl:session-update', (s) => {
          sawSessionEvent = true;
          setSession(s);
        }),
        listenSafe<OcrStatus>('rl:ocr-status', (s) => {
          sawOcrEvent = true;
          setOcrStatus(s);
        }),
        listenSafe<SystemTelemetryStatus>('rl:system-status', (t) => {
          sawSystemEvent = true;
          setTelemetry(t);
        }),
        listenSafe<{ scale: number; forced?: boolean }>('rl:hud-scale-detected', (p) => {
          if (typeof p.scale !== 'number' || p.scale < 0.5 || p.scale > 1.3) return;
          setSettings((prev) => {
            if (!p.forced && prev.hudScaleMode !== 'auto') return prev;
            const next: AppSettings = {
              ...prev,
              hudScaleMode: 'auto',
              hudScale: p.scale,
              hudOffsetX: 0,
              hudOffsetY: 0,
            };
            void bridge.saveState(next);
            return next;
          });
        }),
        listenSafe<{ scanning: boolean }>('rl:scan-state', (p) => setScanning(p.scanning)),
        listenSafe<{ note: string }>('rl:scan-note', (p) =>
          setSnapshot((prev) => ({ ...prev, statusNote: p.note })),
        ),
        listenSafe<UpdaterStatus>('updater:status', (u) => setUpdaterStatus(u)),
        listenSafe<boolean>('hud:click-through-changed', (locked) => setClickThrough(locked)),
        listenSafe<'hud' | 'deck'>('hud:mode-changed', (nextMode) => {
          setMode(nextMode);
        }),
        listenSafe<void>('hud:toggle-mode', () => {
          setMode((prev) => {
            const next = prev === 'hud' ? 'deck' : 'hud';
            void bridge.setMode(next);
            return next;
          });
        }),
      ]);
      if (cancelled) {
        unsubBoost();
        listeners.forEach((fn) => fn());
        return;
      }
      unsubs = [unsubBoost, ...listeners];

      const [saved, sess, mons, ocr, sys, curSnap, ver] = await Promise.all([
        bridge.loadState(),
        bridge.getSession(),
        bridge.listMonitors(),
        bridge.ocrStatus(),
        bridge.getSystemStatus(),
        bridge.getSnapshot(),
        bridge.getAppVersion(),
      ]);
      if (cancelled) return;

      if (saved) {
        setSettings((prev) => ({ ...prev, ...saved }));
        if (saved.showBoost === false) clearBoostStore();
      }
      if (sess && !sawSessionEvent) setSession(sess);
      if (mons) setMonitors(mons);
      if (ocr && !sawOcrEvent) setOcrStatus(ocr);
      if (sys && !sawSystemEvent) setTelemetry(sys);
      if (ver) setAppVersion(ver);
      if (ver && saved?.lastSeenVersion !== ver) {
        const displayMode = saved?.displayMode ?? 'overlay';
        if (displayMode !== 'dashboard') {
          changelogOpenedDeckRef.current = true;
          setMode('deck');
          void bridge.setMode('deck');
        }
        setShowChangelog(true);
      }
      if (curSnap && !sawSnapshotEvent) {
        setSnapshot(curSnap);
        if (curSnap.players[0]) setSelectedPlayer(curSnap.players[0].lookupName);
      }
    })();

    return () => {
      cancelled = true;
      unsubs.forEach((fn) => fn());
    };
  }, [inDesktop]);

  useEffect(() => {
    const localPid = telemetry?.localPrimaryId;
    const inLobby = findLocalPlayer(snapshot.players, localPid, telemetry?.localPlayerName);
    if (inLobby?.mmr && inLobby.mmr.playlists.length > 0) {
      setLocalPlayerMmr(inLobby.mmr);
      if (localPid) fetchedLocalPidRef.current = localPid;
      return;
    }
    if (!inDesktop || !localPid || fetchedLocalPidRef.current === localPid) return;
    let cancelled = false;
    fetchedLocalPidRef.current = localPid;
    void bridge
      .lookupPlayer(localPid, 'auto', settings.rapidApiKey || undefined, false)
      .then((res) => {
        if (!cancelled && res && res.playlists.length > 0) {
          setLocalPlayerMmr(res);
        } else if (!cancelled) {
          fetchedLocalPidRef.current = '';
        }
      })
      .catch(() => {
        if (!cancelled) fetchedLocalPidRef.current = '';
      });
    return () => {
      cancelled = true;
    };
  }, [
    inDesktop,
    snapshot.players,
    telemetry?.localPrimaryId,
    telemetry?.localPlayerName,
    settings.rapidApiKey,
  ]);

  useEffect(() => {
    const deckKey = (settings.hotkeys?.toggleDeck ?? DEFAULT_HOTKEYS.toggleDeck).toUpperCase();
    const onKey = (e: KeyboardEvent) => {
      if (e.defaultPrevented) return;
      const pressed = (e.code === 'Backquote' ? '`' : e.code).toUpperCase();
      if (pressed === deckKey || e.key.toUpperCase() === deckKey) {
        e.preventDefault();
        setMode((prev) => {
          const next = prev === 'hud' ? 'deck' : 'hud';
          if (inDesktop) void bridge.setMode(next);
          return next;
        });
      } else if (e.key === 'Escape' && mode === 'deck') {
        e.preventDefault();
        setMode('hud');
        void bridge.setMode('hud');
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [inDesktop, mode, settings.hotkeys?.toggleDeck]);

  const updateSettings = (patch: Partial<AppSettings>) => {
    setSettings((prev) => {
      const next = { ...prev, ...patch };
      void bridge.saveState(next);
      if ('autoScan' in patch || 'monitorIndex' in patch) {
        void bridge.setAutoScan(next.autoScan, next.monitorIndex);
      }
      if ('rapidApiKey' in patch) {
        void bridge.setApiKey(next.rapidApiKey.trim() || null);
      }
      if ('mmrApiBase' in patch) {
        void bridge.setMmrServer(next.mmrApiBase.trim() || null);
      }
      if ('opacity' in patch) {
        void bridge.setOpacity(next.opacity);
      }
      if ('showBoost' in patch && !next.showBoost) {
        clearBoostStore();
      }
      if ('hotkeys' in patch && next.hotkeys) {
        void bridge.setHotkeys(
          next.hotkeys.toggleLock,
          next.hotkeys.realign,
          next.hotkeys.toggleDeck,
        );
      }
      return next;
    });
  };

  const handleDetectHudScale = async () => {
    const res = await bridge.detectHudScale(settings.monitorIndex);
    if (res?.ok && typeof res.scale === 'number') {
      updateSettings({
        hudScaleMode: 'auto',
        hudScale: res.scale,
        hudOffsetX: 0,
        hudOffsetY: 0,
      });
    }
  };

  const openDeck = (tab: DeckTab = 'playlists') => {
    setDeckTab(tab);
    setMode('deck');
    void bridge.setMode('deck');
  };

  const backToHud = () => {
    setMode('hud');
    void bridge.setMode('hud');
  };

  const handleAdjustRecord = async (playlist: PlaylistKey, deltaW: number, deltaL: number) => {
    const updated = await bridge.adjustRecord(playlist, deltaW, deltaL);
    if (updated) {
      setSession(updated);
    } else {
      setSession((prev) => {
        const cur = prev.records[playlist] ?? { wins: 0, losses: 0, streak: 0 };
        const wins = Math.max(0, cur.wins + deltaW);
        const losses = Math.max(0, cur.losses + deltaL);
        let streak = cur.streak;
        if (deltaW > 0) streak = streak >= 0 ? streak + deltaW : deltaW;
        if (deltaL > 0) streak = streak <= 0 ? streak - deltaL : -deltaL;
        return { ...prev, records: { ...prev.records, [playlist]: { wins, losses, streak } } };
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
        recentMatches: [],
      },
    );
  };

  const handleManualLookup = async (overrideQuery?: string, overridePlat?: string) => {
    const q = (overrideQuery ?? lookupInput).trim();
    const plat = overridePlat ?? lookupPlatform;
    if (!q) return;
    setLookupLoading(true);
    setLookupResult(null);
    const res = await bridge.lookupPlayer(
      q,
      plat === 'auto' ? undefined : plat,
      settings.rapidApiKey || undefined,
      true,
    );
    setLookupLoading(false);
    setLookupResult(
      res ?? {
        lookupName: q,
        status: 'error',
        error: 'Live lookups execute inside the Windows desktop overlay.',
        playlists: [],
        fetchedAtSec: Math.floor(Date.now() / 1000),
        fromCache: false,
      },
    );
  };

  const dismissChangelog = () => {
    setShowChangelog(false);
    updateSettings({ lastSeenVersion: appVersion });
    if (changelogOpenedDeckRef.current) {
      changelogOpenedDeckRef.current = false;
      backToHud();
    }
  };

  if (mode === 'hud') {
    if (settings.displayMode === 'dashboard') {
      return (
        <>
          <DashboardView
            settings={settings}
            updateSettings={updateSettings}
            snapshot={snapshot}
            session={session}
            telemetry={telemetry}
            activePlaylist={activePlaylist}
            onOpenDeck={openDeck}
            onMinimize={() => void bridge.minimize()}
            onClose={() => void bridge.close()}
          />
          {showChangelog && (
            <ChangelogModal version={appVersion} onDismiss={dismissChangelog} />
          )}
        </>
      );
    }
    return (
      <HudWings
        inDesktop={inDesktop}
        settings={settings}
        snapshot={snapshot}
        session={session}
        telemetry={telemetry}
        activePlaylist={activePlaylist}
        scanning={scanning}
        clickThrough={clickThrough}
        onOpenDeck={openDeck}
      />
    );
  }

  return (
    <div className="relative w-screen h-screen overflow-hidden">
      {/* Keep live HUD wings & session card visible at top while adjusting HUD Scale / Opacity in F10 Deck */}
      <div className="pointer-events-none">
        <HudWings
          inDesktop={inDesktop}
          settings={settings}
          snapshot={snapshot}
          session={session}
          telemetry={telemetry}
          activePlaylist={activePlaylist}
          scanning={scanning}
          clickThrough={true}
          onOpenDeck={openDeck}
        />
      </div>

      <div className="fixed inset-0 z-20 flex items-center justify-center pt-[108px] pb-6 px-4 pointer-events-none">
        <BreakdownDeck
          inDesktop={inDesktop}
          deckTab={deckTab}
          setDeckTab={setDeckTab}
          settings={settings}
          updateSettings={updateSettings}
          snapshot={snapshot}
          session={session}
          telemetry={telemetry}
          localPlayerMmr={localPlayerMmr}
          ocrStatus={ocrStatus}
          monitors={monitors}
          activePlaylist={activePlaylist}
          selectedPlayer={selectedPlayer}
          setSelectedPlayer={setSelectedPlayer}
          clickThrough={clickThrough}
          onToggleClickThrough={() => {
            const next = !clickThrough;
            setClickThrough(next);
            void bridge.setClickThrough(next);
          }}
          onBackToHud={backToHud}
          onMinimize={() => void bridge.minimize()}
          onClose={() => void bridge.close()}
          onAdjustRecord={(pl, dw, dl) => void handleAdjustRecord(pl, dw, dl)}
          onResetSession={() => void handleResetSession()}
          onClearCache={() => void bridge.clearCache()}
          onForceScan={() => void bridge.triggerScan(settings.monitorIndex)}
          onDetectHudScale={() => void handleDetectHudScale()}
          onOpenExternal={(url) => void bridge.openExternal(url)}
          appVersion={appVersion}
          updaterStatus={updaterStatus}
          onCheckUpdates={() => void bridge.checkForUpdates()}
          onInstallUpdate={() => void bridge.installUpdate()}
          lookupInput={lookupInput}
          setLookupInput={setLookupInput}
          lookupPlatform={lookupPlatform}
          setLookupPlatform={setLookupPlatform}
          lookupLoading={lookupLoading}
          lookupResult={lookupResult}
          onManualLookup={(q, p) => void handleManualLookup(q, p)}
        />
      </div>
      {showChangelog && (
        <ChangelogModal version={appVersion} onDismiss={dismissChangelog} />
      )}
    </div>
  );
}
