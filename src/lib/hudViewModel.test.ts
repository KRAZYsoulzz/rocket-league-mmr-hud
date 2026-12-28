import { describe, expect, it } from 'vitest';
import { platformBadge } from './colors';
import {
  COMP_PLAYLIST_OPTIONS,
  DEFAULT_HOTKEYS,
  findLocalPlayer,
  formatBoostDisplay,
  resolveSessionDisplay,
  resolveSpecialModePlaylists,
} from './hudViewModel';
import { DEMO_SESSION, DEMO_SNAPSHOT } from './playlists';
import type { PlayerBoostState, SessionState } from './types';

describe('hudViewModel helpers', () => {
  it('exports default hotkeys and competitive playlist options', () => {
    expect(DEFAULT_HOTKEYS).toEqual({
      toggleDeck: 'F10',
      toggleLock: 'F8',
      realign: 'F9',
    });
    expect(COMP_PLAYLIST_OPTIONS).toEqual([
      { key: 'ranked_1v1', label: '1v1' },
      { key: 'ranked_2v2', label: '2v2' },
      { key: 'ranked_3v3', label: '3v3' },
    ]);
  });

  it('finds local player by primaryId or lookupName case-insensitively', () => {
    expect(
      findLocalPlayer(DEMO_SNAPSHOT.players, 'steam|76561198025202947|0', null)?.lookupName,
    ).toBe('Soulzz');
    expect(findLocalPlayer(DEMO_SNAPSHOT.players, null, 'krazydako')?.lookupName).toBe(
      'KRAZYdako',
    );
    expect(findLocalPlayer(DEMO_SNAPSHOT.players, 'unknown|1|0', 'nobody')).toBeUndefined();
    expect(findLocalPlayer(DEMO_SNAPSHOT.players, null, null)).toBeUndefined();
  });

  describe('resolveSessionDisplay', () => {
    it('uses activePlaylist when in a lobby or when playlistOverride is set', () => {
      const inLobby = resolveSessionDisplay({
        session: DEMO_SESSION,
        activePlaylist: 'hoops',
        hasLobby: true,
        playlistOverride: 'auto',
      });
      expect(inLobby.lastPlayedPlaylist).toBe('ranked_2v2');
      expect(inLobby.displayPlaylist).toBe('hoops');
      expect(inLobby.displayRecord).toEqual(DEMO_SESSION.records.hoops);
      expect(inLobby.activeWinPct).toBe(100);

      const overridden = resolveSessionDisplay({
        session: DEMO_SESSION,
        activePlaylist: 'ranked_3v3',
        hasLobby: false,
        playlistOverride: 'ranked_3v3',
      });
      expect(overridden.displayPlaylist).toBe('ranked_3v3');
      expect(overridden.displayRecord).toEqual(DEMO_SESSION.records.ranked_3v3);
      expect(overridden.activeWinPct).toBe(50);
    });

    it('falls back to recentMatches[0], then first non-empty record, then overall totals', () => {
      const idleRecent = resolveSessionDisplay({
        session: DEMO_SESSION,
        activePlaylist: 'unknown',
        hasLobby: false,
        playlistOverride: 'auto',
      });
      expect(idleRecent.lastPlayedPlaylist).toBe('ranked_2v2');
      expect(idleRecent.displayPlaylist).toBe('ranked_2v2');
      expect(idleRecent.displayRecord.wins).toBe(4);
      expect(idleRecent.displayRecord.losses).toBe(2);
      expect(idleRecent.activeWinPct).toBe(67);

      const recordOnlySession: SessionState = {
        startedAtSec: 0,
        lastResultAtSec: 0,
        records: {
          unknown: { wins: 2, losses: 1, streak: 1 },
          ranked_1v1: { wins: 0, losses: 0, streak: 0 },
          dropshot: { wins: 3, losses: 1, streak: 2, mmrDelta: 19 },
        },
        recentMatches: [],
      };
      const fromRecords = resolveSessionDisplay({
        session: recordOnlySession,
        activePlaylist: 'unknown',
        hasLobby: false,
        playlistOverride: 'auto',
      });
      expect(fromRecords.lastPlayedPlaylist).toBe('dropshot');
      expect(fromRecords.displayPlaylist).toBe('dropshot');
      expect(fromRecords.activeWinPct).toBe(75);

      const emptySession: SessionState = {
        startedAtSec: 0,
        lastResultAtSec: 0,
        records: {},
        recentMatches: [],
      };
      const overall = resolveSessionDisplay({
        session: emptySession,
        activePlaylist: 'unknown',
        hasLobby: false,
        playlistOverride: 'auto',
      });
      expect(overall.lastPlayedPlaylist).toBeNull();
      expect(overall.displayPlaylist).toBeNull();
      expect(overall.displayRecord).toEqual({ wins: 0, losses: 0, streak: 0, mmrDelta: 0 });
      expect(overall.activeWinPct).toBeNull();
    });

    it('returns zeroed record when activePlaylist has no recorded games yet', () => {
      const res = resolveSessionDisplay({
        session: DEMO_SESSION,
        activePlaylist: 'rumble',
        hasLobby: true,
        playlistOverride: 'auto',
      });
      expect(res.displayPlaylist).toBe('rumble');
      expect(res.displayRecord).toEqual({ wins: 0, losses: 0, streak: 0, mmrDelta: 0 });
      expect(res.activeWinPct).toBeNull();
    });
  });

  describe('resolveSpecialModePlaylists', () => {
    it('shows overlay side pills only in special modes while dashboard extraColumns appear whenever enabled', () => {
      const rankedAlongside = resolveSpecialModePlaylists('ranked_2v2', 'alongside', [
        'ranked_1v1',
        'ranked_2v2',
        'ranked_3v3',
      ]);
      expect(rankedAlongside.isSpecialMode).toBe(false);
      expect(rankedAlongside.useCompReplace).toBe(false);
      expect(rankedAlongside.primaryDisplayPlaylist).toBe('ranked_2v2');
      expect(rankedAlongside.sidePillPlaylists).toEqual([]);
      expect(rankedAlongside.extraColumns).toEqual(['ranked_1v1', 'ranked_3v3']);

      const casualAlongside = resolveSpecialModePlaylists('casual', 'alongside', [
        'ranked_2v2',
        'ranked_3v3',
      ]);
      expect(casualAlongside.isSpecialMode).toBe(true);
      expect(casualAlongside.useCompReplace).toBe(false);
      expect(casualAlongside.primaryDisplayPlaylist).toBe('casual');
      expect(casualAlongside.sidePillPlaylists).toEqual(['ranked_2v2', 'ranked_3v3']);
      expect(casualAlongside.extraColumns).toEqual(['ranked_2v2', 'ranked_3v3']);
    });

    it('replaces primary playlist in special modes when set to replace', () => {
      const hoopsReplace = resolveSpecialModePlaylists('hoops', 'replace', [
        'ranked_2v2',
        'ranked_3v3',
        'casual',
      ]);
      expect(hoopsReplace.isSpecialMode).toBe(true);
      expect(hoopsReplace.selectedCompPlaylists).toEqual(['ranked_2v2', 'ranked_3v3']);
      expect(hoopsReplace.useCompReplace).toBe(true);
      expect(hoopsReplace.primaryDisplayPlaylist).toBe('ranked_2v2');
      expect(hoopsReplace.sidePillPlaylists).toEqual(['ranked_3v3']);
      expect(hoopsReplace.extraColumns).toEqual(['ranked_3v3']);
    });

    it('returns empty pills and columns when display mode is off', () => {
      const offMode = resolveSpecialModePlaylists('rumble', 'off', ['ranked_2v2', 'ranked_3v3']);
      expect(offMode.isSpecialMode).toBe(true);
      expect(offMode.useCompReplace).toBe(false);
      expect(offMode.primaryDisplayPlaylist).toBe('rumble');
      expect(offMode.sidePillPlaylists).toEqual([]);
      expect(offMode.extraColumns).toEqual([]);
    });
  });

  describe('formatBoostDisplay', () => {
    const boostMap: Record<string, PlayerBoostState> = {
      'steam|1|0': { boost: 135, boosting: true, demolished: false },
      'steam|2|0': { boost: -12, boosting: false, demolished: false },
      'steam|3|0': { boost: 55, boosting: false, demolished: true },
      'steam|4|0': { boost: 42, boosting: false, demolished: false },
    };

    it('returns null when disabled, missing primaryId, or absent from map', () => {
      expect(formatBoostDisplay(boostMap, 'Steam|1|0', false)).toBeNull();
      expect(formatBoostDisplay(boostMap, null, true)).toBeNull();
      expect(formatBoostDisplay(boostMap, 'Steam|999|0', true)).toBeNull();
    });

    it('clamps boost to 0..100 and applies overlay boosting glow only when requested', () => {
      const highOverlay = formatBoostDisplay(boostMap, 'Steam|1|0', true, { boostingGlow: true });
      expect(highOverlay?.pct).toBe(100);
      expect(highOverlay?.widthPct).toBe(100);
      expect(highOverlay?.label).toBe('100');
      expect(highOverlay?.title).toBe('Live boost: 100');
      expect(highOverlay?.textClass).toBe('text-amber-200');
      expect(highOverlay?.barClass).toContain('shadow-[0_0_8px_rgba(251,191,36,0.75)]');

      const highDash = formatBoostDisplay(boostMap, 'Steam|1|0', true);
      expect(highDash?.barClass).toBe(
        'bg-gradient-to-r from-orange-500 via-amber-300 to-yellow-100',
      );

      const low = formatBoostDisplay(boostMap, 'Steam|2|0', true);
      expect(low?.pct).toBe(0);
      expect(low?.label).toBe('0');
      expect(low?.textClass).toBe('text-rose-300');
      expect(low?.barClass).toBe('bg-gradient-to-r from-rose-500 to-amber-500');

      const mid = formatBoostDisplay(boostMap, 'Steam|4|0', true);
      expect(mid?.pct).toBe(42);
      expect(mid?.textClass).toBe('text-amber-300/95');
      expect(mid?.barClass).toBe('bg-gradient-to-r from-orange-500 via-amber-400 to-yellow-200');
    });

    it('formats demolished players as KO with 0 width', () => {
      const demo = formatBoostDisplay(boostMap, 'Steam|3|0', true, { boostingGlow: true });
      expect(demo?.label).toBe('KO');
      expect(demo?.widthPct).toBe(0);
      expect(demo?.title).toBe('Live boost: Demolished');
      expect(demo?.textClass).toBe('text-rose-400');
      expect(demo?.barClass).toBe('bg-rose-500/50');
    });
  });

  describe('platformBadge shortLabel', () => {
    it('returns expected shortLabel values for every supported platform', () => {
      expect(platformBadge('steam')?.shortLabel).toBe('Steam');
      expect(platformBadge('epic')?.shortLabel).toBe('Epic');
      expect(platformBadge('xbl')?.shortLabel).toBe('Xbox');
      expect(platformBadge('xboxone')?.shortLabel).toBe('Xbox');
      expect(platformBadge('psn')?.shortLabel).toBe('PlayStation');
      expect(platformBadge('ps5')?.shortLabel).toBe('PlayStation');
      expect(platformBadge('switch')?.shortLabel).toBe('Switch');
      expect(platformBadge('nintendo')?.shortLabel).toBe('Switch');
      expect(platformBadge('unknown')).toBeNull();
      expect(platformBadge(undefined)).toBeNull();
    });
  });
});
