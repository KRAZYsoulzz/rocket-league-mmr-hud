import { describe, expect, it } from 'vitest';
import {
  DEMO_SNAPSHOT,
  averageTeamMmr,
  formatShortTier,
  getRatingForPlaylist,
} from './playlists';

describe('playlist helpers', () => {
  it('picks exact active playlist rating and falls back cleanly', () => {
    const gage = DEMO_SNAPSHOT.players[0].mmr?.playlists;
    expect(getRatingForPlaylist(gage, 'hoops')?.rating).toBe(964);
    expect(getRatingForPlaylist(gage, 'snow_day')?.key).toBe('ranked_2v2');
  });

  it('formats short rank tiers and averages teams accurately', () => {
    expect(formatShortTier('Champion II', 'Division III')).toBe('CII d3');
    expect(formatShortTier('Grand Champion I', 'Division II')).toBe('GCI d2');
    expect(formatShortTier('Supersonic Legend')).toBe('SSL');
    expect(averageTeamMmr(DEMO_SNAPSHOT.players, 'blue', 'ranked_2v2')).toBe(1207);
    expect(averageTeamMmr(DEMO_SNAPSHOT.players, 'orange', 'ranked_2v2')).toBe(1224);
  });
});
