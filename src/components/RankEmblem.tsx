import { rankEmblemSrc } from '../lib/playlists';

interface RankEmblemProps {
  tierName?: string | null;
  size?: number;
  className?: string;
  title?: string;
}

export function RankEmblem({ tierName, size = 28, className = '', title }: RankEmblemProps) {
  const src = rankEmblemSrc(tierName);
  const label = tierName?.trim() || 'Unranked';
  return (
    <img
      src={src}
      alt={label}
      title={title ?? label}
      width={size}
      height={size}
      style={{ width: size, height: size }}
      className={`object-contain shrink-0 select-none pointer-events-none drop-shadow-[0_1px_4px_rgba(0,0,0,0.65)] ${className}`}
      draggable={false}
    />
  );
}
