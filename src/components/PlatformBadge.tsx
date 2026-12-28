import { platformBadge } from '../lib/colors';

interface PlatformBadgeProps {
  platform?: string | null;
  variant?: 'code' | 'short' | 'full';
  className?: string;
}

export function PlatformBadge({ platform, variant = 'short', className }: PlatformBadgeProps) {
  const plat = platformBadge(platform);
  if (!plat) return null;

  const text = variant === 'code' ? plat.code : variant === 'full' ? plat.label : plat.shortLabel;
  const baseClass =
    variant === 'code'
      ? 'rounded font-bold tracking-wider border leading-none shrink-0'
      : variant === 'full'
        ? 'px-1.5 py-0.5 rounded text-[9px] font-bold border'
        : 'px-1.5 py-px rounded text-[8.5px] font-bold border leading-none shrink-0';

  return (
    <span
      title={variant === 'code' ? plat.label : undefined}
      className={`${baseClass}${className ? ` ${className}` : ''} ${plat.cls}`}
    >
      {text}
    </span>
  );
}
