import { describe, expect, it } from 'vitest';
import { buildClubPalette, platformBadge } from './colors';
import {
  DEMO_SESSION,
  DEMO_SNAPSHOT,
  averageTeamMmr,
  formatShortTier,
  getRatingForPlaylist,
  totalSessionTotals,
} from './playlists';

describe('playlist & color helpers', () => {
  it('picks exact active playlist rating and falls back cleanly', () => {
    const soulzz = DEMO_SNAPSHOT.players[0].mmr?.playlists;
    expect(getRatingForPlaylist(soulzz, 'hoops')?.rating).toBe(697);
    expect(getRatingForPlaylist(soulzz, 'ranked_2v2')?.rating).toBe(1208);

    const rival = DEMO_SNAPSHOT.players[2].mmr?.playlists;
    expect(getRatingForPlaylist(rival, 'snow_day')?.key).toBe('ranked_2v2');
  });

  it('formats short rank tiers, averages teams, and totals session accurately', () => {
    expect(formatShortTier('Champion II', 'Division III')).toBe('C2 d3');
    expect(formatShortTier('Grand Champion I', 'Division II')).toBe('GC1 d2');
    expect(formatShortTier('Supersonic Legend')).toBe('SSL');
    expect(averageTeamMmr(DEMO_SNAPSHOT.players, 'blue', 'ranked_2v2')).toBe(1229);
    expect(averageTeamMmr(DEMO_SNAPSHOT.players, 'orange', 'ranked_2v2')).toBe(1450);
    expect(totalSessionTotals(DEMO_SESSION)).toEqual({ wins: 7, losses: 3 });
  });

  it('keeps dark and custom club colors readable and maps platform badges', () => {
    const darkClub = buildClubPalette('#080808', '#29C5FF');
    expect(darkClub.text).not.toBe('rgb(8, 8, 8)');
    const neonClub = buildClubPalette('#F34AEF', '#FF7A1A');
    expect(neonClub.rail).toBe('rgb(243, 74, 239)');
    expect(platformBadge('steam')?.code).toBe('STM');
    expect(platformBadge('epic')?.code).toBe('EPC');
    expect(platformBadge('xbl')?.code).toBe('XBL');
    expect(platformBadge('psn')?.code).toBe('PSN');
  });
});
