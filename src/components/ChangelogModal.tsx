import { useEffect } from 'react';
import { Sparkles, X } from 'lucide-react';

interface ChangelogRelease {
  version: string;
  title: string;
  date: string;
  highlights: string[];
}

const CHANGELOG_RELEASES: ChangelogRelease[] = [
  {
    version: '0.1.24',
    title: 'Reliable Auto-Close with Rocket League',
    date: 'Dec 2026',
    highlights: [
      'ScoreWings now closes cleanly back to silent standby ~1.5s after Rocket League exits — even if you left the Deck/Settings panel open.',
      'Alt-tabbing or minimizing Rocket League no longer tricks ScoreWings into hiding mid-session (uses dedicated minimized-safe RL detection).',
      'Global hotkeys (F8 / F9 / F10 or custom bindings) automatically pause while in standby so they never interfere with other apps.',
    ],
  },
  {
    version: '0.1.23',
    title: 'Background MMR Pool, Smooth Boost Store & Log Tailer',
    date: 'Dec 2026',
    highlights: [
      'Faster live MMR loading with a dedicated 6-worker background pool and parallel PsyNet + RapidAPI lookups.',
      'Smooth zero-jank boost telemetry isolated in its own store with backend IPC gating when boost bars are off.',
      'Incremental Launch.log tailing, bounded debounced cache saves, and spaced player name + team-aware OCR fixes.',
      'Cleaned up legacy dead backend and frontend code for a leaner, faster overlay.',
    ],
  },
  {
    version: '0.1.22',
    title: 'Launch with Rocket League & Changelog Pop-Up',
    date: 'Dec 2026',
    highlights: [
      'New Settings toggle: Launch with Rocket League runs silently in the background on Windows startup (--watch-rl) and pops up automatically when RL opens.',
      'Auto-sleeps back to silent standby 6 seconds after Rocket League closes (never hides while you are editing Settings).',
      'Opening ScoreWings manually while RL is closed keeps it visible until you close it or finish a match.',
      'Added this What\'s New changelog pop-up whenever ScoreWings updates to a new version.',
    ],
  },
  {
    version: '0.1.21',
    title: 'Second-Monitor Dashboard Mode',
    date: 'Dec 2026',
    highlights: [
      'Added compact Second-Monitor Dashboard mode (Settings → Display Mode → Second Monitor) with zero overlay over Rocket League.',
      'Shows Session Record hero bar, inline Alt Ranks toggles (1v1 / 2v2 / 3v3 with real RL rank emblems), side-by-side club team cards, optional boost bars, and Recent Matches.',
    ],
  },
  {
    version: '0.1.20',
    title: 'Unified Special Modes Winglet',
    date: 'Dec 2026',
    highlights: [
      'Redesigned Special Modes competitive ratings into a single stepped fused winglet matching your club color rail with zero inner seam.',
      'Restored rock-solid global hotkeys (F8 / F9 / F10 or custom bindings) across desktop, fullscreen Rocket League, and focused Settings.',
    ],
  },
];

interface ChangelogModalProps {
  version: string;
  onDismiss: () => void;
}

export function ChangelogModal({ version, onDismiss }: ChangelogModalProps) {
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        onDismiss();
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [onDismiss]);

  const latest = CHANGELOG_RELEASES.find((r) => r.version === version) ?? CHANGELOG_RELEASES[0];
  const previous = CHANGELOG_RELEASES.filter((r) => r.version !== latest.version);

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/60 backdrop-blur-sm p-4 pointer-events-auto"
      onClick={onDismiss}
    >
      <div
        className="w-full max-w-[460px] rounded-xl border border-sky-400/30 bg-[#0b1019]/95 shadow-[0_24px_70px_rgba(0,0,0,0.85)] overflow-hidden text-slate-100"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-center justify-between gap-3 px-4 py-3 border-b border-white/10 bg-gradient-to-r from-sky-500/15 via-slate-900/60 to-transparent">
          <div className="flex items-center gap-2.5 min-w-0">
            <div className="flex items-center justify-center w-8 h-8 rounded-lg bg-sky-500/20 border border-sky-400/30 text-sky-300 shrink-0">
              <Sparkles className="w-4 h-4" />
            </div>
            <div className="min-w-0">
              <div className="flex items-center gap-2">
                <h2 className="text-[14px] font-bold tracking-tight text-white truncate">
                  What&apos;s New in ScoreWings
                </h2>
                <span className="px-1.5 py-0.5 rounded text-[10px] font-bold bg-sky-500/20 text-sky-200 border border-sky-400/30 tabular-nums shrink-0">
                  v{version}
                </span>
              </div>
              <p className="text-[11px] text-slate-400 truncate">{latest.title}</p>
            </div>
          </div>
          <button
            type="button"
            onClick={onDismiss}
            aria-label="Close changelog"
            className="p-1.5 rounded-lg text-slate-400 hover:text-white hover:bg-white/10 transition"
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        <div className="max-h-[300px] overflow-y-auto px-4 py-3 space-y-3">
          <ul className="space-y-1.5 text-[12px] text-slate-200 leading-snug">
            {latest.highlights.map((item, i) => (
              <li key={i} className="flex items-start gap-2">
                <span className="mt-1.5 w-1.5 h-1.5 rounded-full bg-sky-400 shrink-0" />
                <span>{item}</span>
              </li>
            ))}
          </ul>

          {previous.length > 0 && (
            <div className="pt-2.5 border-t border-white/10 space-y-2">
              <div className="text-[10px] font-bold uppercase tracking-wider text-slate-500">
                Recent Updates
              </div>
              {previous.map((rel) => (
                <div key={rel.version} className="rounded-lg bg-white/[0.03] border border-white/8 px-3 py-2">
                  <div className="flex items-center justify-between gap-2 mb-1">
                    <span className="text-[11.5px] font-semibold text-slate-200">{rel.title}</span>
                    <span className="text-[10px] font-semibold text-slate-400 tabular-nums shrink-0">
                      v{rel.version}
                    </span>
                  </div>
                  <p className="text-[11px] text-slate-400 leading-snug">{rel.highlights[0]}</p>
                </div>
              ))}
            </div>
          )}
        </div>

        <div className="flex items-center justify-end gap-2 px-4 py-2.5 border-t border-white/10 bg-black/25">
          <button
            type="button"
            onClick={onDismiss}
            className="px-4 py-1.5 rounded-lg bg-sky-500 hover:bg-sky-400 text-slate-950 text-[12px] font-bold transition shadow-sm"
          >
            Got it
          </button>
        </div>
      </div>
    </div>
  );
}
