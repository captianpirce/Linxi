import { invoke } from '@tauri-apps/api/core';
import { api, type DeepPartial } from '../lib/api';
import {
  ACCENT_PRESETS,
  THEME_SKINS,
  applyTheme,
  normalizeHex,
  resolvePresetId,
  resolveThemeSkin,
} from '../lib/theme';
import { clamp, humanizeError } from '../lib/format';
import type { AppSettings, LyricsWindowSettings } from '../types';
import type { AppStore, StoreGet, StoreHelpers, StoreSet } from './storeTypes';
import { mergeSettings } from './storeTypes';

let settingsSaveSeq = 0;
let settingsSaveTail: Promise<void> = Promise.resolve();
let lastConfirmedSettings: AppSettings | null = null;
let latestSettingsPreview: { seq: number; patch: DeepPartial<AppSettings> } | null = null;
const pendingSettingsPatches = new Map<number, DeepPartial<AppSettings>>();

export function getLastConfirmedSettings(): AppSettings | null {
  return lastConfirmedSettings;
}

type SettingLeaf = { path: string; value: unknown };

function flattenPatch(value: unknown, prefix = '', out: SettingLeaf[] = []): SettingLeaf[] {
  if (value && typeof value === 'object' && !Array.isArray(value)) {
    for (const [key, child] of Object.entries(value as Record<string, unknown>)) {
      flattenPatch(child, prefix ? `${prefix}.${key}` : key, out);
    }
  } else if (value !== undefined) {
    out.push({ path: prefix, value });
  }
  return out;
}

function getSettingAtPath(root: unknown, path: string): unknown {
  return path.split('.').reduce<unknown>((node, key) => (node && typeof node === 'object' ? (node as Record<string, unknown>)[key] : undefined), root);
}

function putSettingAtPath(target: Record<string, unknown>, path: string, value: unknown): void {
  const parts = path.split('.');
  let cursor = target;
  for (const part of parts.slice(0, -1)) {
    const next = cursor[part];
    if (!next || typeof next !== 'object' || Array.isArray(next)) cursor[part] = {};
    cursor = cursor[part] as Record<string, unknown>;
  }
  cursor[parts[parts.length - 1]] = value;
}

function pathTouches(a: string, b: string): boolean {
  return a === b || a.startsWith(`${b}.`) || b.startsWith(`${a}.`);
}


export function setLastConfirmedSettings(next: AppSettings | null) {
  lastConfirmedSettings = next;
}

export function createSettingsSlice(
  set: StoreSet,
  get: StoreGet,
  helpers: StoreHelpers,
): Pick<
  AppStore,
  | 'settingsUpdate'
  | 'settingsPreview'
  | 'setTheme'
  | 'setThemeSkin'
  | 'setAccentPreset'
  | 'setCustomAccent'
  | 'updateLyricsWindow'
