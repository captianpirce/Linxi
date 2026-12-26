import { api } from '../lib/api';
import { clamp, humanizeError } from '../lib/format';
import type { RepeatMode } from '../types';
import type { AppStore, StoreGet, StoreHelpers, StoreSet } from './storeTypes';
import { EMPTY_PLAYER, validPlayer } from './storeTypes';

let volumeSeq = 0;
let seekLockUntil = 0;
let seekLockTarget: number | null = null;
let seekLockMinRevision = 0;
let lyricsSequence = 0;
let sleepIntervalId: number | null = null;
let sleepBaseVolume: number | null = null;

export function getSeekLock() {
  return { seekLockUntil, seekLockTarget, seekLockMinRevision };
}

export function setSeekLockMinRevision(revision: number) {
  seekLockMinRevision = Math.max(seekLockMinRevision, revision);
}

export function clearSeekLock() {
  seekLockUntil = 0;
  seekLockTarget = null;
  seekLockMinRevision = 0;
}

function clearSleepInterval() {
  if (sleepIntervalId !== null) {
    window.clearInterval(sleepIntervalId);
    sleepIntervalId = null;
  }
}

export function createPlayerSlice(
  set: StoreSet,
  get: StoreGet,
  helpers: StoreHelpers,
): Pick<
  AppStore,
  | 'playTrack'
  | 'togglePlay'
  | 'pausePlayback'
  | 'resumePlayback'
  | 'stopPlayback'
  | 'nextTrack'
  | 'previousTrack'
  | 'seekMs'
  | 'seekBy'
  | 'setVolume'
  | 'toggleMuted'
  | 'toggleShuffle'
  | 'cycleRepeat'
  | 'refreshQueue'
  | 'queueRemove'
  | 'queueMove'
  | 'queueJump'
  | 'queueClear'
  | 'queueAddNext'
  | 'queueAddEnd'
  | 'refreshPlayerSources'
  | 'switchSource'
  | 'refreshChain'
  | 'setImmersive'
  | 'loadLyrics'
  | 'setSleepTimerMinutes'
  | 'setSleepTimerTrackEnd'
  | 'cancelSleepTimer'
