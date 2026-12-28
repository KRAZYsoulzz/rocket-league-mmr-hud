// @vitest-environment happy-dom
import { act } from 'react';
import { createRoot } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { PlayerBoostState, SessionMatchSummary, SessionState } from './types';
import * as playlistsMod from './playlists';
import { DEMO_BOOST, DEMO_SNAPSHOT } from './playlists';
import {
  applyBoostPayload,
  clearBoostStore,
  getPlayerBoostSnapshot,
  resetBoostStoreForTests,
  usePlayerBoost,
} from './boostStore';

type EventHandler = (payload: unknown) => void;
const mockState = vi.hoisted(() => ({
  desktop: true,
  listeners: new Map<string, EventHandler[]>(),
  callOrder: [] as string[],
  ocrStatusDelay: null as (() => Promise<void>) | null,
  lastOcrStatus: null as unknown,
  lastTelemetry: null as unknown,
  ocrStatusCalls: 0,
  systemStatusCalls: 0,
  appRenders: 0,
  hudWingsRenders: 0,
  breakdownDeckRenders: 0,
}));

function make100Matches(): SessionMatchSummary[] {
  const matches: SessionMatchSummary[] = [];
  for (let i = 0; i < 100; i++) {
    matches.push({
      matchGuid: `MATCH-${i}`,
      playlist: i % 3 === 0 ? 'ranked_2v2' : i % 3 === 1 ? 'ranked_3v3' : 'hoops',
      won: i % 2 === 0,
      myScore: 3,
      oppScore: 2,
      arena: 'Mannfield',
      overtime: i % 5 === 0,
      endedAtSec: 1700000000 + i * 300,
      mmrDelta: i % 2 === 0 ? 9 : -9,
      players: [
        {
          name: 'Soulzz',
          primaryId: 'Steam|76561198025202947|0',
          platform: 'steam',
          team: 'blue',
          isLocal: true,
          score: 500 + i,
          goals: 2,
          assists: 1,
          saves: 1,
          shots: 4,
          demos: 1,
          touches: 30,
        },
        {
          name: 'KRAZYdako',
          primaryId: 'Steam|76561198136644944|0',
          platform: 'steam',
          team: 'blue',
          isLocal: false,
          score: 420 + i,
          goals: 1,
          assists: 2,
          saves: 2,
          shots: 3,
          demos: 0,
          touches: 25,
        },
        {
          name: `RandomMate${i}`,
          primaryId: `Epic|mate${i}|0`,
          platform: 'epic',
          team: 'blue',
          isLocal: false,
          score: 300,
          goals: 0,
          assists: 1,
          saves: 1,
          shots: 2,
          demos: 0,
          touches: 15,
        },
      ],
    });
  }
  return matches;
}

const session100: SessionState = {
  startedAtSec: 1700000000,
  lastResultAtSec: 1700030000,
  records: {
    ranked_2v2: { wins: 20, losses: 14, streak: 2, mmrDelta: 45 },
    ranked_3v3: { wins: 18, losses: 15, streak: -1, mmrDelta: 12 },
    hoops: { wins: 17, losses: 16, streak: 1, mmrDelta: 8 },
  },
  recentMatches: make100Matches(),
};

vi.mock('../components/BreakdownDeck', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../components/BreakdownDeck')>();
  return {
    ...actual,
    BreakdownDeck: (props: Parameters<typeof actual.BreakdownDeck>[0]) => {
      mockState.breakdownDeckRenders += 1;
      mockState.lastOcrStatus = props.ocrStatus;
      mockState.lastTelemetry = props.telemetry;
      return actual.BreakdownDeck(props);
    },
  };
});

vi.mock('../components/HudWings', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../components/HudWings')>();
  return {
    ...actual,
    HudWings: (props: Parameters<typeof actual.HudWings>[0]) => {
      mockState.hudWingsRenders += 1;
      return actual.HudWings(props);
    },
  };
});

vi.mock('../App', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../App')>();
  return {
    ...actual,
    default: () => {
      mockState.appRenders += 1;
      return actual.default();
    },
  };
});

