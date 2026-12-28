import type { ReactNode } from 'react';
import { Minus, Radio, UserCheck, X } from 'lucide-react';
import { formatArenaName, playlistLabel } from '../lib/playlists';
import type { PlaylistKey } from '../lib/types';

interface AppHeaderProps {
  statsConnected: boolean;
  connectedLabel: string;
  standbyLabel: string;
  localName?: string | null;
  activePlaylist: PlaylistKey;
  arena?: string | null;
  subtitleSuffix?: string | null;
  variant?: 'dashboard' | 'deck';
  actions?: ReactNode;
  onMinimize: () => void;
  onClose: () => void;
  closeTitle?: string;
}

export function AppHeader({
  statsConnected,
  connectedLabel,
  standbyLabel,
  localName,
  activePlaylist,
  arena,
  subtitleSuffix,
  variant = 'dashboard',
  actions,
  onMinimize,
  onClose,
  closeTitle = 'Close',
}: AppHeaderProps) {
  const isDashboard = variant === 'dashboard';

  return (
    <header
      className={`hud-banner-bg drag-region shrink-0 px-4 ${
        isDashboard ? 'py-2.5' : 'py-3'
      } border-b border-white/10 flex items-center justify-between gap-3`}
    >
      <div className="flex items-center gap-2.5 min-w-0">
        <img
          src="/art/rl-emblem.jpg"
          alt="ScoreWings"
          className="w-9 h-9 rounded-lg object-cover border border-sky-400/35 shadow-md shrink-0"
        />
        <div className="min-w-0">
          <div className="flex items-center gap-2 flex-wrap">
            <span
              className={`font-display ${
                isDashboard ? 'text-[17px]' : 'text-[16px]'
              } font-bold tracking-wider text-white leading-none`}
            >
              SCOREWINGS
            </span>
            <span
              className={`inline-flex items-center gap-1 px-2 py-0.5 rounded-full text-[9.5px] font-semibold uppercase tracking-wider border ${
                statsConnected
                  ? 'border-emerald-400/45 bg-emerald-500/15 text-emerald-200'
                  : 'border-sky-400/40 bg-sky-500/15 text-sky-200'
              }`}
            >
              <Radio className="w-2.5 h-2.5" />
              {statsConnected ? connectedLabel : standbyLabel}
            </span>
            {localName && (
              <span
                className={`inline-flex items-center gap-1 ${
                  isDashboard ? 'text-[11px]' : 'text-[10.5px]'
                } text-slate-300`}
              >
                <UserCheck
                  className={`${isDashboard ? 'w-3.5 h-3.5' : 'w-3 h-3'} text-sky-300`}
                />
                {localName}
              </span>
            )}
          </div>
          <div className="text-[11.5px] text-slate-300 mt-0.5 truncate">
            <span className="font-semibold text-sky-300">{playlistLabel(activePlaylist)}</span>
            {arena ? ` · ${formatArenaName(arena)}` : ''}
            {subtitleSuffix ? ` · ${subtitleSuffix}` : ''}
          </div>
        </div>
      </div>

      <div className="no-drag flex items-center gap-1.5 shrink-0">
        {actions}
        <button
          onClick={onMinimize}
          title="Minimize"
          className="p-1.5 rounded-md border border-white/10 bg-black/45 text-slate-300 hover:bg-white/10 transition"
        >
          <Minus className="w-3.5 h-3.5" />
        </button>
        <button
          onClick={onClose}
          title={closeTitle}
          className="p-1.5 rounded-md border border-white/10 bg-black/45 text-slate-300 hover:bg-rose-500/30 hover:text-rose-200 transition"
        >
          <X className="w-3.5 h-3.5" />
        </button>
      </div>
    </header>
  );
}