> {
  const { notify, commitPlayer, runPlayerAction } = helpers;
  return {
    playTrack: async (trackId, contextIds) => {
      const prevPlayer = get().player;
      try {
        set((state) => ({ player: { ...state.player, track_id: trackId, status: 'loading', error: null } }));
        const ids = contextIds && contextIds.length > 0 ? contextIds : [trackId];
        const next = await commitPlayer(await api.playerPlay(trackId, null, ids));
        void Promise.allSettled([
          api.queueGet().then((queue) => set({ queue })).catch(() => undefined),
          next.track_id ? get().loadLyrics(next.track_id) : Promise.resolve(),
        ]);
      } catch (error) {
        try {
          await commitPlayer(await api.playerGetState());
        } catch {
          set({ player: prevPlayer });
        }
        notify('error', '无法播放曲目', humanizeError(error));
      }
    },

    togglePlay: async () => runPlayerAction('播放控制', () => api.playerToggle()),
    pausePlayback: async () => runPlayerAction('暂停', () => api.playerPause()),
    resumePlayback: async () => runPlayerAction('继续播放', () => api.playerResume()),
    stopPlayback: async () => runPlayerAction('停止播放', () => api.playerStop()),
    nextTrack: async () => runPlayerAction('下一首', () => api.playerNext()),
    previousTrack: async () => runPlayerAction('上一首', () => api.playerPrevious()),

    seekMs: async (positionMs) => {
      const duration = get().player.duration_ms;
      const target = duration > 0 ? clamp(positionMs, 0, duration) : Math.max(0, positionMs);
      seekLockTarget = target;
      seekLockUntil = Date.now() + 5000;
      seekLockMinRevision = get().player.revision;
      set((state) => ({ player: { ...state.player, position_ms: target } }));
      try {
        const res = await api.playerSeekMs(target);
        if (validPlayer(res)) {
          seekLockMinRevision = Math.max(seekLockMinRevision, res.revision);
          await commitPlayer({ ...res, position_ms: target });
        } else {
          await commitPlayer(res);
        }
      } catch (error) {
        clearSeekLock();
        notify('error', '跳转进度失败', humanizeError(error));
      }
    },

    seekBy: async (deltaMs) => {
      await get().seekMs(get().player.position_ms + deltaMs);
    },

    setVolume: async (volume) => {
      const next = clamp(volume, 0, 1);
      const seq = ++volumeSeq;
      set((state) => ({ player: { ...state.player, volume: next } }));
      try {
        const result = await api.playerSetVolume(next);
        if (seq !== volumeSeq) return;
        await commitPlayer(result);
      } catch (error) {
        if (seq === volumeSeq) {
          notify('error', '调节音量失败', humanizeError(error));
        }
      }
    },

    toggleMuted: async () => runPlayerAction('静音切换', () => api.playerSetMuted(!get().player.muted)),
    toggleShuffle: async () => runPlayerAction('随机播放', () => api.playerSetShuffle(!get().player.shuffle)),
    cycleRepeat: async () => {
      const current = get().player.repeat;
      const next: RepeatMode = current === 'off' ? 'all' : current === 'all' ? 'one' : 'off';
      await runPlayerAction('循环模式', () => api.playerSetRepeat(next));
    },

    refreshQueue: async () => {
      try {
        set({ queue: await api.queueGet() });
      } catch (error) {
        notify('error', '读取播放队列失败', humanizeError(error));
      }
    },

    queueRemove: async (index) => {
      try {
        const queue = await api.queueRemove(index);
        const player = await api.playerGetState();
        set({ queue, player: validPlayer(player) ? player : get().player });
      } catch (error) {
        notify('error', '移除队列曲目失败', humanizeError(error));
      }
    },

    queueMove: async (fromIndex, toIndex) => {
      try {
        const queue = await api.queueMove(fromIndex, toIndex);
        const player = await api.playerGetState();
        set({ queue, player: validPlayer(player) ? player : get().player });
      } catch (error) {
        notify('error', '调整队列顺序失败', humanizeError(error));
        await get().refreshQueue();
      }
    },

    queueJump: async (index) => {
      try {
        await commitPlayer(await api.queueJump(index));
        set({ queue: await api.queueGet().catch(() => get().queue) });
      } catch (error) {
        notify('error', '切换队列曲目失败', humanizeError(error));
      }
    },

    queueClear: async () => {
      try {
        const queue = await api.queueClear();
        const player = await api.playerGetState();
        set({ queue, player: validPlayer(player) ? player : EMPTY_PLAYER });
        notify('info', '播放队列已清空', '');
      } catch (error) {
        notify('error', '清空队列失败', humanizeError(error));
      }
    },

    queueAddNext: async (trackIds) => {
      try {
        set({ queue: await api.queueAddNext(trackIds) });
        notify('success', '已加入下一首播放', `${trackIds.length} 首曲目`);
      } catch (error) {
        notify('error', '加入队列失败', humanizeError(error));
      }
    },

    queueAddEnd: async (trackIds) => {
      try {
        set({ queue: await api.queueAddEnd(trackIds) });
        notify('success', '已加入播放队列', `${trackIds.length} 首曲目`);
      } catch (error) {
        notify('error', '加入队列失败', humanizeError(error));
      }
    },

    refreshPlayerSources: async (trackId) => {
      const id = trackId ?? get().player.track_id;
      if (!id) {
        set({ playerSources: [] });
        return;
      }
      try {
        const sources = await api.playerGetSources(id);
        if (get().player.track_id === id) set({ playerSources: sources });
      } catch (error) {
        notify('error', '读取多源信息失败', humanizeError(error));
      }
    },

    switchSource: async (trackId, sourceId, remember) => {
      try {
        await commitPlayer(await api.playerSwitchSource(trackId, sourceId));
        if (remember) await api.playerSetPreferredSource(trackId, sourceId);
        await get().refreshPlayerSources(trackId);
        const chosen = get().playerSources.find((s) => s.source_id === sourceId);
        notify('success', '已切换音源', `${chosen?.provider_name ?? '音源'}${remember ? ' · 已设为默认' : ''}`);
      } catch (error) {
        notify('error', '切换音源失败', humanizeError(error));
      }
    },

    refreshChain: async (trackId) => {
      try {
        const chain = await api.playerGetSignalChain(trackId ?? get().player.track_id);
        if (chain && typeof chain.decoder === 'string') {
          set((state) => ({ player: { ...state.player, chain } }));
        }
      } catch {
        // The snapshot's embedded chain remains available when the optional refresh fails.
      }
    },

    setImmersive: async (active) => {
      set({ immersiveOpen: active });
      try {
        await api.immersiveSetActive(active);
      } catch {
        // Immersive is a frontend overlay in the demo and remains usable if the hint fails.
      }
      if (active) await get().loadLyrics(get().player.track_id);
    },

    loadLyrics: async (trackId) => {
      if (!trackId) {
        set({ lyrics: null, lyricsLoading: false });
        return;
      }
      const seq = ++lyricsSequence;
      set({ lyricsLoading: true });
      try {
        const lyrics = await api.libraryGetLyrics(trackId);
        if (seq !== lyricsSequence) return;
        if (get().player.track_id !== trackId) {
          set({ lyricsLoading: false });
          return;
        }
        set({ lyrics, lyricsLoading: false });
      } catch (error) {
        if (seq !== lyricsSequence) return;
        set({ lyrics: null, lyricsLoading: false });
        notify('error', '读取歌词失败', humanizeError(error));
      }
    },

    setSleepTimerMinutes: (minutes) => {
      const clampedMin = Math.max(1, Math.min(240, Math.round(minutes)));
      clearSleepInterval();
      if (sleepBaseVolume !== null) {
        const restoreVol = sleepBaseVolume;
        sleepBaseVolume = null;
        void get().setVolume(restoreVol);
      }
      const endsAt = Date.now() + clampedMin * 60_000;
      set({
        sleepTimerMode: 'minutes',
        sleepTimerEndsAt: endsAt,
        sleepTimerRemainingSec: clampedMin * 60,
      });
      notify('info', '睡眠定时已开启', `将在 ${clampedMin} 分钟后柔和淡出并暂停播放`);
      sleepIntervalId = window.setInterval(() => {
        const st = get();
        if (st.sleepTimerMode !== 'minutes' || !st.sleepTimerEndsAt) {
          clearSleepInterval();
          return;
        }
        const remaining = Math.max(0, Math.ceil((st.sleepTimerEndsAt - Date.now()) / 1000));
        if (remaining <= 0) {
          const restoreVol = sleepBaseVolume;
          sleepBaseVolume = null;
          clearSleepInterval();
          set({ sleepTimerMode: 'off', sleepTimerEndsAt: null, sleepTimerRemainingSec: 0 });
          void get().pausePlayback().finally(() => {
            if (restoreVol !== null) void get().setVolume(restoreVol);
          });
          notify('info', '睡眠定时已触发', '已柔和淡出并暂停播放，晚安');
          return;
        }
        set({ sleepTimerRemainingSec: remaining });
        if (remaining <= 10 && st.player.status === 'playing') {
          if (sleepBaseVolume === null) sleepBaseVolume = st.player.volume;
          const factor = Math.max(0.02, remaining / 10);
          void api.playerSetVolume(sleepBaseVolume * factor).catch(() => undefined);
        } else if (remaining > 10 && sleepBaseVolume !== null) {
          const restoreVol = sleepBaseVolume;
          sleepBaseVolume = null;
          void get().setVolume(restoreVol);
        }
      }, 1000);
    },

    setSleepTimerTrackEnd: () => {
      clearSleepInterval();
      if (sleepBaseVolume !== null) {
        const restoreVol = sleepBaseVolume;
        sleepBaseVolume = null;
        void get().setVolume(restoreVol);
      }
      set({
        sleepTimerMode: 'track_end',
        sleepTimerEndsAt: null,
        sleepTimerRemainingSec: 0,
      });
      notify('info', '睡眠定时已开启', '将在当前曲目播放结束后自动暂停');
    },

    cancelSleepTimer: (silent = false) => {
      clearSleepInterval();
      const restoreVol = sleepBaseVolume;
      sleepBaseVolume = null;
      if (restoreVol !== null) {
        void get().setVolume(restoreVol);
      }
      const wasActive = get().sleepTimerMode !== 'off';
      set({
        sleepTimerMode: 'off',
        sleepTimerEndsAt: null,
        sleepTimerRemainingSec: 0,
      });
      if (wasActive && !silent) notify('info', '已取消睡眠定时', '');
    },

  };
}
