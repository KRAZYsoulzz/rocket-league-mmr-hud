import { describe, expect, it } from 'vitest';
import { buildClubPalette, platformBadge } from './colors';
import {
  DEMO_SESSION,
  DEMO_SNAPSHOT,
  aggregateSquadSessionStats,
  averageTeamMmr,
  formatArenaName,
  formatShortTier,
  getRatingForPlaylist,
  rankEmblemSrc,
  sessionOverallStreak,
  totalSessionMmrDelta,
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
    expect(totalSessionMmrDelta(DEMO_SESSION)).toBe(33);
    expect(sessionOverallStreak(DEMO_SESSION)).toBe(3);
    const allSquad = aggregateSquadSessionStats(DEMO_SESSION.recentMatches, 'all');
    expect(allSquad.length).toBe(2);
    expect(allSquad[0].name).toBe('Soulzz');
    expect(allSquad[0].games).toBe(3);
    expect(allSquad[0].goals).toBe(8);
    expect(allSquad[1].name).toBe('KRAZYdako');
    expect(allSquad[1].assists).toBe(7);
    const doublesSquad = aggregateSquadSessionStats(DEMO_SESSION.recentMatches, 'ranked_2v2');
    expect(doublesSquad[0].games).toBe(2);
    expect(doublesSquad[0].goals).toBe(5);
    expect(doublesSquad[1].demos).toBe(2);
    expect(
      sessionOverallStreak({
        startedAtSec: 0,
        lastResultAtSec: 0,
        records: {},
        recentMatches: [
          { playlist: 'ranked_2v2', won: false, overtime: false, endedAtSec: 3 },
          { playlist: 'ranked_1v1', won: false, overtime: false, endedAtSec: 2 },
          { playlist: 'ranked_2v2', won: true, overtime: false, endedAtSec: 1 },
        ],
      }),
    ).toBe(-2);
    expect(rankEmblemSrc('Champion II')).toBe('/art/ranks/champion-2.png');
    expect(rankEmblemSrc('Champion I')).toBe('/art/ranks/champion-1.png');
    expect(rankEmblemSrc('Diamond III')).toBe('/art/ranks/diamond-3.png');
    expect(rankEmblemSrc('Grand Champion I')).toBe('/art/ranks/grand-champion-1.png');
    expect(rankEmblemSrc('Grand Champion III')).toBe('/art/ranks/grand-champion-3.png');
    expect(rankEmblemSrc('Supersonic Legend')).toBe('/art/ranks/supersonic-legend.png');
    expect(rankEmblemSrc('Unranked')).toBe('/art/ranks/unranked.png');
    expect(rankEmblemSrc(undefined)).toBe('/art/ranks/unranked.png');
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

  it('formats internal Rocket League arena codes into clean map names', () => {
    expect(formatArenaName('cs_day_p')).toBe('Champions Field (Day)');
    expect(formatArenaName('mall_day_p')).toBe('Boostfield Mall');
    expect(formatArenaName('Park_P')).toBe('Beckwith Park');
    expect(formatArenaName('Park_Snowy_P')).toBe('Beckwith Park (Snowy)');
    expect(formatArenaName('TrainStation_Dawn_P')).toBe('Urban Central (Dawn)');
    expect(formatArenaName('EuroStadium_Rainy_P')).toBe('Mannfield (Stormy)');
    expect(formatArenaName('CHN_Stadium_Day_P')).toBe('Forbidden Temple (Day)');
    expect(formatArenaName('FF_Dusk_P')).toBe('Estadio Vida (Dusk)');
    expect(formatArenaName('UF_Day_P')).toBe('Futura Garden');
    expect(formatArenaName('NeoTokyo_Standard_P')).toBe('Neo Tokyo');
    expect(formatArenaName('Wasteland_GRS_P')).toBe('Wasteland (Pitched)');
    expect(formatArenaName('EuroStadium_P')).toBe('Mannfield');
    expect(formatArenaName('street_p')).toBe('Sovereign Heights');
    expect(formatArenaName('future_custom_map_p')).toBe('Future Custom Map');
  });
});
