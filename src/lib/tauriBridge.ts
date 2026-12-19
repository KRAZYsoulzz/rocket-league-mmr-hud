import type { AppSettings, MonitorInfo, OcrStatus, PlayerMmrRecord, PlaylistKey, SessionState } from './types';

export function isTauri(): boolean {
  return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
}

async function invokeSafe<T>(cmd: string, args?: Record<string, unknown>): Promise<T | null> {
  if (!isTauri()) return null;
  const { invoke } = await import('@tauri-apps/api/core');
  return invoke<T>(cmd, args);
}

export async function listenSafe<T>(
  event: string,
  handler: (payload: T) => void,
): Promise<() => void> {
  if (!isTauri()) return () => {};
  const { listen } = await import('@tauri-apps/api/event');
  return listen<T>(event, (ev) => handler(ev.payload));
}

export const bridge = {
  loadState: () => invokeSafe<Partial<AppSettings>>('state_load'),
  saveState: (state: AppSettings) => invokeSafe<boolean>('state_save', { state }),
  setMode: (mode: 'hud' | 'deck') => invokeSafe<void>('window_set_mode', { mode }),
  setClickThrough: (enabled: boolean) =>
    invokeSafe<boolean>('window_set_click_through', { enabled }),
  setOpacity: (opacity: number) => invokeSafe<number>('window_set_opacity', { opacity }),
  minimize: () => invokeSafe<void>('window_minimize'),
  close: () => invokeSafe<void>('window_close'),
  listMonitors: () => invokeSafe<MonitorInfo[]>('rl_list_monitors'),
  ocrStatus: () => invokeSafe<OcrStatus>('rl_ocr_status'),
  setAutoScan: (enabled: boolean, monitorIndex: number) =>
    invokeSafe<{ ok: boolean; autoScan: boolean; monitorLabel: string }>('rl_set_auto_scan', {
      enabled,
      monitorIndex,
    }),
  triggerScan: (monitorIndex: number) =>
    invokeSafe<{ ok: boolean }>('rl_trigger_scan', { monitorIndex }),
  setApiKey: (apiKey: string | null) => invokeSafe<{ ok: boolean }>('rl_set_api_key', { apiKey }),
  lookupPlayer: (name: string, platform?: string, apiKey?: string, forceRefresh = false) =>
    invokeSafe<PlayerMmrRecord>('rl_lookup_player', {
      name,
      platform: platform || null,
      apiKey: apiKey || null,
      forceRefresh,
    }),
  clearCache: () => invokeSafe<{ ok: boolean }>('rl_clear_cache'),
  getSession: () => invokeSafe<SessionState>('rl_get_session'),
  recordResult: (playlist: PlaylistKey, won: boolean) =>
    invokeSafe<SessionState>('rl_record_result', { playlist, won }),
  resetSession: () => invokeSafe<SessionState>('rl_reset_session'),
  openExternal: (url: string) => invokeSafe<{ ok: boolean }>('app_open_external', { url }),
};