vi.mock('./tauriBridge', () => ({
  isTauri: () => mockState.desktop,
  listenSafe: async (event: string, handler: EventHandler) => {
    mockState.callOrder.push(`listen:${event}`);
    const arr = mockState.listeners.get(event) ?? [];
    arr.push(handler);
    mockState.listeners.set(event, arr);
    return () => {
      const list = mockState.listeners.get(event);
      if (list) {
        const idx = list.indexOf(handler);
        if (idx >= 0) list.splice(idx, 1);
      }
    };
  },
  bridge: {
    loadState: async () => ({ showBoost: true, lastSeenVersion: '0.1.22' }),
    saveState: async () => true,
    setMode: async () => {},
    setClickThrough: async () => true,
    setOpacity: async () => 1,
    minimize: async () => {},
    close: async () => {},
    listMonitors: async () => [],
    ocrStatus: async () => {
      mockState.callOrder.push('fetch:ocrStatus');
      mockState.ocrStatusCalls += 1;
      if (mockState.ocrStatusDelay) {
        await mockState.ocrStatusDelay();
      }
      return { ready: false, loading: true, initMs: 0, engine: 'rust_ort_paddle' };
    },
    getSystemStatus: async () => {
      mockState.callOrder.push('fetch:getSystemStatus');
      mockState.systemStatusCalls += 1;
      return {
        statsApi: {
          iniFound: true,
          enabledInIni: true,
          configuredPort: 49122,
          connected: true,
          inMatch: true,
        },
        localPlayerName: 'Soulzz',
        localPrimaryId: 'Steam|76561198025202947|0',
        activeSource: 'stats_api',
        rlRunning: true,
        rlMonitorLabel: 'Monitor 1',
      };
    },
    getSnapshot: async () => DEMO_SNAPSHOT,
    getSession: async () => session100,
    getAppVersion: async () => '0.1.22',
    setAutoScan: async () => ({ ok: true, autoScan: true, monitorLabel: 'Monitor 1' }),
    triggerScan: async () => ({ ok: true }),
    detectHudScale: async () => ({ ok: true, scale: 1 }),
    setApiKey: async () => ({ ok: true }),
    setMmrServer: async () => ({ ok: true }),
    setHotkeys: async () => true,
    setHotkeysPaused: async () => true,
    lookupPlayer: async () => null,
    clearCache: async () => ({ ok: true }),
    recordResult: async () => session100,
    adjustRecord: async () => session100,
    resetSession: async () => session100,
    openExternal: async () => ({ ok: true }),
    checkForUpdates: async () => ({ ok: true }),
    installUpdate: async () => {},
  },
}));

const emitMockEvent = (event: string, payload: unknown) => {
  const handlers = mockState.listeners.get(event) ?? [];
  handlers.forEach((h) => h(payload));
};