> {
  const { notify, syncLyricsState } = helpers;
  return {
    settingsUpdate: async (patch) => {
      const seq = ++settingsSaveSeq;
      const base = get().settings;
      if (!lastConfirmedSettings) lastConfirmedSettings = base;
      const optimistic = mergeSettings(base, patch);
      pendingSettingsPatches.set(seq, patch);
      set({ settings: optimistic, lyricsWindow: optimistic.lyrics_window });
      applyTheme(optimistic.appearance.theme, optimistic.appearance.accent_preset, optimistic.appearance.accent_color, optimistic.appearance);
      const task = settingsSaveTail.then(async () => {
        try {
          const saved = mergeSettings(await api.settingsUpdate(patch), {});
          lastConfirmedSettings = saved;
          pendingSettingsPatches.delete(seq);
          // A newer save or preview owns the UI now. This response is still
          // recorded as the last confirmed server snapshot, but never overwrites it.
          if (seq !== settingsSaveSeq) return;
          set({ settings: saved, lyricsWindow: saved.lyrics_window });
          applyTheme(saved.appearance.theme, saved.appearance.accent_preset, saved.appearance.accent_color, saved.appearance);
          if (get().bootstrap) {
            set((state) => ({ bootstrap: state.bootstrap ? { ...state.bootstrap, settings: saved } : null }));
          }
        } catch (error) {
          pendingSettingsPatches.delete(seq);
          const confirmed = lastConfirmedSettings ?? get().settings;
          const newer = Array.from(pendingSettingsPatches.entries()).filter(([pendingSeq]) => pendingSeq > seq).flatMap(([, item]) => flattenPatch(item));
          if (latestSettingsPreview && latestSettingsPreview.seq > seq) newer.push(...flattenPatch(latestSettingsPreview.patch));
          const rollback: Record<string, unknown> = {};
          for (const leaf of flattenPatch(patch)) {
            if (newer.some((newerLeaf) => pathTouches(newerLeaf.path, leaf.path))) continue;
            const value = getSettingAtPath(confirmed, leaf.path);
            if (value !== undefined) putSettingAtPath(rollback, leaf.path, value);
          }
          // Revert only fields from this failed patch that no newer pending edit owns.
          set((state) => {
            const rolled = mergeSettings(state.settings, rollback as DeepPartial<AppSettings>);
            return { settings: rolled, lyricsWindow: rolled.lyrics_window };
          });
          const rolled = get().settings;
          applyTheme(rolled.appearance.theme, rolled.appearance.accent_preset, rolled.appearance.accent_color, rolled.appearance);
          notify('error', '保存设置失败', humanizeError(error));
        }
      });
      settingsSaveTail = task.catch(() => {});
      await task;
    },

    settingsPreview: async (patch) => {
      // Preview gets its own sequence so an older in-flight save response cannot
      // roll the slider back. DSP receives the draft in memory; disk is untouched.
      const seq = ++settingsSaveSeq;
      latestSettingsPreview = { seq, patch };
      const base = get().settings;
      if (!lastConfirmedSettings) lastConfirmedSettings = base;
      const optimistic = mergeSettings(base, patch);
      set({ settings: optimistic, lyricsWindow: optimistic.lyrics_window });
      applyTheme(optimistic.appearance.theme, optimistic.appearance.accent_preset, optimistic.appearance.accent_color, optimistic.appearance);
      if (api.runtime === 'tauri') {
        try {
          await invoke('settings_preview', { patch, settings: patch });
        } catch {
          // A preview is advisory; the subsequent debounced commit surfaces errors.
        }
      }
    },

    setTheme: async (theme) => {
      const nextSkin = resolveThemeSkin(get().settings.appearance.theme_skin, theme);
      await get().settingsUpdate({ appearance: { theme, theme_skin: nextSkin } });
    },

    setThemeSkin: async (skinId) => {
      const skin = THEME_SKINS.find((s) => s.id === skinId);
      if (!skin) return;
      await get().settingsUpdate({
        appearance: {
          theme_skin: skin.id,
          theme: skin.mode,
          accent_color: skin.defaultAccent,
        },
      });
    },

    setAccentPreset: async (presetId) => {
      const preset = ACCENT_PRESETS.find((item) => item.id === presetId) ?? ACCENT_PRESETS[0];
      await get().settingsUpdate({ appearance: { accent_preset: preset.id, accent_color: preset.color } });
    },

    setCustomAccent: async (color) => {
      const normalized = normalizeHex(color);
      if (!normalized) return;
      await get().settingsUpdate({ appearance: { accent_color: normalized } });
    },

    updateLyricsWindow: async (patch) => {
      const state = get();
      const previous = state.settings.lyrics_window;
      const optimistic: LyricsWindowSettings = {
        ...previous,
        ...patch,
        font_px: clamp(Number(patch.font_px ?? previous.font_px), 14, 48),
        width: clamp(Number(patch.width ?? previous.width), 320, 1800),
        height: clamp(Number(patch.height ?? previous.height), 88, 520),
      };
      syncLyricsState(optimistic);
      try {
        let returned: LyricsWindowSettings | void | undefined;
        if (patch.enabled !== undefined && Object.keys(patch).length === 1) {
          returned = await api.lyricsWindowSetEnabled(optimistic.enabled);
        } else if (patch.style !== undefined && Object.keys(patch).length === 1) {
          returned = await api.lyricsWindowSetStyle(optimistic.style);
        } else if (patch.lines !== undefined && Object.keys(patch).length === 1) {
          returned = await api.lyricsWindowSetLines(optimistic.lines);
        } else if (patch.locked !== undefined && Object.keys(patch).length === 1) {
          returned = await api.lyricsWindowSetLocked(optimistic.locked);
        } else if (patch.font_px !== undefined && Object.keys(patch).length === 1) {
          const delta = optimistic.font_px - previous.font_px;
          if (Math.abs(delta) > 0.001) returned = await api.lyricsWindowAdjustFont(delta);
        } else {
          for (const key of Object.keys(patch) as Array<keyof LyricsWindowSettings>) {
            if (key === 'enabled') await api.lyricsWindowSetEnabled(optimistic.enabled);
            else if (key === 'style') await api.lyricsWindowSetStyle(String(optimistic.style));
            else if (key === 'lines') await api.lyricsWindowSetLines(String(optimistic.lines));
            else if (key === 'locked') await api.lyricsWindowSetLocked(optimistic.locked);
            else if (key === 'font_px') {
              const delta = optimistic.font_px - previous.font_px;
              if (Math.abs(delta) > 0.001) await api.lyricsWindowAdjustFont(delta);
            }
          }
        }
        if (returned && typeof returned === 'object' && 'style' in returned) {
          syncLyricsState(returned);
        } else if (api.runtime === 'tauri') {
          const fresh = await api.lyricsWindowGetState();
          syncLyricsState(fresh);
        } else {
          syncLyricsState(optimistic);
        }
      } catch (error) {
        syncLyricsState(previous);
        notify('error', '更新桌面歌词失败', humanizeError(error));
      }
    },

  };
}
