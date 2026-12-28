import type { CSSProperties } from 'react';

function parseHexRgb(hex: string): [number, number, number] {
  const clean = hex.trim().replace(/^#/, '');
  if (/^[0-9a-fA-F]{6}$/.test(clean)) {
    return [
      parseInt(clean.slice(0, 2), 16),
      parseInt(clean.slice(2, 4), 16),
      parseInt(clean.slice(4, 6), 16),
    ];
  }
  return [41, 197, 255];
}

function relativeLuminance(r: number, g: number, b: number): number {
  const toLin = (c: number) => {
    const s = c / 255;
    return s <= 0.03928 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
  };
  return 0.2126 * toLin(r) + 0.7152 * toLin(g) + 0.0722 * toLin(b);
}

/**
 * Ensures any Rocket League club color (including dark black, deep navy, neon green,
 * magenta, or pure white) renders with crisp broadcast contrast on dark carbon HUD wings.
 */
export function buildClubPalette(hex: string | undefined | null, fallbackHex: string) {
  const [rawR, rawG, rawB] = parseHexRgb(hex || fallbackHex);
  const lum = relativeLuminance(rawR, rawG, rawB);

  // Lift very dark club colors (e.g. black club primary) so edge rail & MMR number remain vivid
  const lift = lum < 0.08 ? 0.55 : lum < 0.16 ? 0.3 : 0;
  const r = Math.min(255, Math.round(rawR + (255 - rawR) * lift));
  const g = Math.min(255, Math.round(rawG + (255 - rawG) * lift));
  const b = Math.min(255, Math.round(rawB + (255 - rawB) * lift));

  // Readable bright accent for MMR numbers & header label
  const textLift = lum < 0.35 ? 0.42 : 0.12;
  const tr = Math.min(255, Math.round(r + (255 - r) * textLift));
  const tg = Math.min(255, Math.round(g + (255 - g) * textLift));
  const tb = Math.min(255, Math.round(b + (255 - b) * textLift));

  return {
    rail: `rgb(${r}, ${g}, ${b})`,
    text: `rgb(${tr}, ${tg}, ${tb})`,
    tintStrong: `rgba(${r}, ${g}, ${b}, 0.30)`,
    tintMid: `rgba(${r}, ${g}, ${b}, 0.16)`,
    tintSoft: `rgba(${r}, ${g}, ${b}, 0.08)`,
    glow: `rgba(${r}, ${g}, ${b}, 0.42)`,
    border: `rgba(${r}, ${g}, ${b}, 0.52)`,
  };
}

export function buildWingSurfaceStyle(
  hex: string | undefined | null,
  side: 'left' | 'right',
): { container: CSSProperties; textColor: string; railColor: string; badgeBg: string; badgeBorder: string } {
  const fallback = side === 'left' ? '#29C5FF' : '#FF7A1A';
  const pal = buildClubPalette(hex, fallback);
  const deg = side === 'left' ? '90deg' : '270deg';

  const container: CSSProperties = {
    backgroundImage: `linear-gradient(${deg}, rgba(6, 10, 18, 0.94) 0%, rgba(10, 15, 26, 0.90) 64%, ${pal.tintStrong} 100%), url('/art/hud-banner.jpg')`,
    backgroundSize: 'cover',
    backgroundPosition: side === 'left' ? 'left center' : 'right center',
    boxShadow: `inset 0 1px 0 ${pal.glow}, 0 8px 24px rgba(0, 0, 0, 0.62)`,
    ...(side === 'left'
      ? { borderLeft: `3px solid ${pal.rail}` }
      : { borderRight: `3px solid ${pal.rail}` }),
  };

  return {
    container,
    textColor: pal.text,
    railColor: pal.rail,
    badgeBg: pal.tintMid,
    badgeBorder: pal.border,
  };
}

export function platformBadge(
  platform?: string | null,
): { code: string; label: string; shortLabel: string; cls: string } | null {
  if (!platform) return null;
  const p = platform.toLowerCase();
  if (p === 'steam') {
    return {
      code: 'STM',
      label: 'Steam',
      shortLabel: 'Steam',
      cls: 'bg-sky-500/20 text-sky-200 border-sky-400/35',
    };
  }
  if (p === 'epic') {
    return {
      code: 'EPC',
      label: 'Epic Games',
      shortLabel: 'Epic',
      cls: 'bg-slate-200/15 text-slate-100 border-slate-300/35',
    };
  }
  if (p === 'xbl' || p === 'xbox' || p === 'xboxone') {
    return {
      code: 'XBL',
      label: 'Xbox',
      shortLabel: 'Xbox',
      cls: 'bg-emerald-500/20 text-emerald-200 border-emerald-400/35',
    };
  }
  if (p === 'psn' || p === 'ps4' || p === 'ps5') {
    return {
      code: 'PSN',
      label: 'PlayStation',
      shortLabel: 'PlayStation',
      cls: 'bg-blue-500/20 text-blue-200 border-blue-400/35',
    };
  }
  if (p === 'switch' || p === 'nintendo') {
    return {
      code: 'NSW',
      label: 'Nintendo Switch',
      shortLabel: 'Switch',
      cls: 'bg-rose-500/20 text-rose-200 border-rose-400/35',
    };
  }
  return null;
}