describe('boostStore & render isolation', () => {
  beforeEach(() => {
    (globalThis as unknown as { IS_REACT_ACT_ENVIRONMENT: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
    mockState.desktop = true;
    mockState.listeners.clear();
    mockState.callOrder = [];
    mockState.ocrStatusDelay = null;
    mockState.lastOcrStatus = null;
    mockState.lastTelemetry = null;
    mockState.ocrStatusCalls = 0;
    mockState.systemStatusCalls = 0;
    mockState.appRenders = 0;
    mockState.hudWingsRenders = 0;
    mockState.breakdownDeckRenders = 0;
    resetBoostStoreForTests();
  });

  afterEach(() => {
    vi.restoreAllMocks();
    resetBoostStoreForTests();
  });

  it('maintains stable references for unchanged players and serves DEMO_BOOST in browser preview', () => {
    const p1 = 'steam|76561198025202947|0';
    const p2 = 'steam|76561198136644944|0';

    applyBoostPayload({
      [p1]: { boost: 50, boosting: true, demolished: false },
      [p2]: { boost: 44, boosting: false, demolished: false },
    });
    const refP1First = getPlayerBoostSnapshot(p1);
    const refP2First = getPlayerBoostSnapshot(p2);

    // Update only p1; p2 gets a new object with identical field values
    applyBoostPayload({
      [p1]: { boost: 40, boosting: true, demolished: false },
      [p2]: { boost: 44, boosting: false, demolished: false },
    });
    expect(getPlayerBoostSnapshot(p1)).not.toBe(refP1First);
    expect(getPlayerBoostSnapshot(p1)?.boost).toBe(40);
    expect(getPlayerBoostSnapshot(p2)).toBe(refP2First);

    clearBoostStore();
    expect(getPlayerBoostSnapshot(p1)).toBeUndefined();
    expect(getPlayerBoostSnapshot(p2)).toBeUndefined();

    // Browser preview mode serves DEMO_BOOST directly
    mockState.desktop = false;
    expect(getPlayerBoostSnapshot(p1)).toBe(DEMO_BOOST[p1]);
    expect(getPlayerBoostSnapshot(p2)).toBe(DEMO_BOOST[p2]);
  });

  it('re-renders only the updated player leaf component while keeping App, HudWings, BreakdownDeck, and aggregateSquadSessionStats idle across 100 boost ticks', async () => {
    const aggSpy = vi.spyOn(playlistsMod, 'aggregateSquadSessionStats');
    const { default: App } = await import('../App');

    let p1LeafRenders = 0;
    let p2LeafRenders = 0;
    function LeafProbe({ primaryId, onRender }: { primaryId: string; onRender: () => void }) {
      onRender();
      const b = usePlayerBoost(primaryId, true);
      return <span data-probe={primaryId}>{b?.boost ?? 'none'}</span>;
    }

    const container = document.createElement('div');
    document.body.appendChild(container);
    const root = createRoot(container);

    await act(async () => {
      root.render(
        <>
          <App />
          <LeafProbe
            primaryId="Steam|76561198025202947|0"
            onRender={() => {
              p1LeafRenders += 1;
            }}
          />
          <LeafProbe
            primaryId="Steam|76561198136644944|0"
            onRender={() => {
              p2LeafRenders += 1;
            }}
          />
        </>,
      );
    });

    // Open BreakdownDeck (F10) so both HudWings and BreakdownDeck are mounted with 100 matches
    await act(async () => {
      emitMockEvent('hud:mode-changed', 'deck');
    });

    // Seed initial boost for both players
    await act(async () => {
      emitMockEvent('rl:boost-update', {
        players: {
          'steam|76561198025202947|0': { boost: 100, boosting: false, demolished: false },
          'steam|76561198136644944|0': { boost: 44, boosting: false, demolished: false },
        },
      });
    });

    const appRendersBefore = mockState.appRenders;
    const hudRendersBefore = mockState.hudWingsRenders;
    const deckRendersBefore = mockState.breakdownDeckRenders;
    const aggCallsBefore = aggSpy.mock.calls.length;
    const p1RendersBefore = p1LeafRenders;
    const p2RendersBefore = p2LeafRenders;
    expect(aggCallsBefore).toBe(1);

    // Simulate 100 rapid rl:boost-update payloads changing ONLY player 1
    for (let i = 1; i <= 100; i++) {
      const payload: { players: Record<string, PlayerBoostState> } = {
        players: {
          'steam|76561198025202947|0': { boost: i % 101, boosting: i % 2 === 0, demolished: false },
          'steam|76561198136644944|0': { boost: 44, boosting: false, demolished: false },
        },
      };
      await act(async () => {
        emitMockEvent('rl:boost-update', payload);
      });
    }

    // App, HudWings, and BreakdownDeck executed 0 re-renders during the 100 boost ticks
    expect(mockState.appRenders).toBe(appRendersBefore);
    expect(mockState.hudWingsRenders).toBe(hudRendersBefore);
    expect(mockState.breakdownDeckRenders).toBe(deckRendersBefore);
    expect(aggSpy.mock.calls.length).toBe(1);

    // Only player 1's leaf component re-rendered; player 2 stayed completely idle
    expect(p1LeafRenders - p1RendersBefore).toBe(100);
    expect(p2LeafRenders - p2RendersBefore).toBe(0);

    // Verify DOM reflects latest boost value for player 1
    const probeP1 = container.querySelector('[data-probe="Steam|76561198025202947|0"]');
    expect(probeP1?.textContent).toBe('100');

    // Verify rl:ocr-status push updates OCR status without 3-second polling
    expect(mockState.ocrStatusCalls).toBe(1);
    expect(mockState.systemStatusCalls).toBe(1);
    await act(async () => {
      emitMockEvent('rl:ocr-status', {
        ready: true,
        loading: false,
        initMs: 312,
        engine: 'rust_ort_paddle',
      });
    });
    expect(mockState.ocrStatusCalls).toBe(1);
    expect(mockState.systemStatusCalls).toBe(1);

    // Allow BreakdownDeck's 120ms framer-motion enter animation to settle before unmount
    await new Promise((r) => setTimeout(r, 160));
    await act(async () => {
      root.unmount();
    });
    container.remove();
  });

  it('micro-benchmark: 140 simulated boost ticks (10s at 14 Hz) with 100 matches in BreakdownDeck', async () => {
    const { default: App } = await import('../App');
    const container = document.createElement('div');
    document.body.appendChild(container);
    const root = createRoot(container);

    await act(async () => {
      root.render(<App />);
    });
    await act(async () => {
      emitMockEvent('hud:mode-changed', 'deck');
    });

    const t0 = performance.now();
    for (let i = 0; i < 140; i++) {
      const payload: { players: Record<string, PlayerBoostState> } = {
        players: {
          'steam|76561198025202947|0': { boost: i % 101, boosting: i % 2 === 0, demolished: false },
          'steam|76561198136644944|0': { boost: 44, boosting: false, demolished: false },
        },
      };
      await act(async () => {
        emitMockEvent('rl:boost-update', payload);
      });
    }
    const elapsedMs = performance.now() - t0;
    console.log(`POST_FIX_140_TICKS_MS=${elapsedMs.toFixed(2)}`);

    // Allow BreakdownDeck's 120ms framer-motion enter animation to settle before unmount
    await new Promise((r) => setTimeout(r, 160));
    await act(async () => {
      root.unmount();
    });
    container.remove();

    // Baseline was ~2264 ms; post-fix should be well under 500 ms
    expect(elapsedMs).toBeLessThan(500);
  });

  it('registers rl:ocr-status and rl:system-status listeners before initial fetches and does not clobber in-flight push events', async () => {
    let releaseOcrFetch!: () => void;
    mockState.ocrStatusDelay = () =>
      new Promise<void>((resolve) => {
        releaseOcrFetch = resolve;
      });

    const { default: App } = await import('../App');
    const container = document.createElement('div');
    document.body.appendChild(container);
    const root = createRoot(container);

    await act(async () => {
      root.render(<App />);
    });

    // Listeners must already be attached before fetch:ocrStatus / fetch:getSystemStatus run
    const listenOcrIdx = mockState.callOrder.indexOf('listen:rl:ocr-status');
    const fetchOcrIdx = mockState.callOrder.indexOf('fetch:ocrStatus');
    const listenSysIdx = mockState.callOrder.indexOf('listen:rl:system-status');
    const fetchSysIdx = mockState.callOrder.indexOf('fetch:getSystemStatus');
    expect(listenOcrIdx).toBeGreaterThanOrEqual(0);
    expect(fetchOcrIdx).toBeGreaterThan(listenOcrIdx);
    expect(listenSysIdx).toBeGreaterThanOrEqual(0);
    expect(fetchSysIdx).toBeGreaterThan(listenSysIdx);

    // Emit one-shot ready event WHILE initial bridge.ocrStatus() (loading: true) is still pending
    await act(async () => {
      emitMockEvent('hud:mode-changed', 'deck');
      emitMockEvent('rl:ocr-status', {
        ready: true,
        loading: false,
        initMs: 245,
        engine: 'rust_ort_paddle',
      });
    });

    // Now release the stale initial ocrStatus() response ({ ready: false, loading: true })
    await act(async () => {
      releaseOcrFetch();
      await Promise.resolve();
    });

    // Live push event must NOT be overwritten back to loading: true
    expect(mockState.lastOcrStatus).toEqual({
      ready: true,
      loading: false,
      initMs: 245,
      engine: 'rust_ort_paddle',
    });

    await new Promise((r) => setTimeout(r, 160));
    await act(async () => {
      root.unmount();
    });
    container.remove();
  });
});
