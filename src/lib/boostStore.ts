import { useCallback, useSyncExternalStore } from 'react';
import { DEMO_BOOST } from './playlists';
import { isTauri, listenSafe } from './tauriBridge';
import type { PlayerBoostState } from './types';

const NOOP_UNSUB = () => {};

const boostByPid = new Map<string, PlayerBoostState>();
const listenersByPid = new Map<string, Set<() => void>>();

let totalSubscribers = 0;
let listenerGeneration = 0;
let listenerAttached = false;
let activeUnlisten: (() => void) | null = null;

function isSameBoost(a: PlayerBoostState | undefined, b: PlayerBoostState): boolean {
  return (
    a !== undefined &&
    a.boost === b.boost &&
    a.boosting === b.boosting &&
    a.demolished === b.demolished
  );
}

function notifyKeys(keys: Iterable<string>): void {
  for (const key of keys) {
    const subs = listenersByPid.get(key);
    if (!subs || subs.size === 0) continue;
    for (const listener of subs) {
      listener();
    }
  }
}

export function applyBoostPayload(players: Record<string, PlayerBoostState> | null | undefined): void {
  const incoming = players ?? {};
  const normalizedIncoming = new Map<string, PlayerBoostState>();
  for (const [rawKey, state] of Object.entries(incoming)) {
    if (!rawKey || !state) continue;
    normalizedIncoming.set(rawKey.toLowerCase(), state);
  }

  const changedKeys: string[] = [];

  for (const existingKey of Array.from(boostByPid.keys())) {
    if (!normalizedIncoming.has(existingKey)) {
      boostByPid.delete(existingKey);
      changedKeys.push(existingKey);
    }
  }

  for (const [key, nextState] of normalizedIncoming.entries()) {
    const prevState = boostByPid.get(key);
    if (!isSameBoost(prevState, nextState)) {
      boostByPid.set(key, nextState);
      changedKeys.push(key);
    }
  }

  if (changedKeys.length > 0) {
    notifyKeys(changedKeys);
  }
}

export function clearBoostStore(): void {
  if (boostByPid.size === 0) return;
  const clearedKeys = Array.from(boostByPid.keys());
  boostByPid.clear();
  notifyKeys(clearedKeys);
}

export function ensureBoostListener(): () => void {
  if (!isTauri()) return NOOP_UNSUB;
  if (!listenerAttached) {
    listenerAttached = true;
    const gen = ++listenerGeneration;
    void listenSafe<{ players?: Record<string, PlayerBoostState> }>('rl:boost-update', (payload) => {
      applyBoostPayload(payload?.players);
    }).then((unlisten) => {
      if (gen !== listenerGeneration || !listenerAttached) {
        unlisten();
      } else {
        activeUnlisten = unlisten;
      }
    });
  }
  return () => {
    if (totalSubscribers === 0) {
      teardownBoostListener();
    }
  };
}

function teardownBoostListener(): void {
  listenerGeneration += 1;
  listenerAttached = false;
  if (activeUnlisten) {
    const fn = activeUnlisten;
    activeUnlisten = null;
    fn();
  }
}

function subscribePlayer(normalizedId: string, listener: () => void): () => void {
  let subs = listenersByPid.get(normalizedId);
  if (!subs) {
    subs = new Set();
    listenersByPid.set(normalizedId, subs);
  }
  subs.add(listener);
  totalSubscribers += 1;

  if (isTauri()) {
    ensureBoostListener();
  }

  return () => {
    const current = listenersByPid.get(normalizedId);
    if (current) {
      current.delete(listener);
      if (current.size === 0) {
        listenersByPid.delete(normalizedId);
      }
    }
    totalSubscribers = Math.max(0, totalSubscribers - 1);
    if (totalSubscribers === 0) {
      teardownBoostListener();
    }
  };
}

export function getPlayerBoostSnapshot(normalizedId: string): PlayerBoostState | undefined {
  if (!isTauri()) {
    return DEMO_BOOST[normalizedId];
  }
  return boostByPid.get(normalizedId);
}

export function usePlayerBoost(
  primaryId: string | null | undefined,
  enabled = true,
): PlayerBoostState | undefined {
  const normalizedId = enabled && primaryId ? primaryId.toLowerCase() : null;

  const subscribe = useCallback(
    (onStoreChange: () => void) => {
      if (!normalizedId) return NOOP_UNSUB;
      return subscribePlayer(normalizedId, onStoreChange);
    },
    [normalizedId],
  );

  const getSnapshot = useCallback((): PlayerBoostState | undefined => {
    if (!normalizedId) return undefined;
    return getPlayerBoostSnapshot(normalizedId);
  }, [normalizedId]);

  return useSyncExternalStore(subscribe, getSnapshot, getSnapshot);
}

export function resetBoostStoreForTests(): void {
  teardownBoostListener();
  listenersByPid.clear();
  boostByPid.clear();
  totalSubscribers = 0;
}
