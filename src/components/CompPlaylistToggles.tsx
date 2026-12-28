import { COMP_PLAYLIST_OPTIONS } from '../lib/hudViewModel';
import type { PlaylistKey } from '../lib/types';

interface CompPlaylistTogglesProps {
  selected: PlaylistKey[];
  onChange: (next: PlaylistKey[]) => void;
  size?: 'sm' | 'md';
}

export function CompPlaylistToggles({
  selected,
  onChange,
  size = 'sm',
}: CompPlaylistTogglesProps) {
  const sizeClass =
    size === 'md' ? 'px-2 py-1 rounded-md text-[11px]' : 'px-2 py-0.5 rounded text-[10px]';

  return (
    <>
      {COMP_PLAYLIST_OPTIONS.map((opt) => {
        const active = selected.includes(opt.key);
        return (
          <button
            key={opt.key}
            type="button"
            onClick={() => {
              const next = active
                ? selected.filter((k) => k !== opt.key)
                : [...selected, opt.key];
              onChange(next);
            }}
            className={`${sizeClass} border font-semibold transition ${
              active
                ? 'border-sky-400/50 bg-sky-500/20 text-sky-100'
                : 'border-white/10 bg-black/30 text-slate-400 hover:text-slate-200'
            }`}
          >
            {opt.label}
          </button>
        );
      })}
    </>
  );
}
