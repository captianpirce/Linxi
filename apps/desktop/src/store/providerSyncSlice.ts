import { api } from '../lib/api';
import { humanizeError } from '../lib/format';
import type { AppStore, StoreGet, StoreHelpers, StoreSet } from './storeTypes';

export function createProviderSyncSlice(
  set: StoreSet,
  get: StoreGet,
  helpers: StoreHelpers,
): Pick<
  AppStore,
  | 'startScan'
  | 'cancelScan'
  | 'startScanEnabled'
  | 'refreshSyncState'
  | 'saveSyncConfig'
  | 'setSyncPassphrase'
  | 'setSyncWebdavPassword'
  | 'testSyncConnection'
  | 'runSync'
  | 'cancelSync'
  | 'previewRemote'
  | 'applyRemote'
  | 'openProviderModal'
  | 'closeProviderModal'
  | 'openFolderPicker'
  | 'closeFolderPicker'
  | 'saveProvider'
  | 'saveProviderSecret'
  | 'beginProviderAuth'
  | 'completeProviderAuth'
  | 'logoutProvider'
  | 'toggleProviderEnabled'
  | 'checkProvider'
  | 'checkAllProviders'
  | 'removeProvider'
> {
  const { notify } = helpers;
  return {
    startScan: async (request) => {
      set({ scanning: true });
      try {
        const run = await api.scanStart(request);
        set({ scanRun: run, scanning: ['running', 'queued', 'pending'].includes(run.state) });
      } catch (error) {
        set({ scanning: false });
        notify('error', '无法开始扫描', humanizeError(error));
      }
    },

    cancelScan: async () => {
      const run = get().scanRun;
      if (!run) {
        set({ scanning: false });
        return;
      }
      try {
        await api.scanCancel(run.id);
        set((state) => ({ scanning: false, scanRun: state.scanRun ? { ...state.scanRun, state: 'cancelled', finished_at: Date.now() } : null }));
      } catch (error) {
        notify('error', '取消扫描失败', humanizeError(error));
      }
    },

    startScanEnabled: async () => {
      set({ scanning: true });
      try {
        const runs = await api.scanStartEnabled();
        if (runs.length > 0) {
          set({ scanRun: runs[0], scanning: true });
        } else {
          set({ scanning: false, scanRun: null });
          notify('info', '没有可扫描的已启用音源', '请先在「设置 → 音源与网盘」添加或启用至少一个音源');
        }
      } catch (error) {
        set({ scanning: false });
        notify('error', '无法开始扫描', humanizeError(error));
      }
    },

    refreshSyncState: async () => {
      const sync = await api.syncGetState();
      const localWebdavPassword = get().sync?.has_webdav_password;
      set((state) => ({
        sync: {
          ...sync,
          has_webdav_password: sync.has_webdav_password ?? localWebdavPassword,
        },
        settings: { ...state.settings, sync: sync.settings },
      }));
    },

    saveSyncConfig: async (config) => {
      try {
        const sync = await api.syncUpdateConfig(config);
        set((state) => ({
          sync,
          settings: { ...state.settings, sync: sync.settings },
        }));
        notify('success', '同步配置已保存', config.enabled ? '已启用 WebDAV 同步' : 'WebDAV 同步当前关闭');
        return sync;
      } catch (error) {
        notify('error', '保存同步配置失败', humanizeError(error));
        return null;
      }
    },

    setSyncPassphrase: async (passphrase) => {
      try {
        await api.syncSetPassphrase(passphrase);
        set((state) => ({ sync: state.sync ? { ...state.sync, has_passphrase: true } : state.sync }));
        notify('success', '同步口令已设置', '口令保存在后端安全凭据中');
        return true;
      } catch (error) {
        notify('error', '设置同步口令失败', humanizeError(error));
        return false;
      }
    },

    setSyncWebdavPassword: async (password) => {
      try {
        await api.syncSetWebdavPassword(password);
        set((state) => ({ sync: state.sync ? { ...state.sync, has_webdav_password: true } : state.sync }));
        notify('success', 'WebDAV 密码已保存', '密码已写入本机凭据保险库');
        return true;
      } catch (error) {
        notify('error', '保存 WebDAV 密码失败', humanizeError(error));
        return false;
      }
    },

    testSyncConnection: async (config, password) => {
      try {
        return await api.syncTestConnection(config, password ?? null);
      } catch (error) {
        return { ok: false, message: humanizeError(error) };
      }
    },

    runSync: async () => {
      const current = get().sync;
      if (current) set({ sync: { ...current, running: true, progress: 0, message: '正在启动同步…' } });
      try {
        await api.syncRun();
      } catch (error) {
        if (get().sync) set({ sync: { ...get().sync!, running: false } });
        notify('error', '同步未能启动', humanizeError(error));
      }
    },

    cancelSync: async () => {
      try {
        await api.syncCancel();
        if (get().sync) set({ sync: { ...get().sync!, running: false, message: '同步已取消' } });
      } catch (error) {
        notify('error', '取消同步失败', humanizeError(error));
      }
    },

    previewRemote: async () => {
      try {
        const preview = await api.syncPreviewRemote();
        set({ syncPreview: preview });
        return preview;
      } catch (error) {
        notify('error', '预览远端变更失败', humanizeError(error));
        return null;
      }
    },

    applyRemote: async (previewId) => {
      try {
        const result = await api.syncApplyRemote(previewId ?? get().syncPreview?.preview_id ?? null);
        notify(result.ok ? 'success' : 'warning', result.ok ? '远端变更已应用' : '应用远端变更未完成', result.message);
        if (result.ok) {
          set({ syncPreview: null });
          await get().refreshSyncState();
          await get().loadRouteData(get().route, true);
        }
      } catch (error) {
        notify('error', '应用远端变更失败', humanizeError(error));
      }
    },

    openProviderModal: (state) => set({ providerModal: state }),
    closeProviderModal: () => set({ providerModal: null }),
    openFolderPicker: (providerId) => set({ folderPicker: { providerId } }),
    closeFolderPicker: () => set({ folderPicker: null }),

    saveProvider: async (id, input) => {
      const saved = id ? await api.providersUpdate(id, input) : await api.providersCreate(input);
      await get().refreshProviderData();
      notify('success', id ? '音源配置已更新' : '音源已添加', saved.display_name);
      return saved;
    },

    saveProviderSecret: async (id, values) => {
      await api.providersSaveSecret(id, values);
      await get().refreshProviderData();
    },

    beginProviderAuth: async (id, authMode, config) => {
      const provider = get().providers.find((p) => p.id === id);
      const result = await api.providersAuthBegin(id, { authMode, subtype: provider?.subtype, config });
      await get().refreshProviderData();
      return result;
    },

    completeProviderAuth: async (id, sessionId, authUrl, code) => {
      const result = await api.providersAuthComplete(id, { sessionId: sessionId ?? null, authUrl: authUrl ?? null, code: code ?? null });
      await get().refreshProviderData();
      if (result.ok) notify('success', '授权完成', result.message ?? '音源凭证已更新');
      else notify('warning', '授权尚未完成', result.message ?? '请补充凭据或授权码后重试');
      return result;
    },

    logoutProvider: async (id) => {
      try {
        await api.providersLogout(id);
        await get().refreshProviderData();
        notify('info', '已退出音源授权', '可随时重新授权');
      } catch (error) {
        notify('error', '退出授权失败', humanizeError(error));
      }
    },

    toggleProviderEnabled: async (id, enabled) => {
      try {
        await api.providersSetEnabled(id, enabled);
        await get().refreshProviderData();
        const provider = get().providers.find((p) => p.id === id);
        notify('success', enabled ? '音源已启用' : '音源已停用', provider?.display_name ?? '');
      } catch (error) {
        notify('error', '切换音源状态失败', humanizeError(error));
      }
    },

    checkProvider: async (id) => {
      try {
        await api.providersCheck(id);
        await get().refreshProviderData();
        const provider = get().providers.find((p) => p.id === id);
        if (!provider) return;
        const name = provider.display_name;
        const errCode = provider.last_error_code ? `（${provider.last_error_code}）` : '';
        if (provider.online_state === 'online') {
          notify('success', '连接正常', name);
        } else if (provider.online_state === 'auth_required') {
          notify('warning', '需要重新授权', `${name}${errCode} · 请更新凭据或重新扫码`);
        } else if (provider.online_state === 'disabled') {
          notify('info', '通道已停用', name);
        } else {
          notify('error', '连接失败', `${name}${errCode} · 请检查地址、网络或代理设置`);
        }
      } catch (error) {
        notify('error', '检测音源失败', humanizeError(error));
      }
    },

    checkAllProviders: async () => {
      try {
        await api.providersCheckAll();
        await get().refreshProviderData();
        const enabled = get().providers.filter((p) => p.enabled);
        const online = enabled.filter((p) => p.online_state === 'online').length;
        const authErr = enabled.filter((p) => p.online_state === 'auth_required').length;
        const offline = enabled.filter((p) => p.online_state === 'offline').length;
        const summary = [
          `${online} 在线`,
          authErr > 0 ? `${authErr} 需重新授权` : '',
          offline > 0 ? `${offline} 离线` : '',
        ].filter(Boolean).join(' · ');
        notify(offline > 0 || authErr > 0 ? 'warning' : 'success', '全部音源检测完成', summary || '暂无已启用音源');
      } catch (error) {
        notify('error', '检测音源失败', humanizeError(error));
      }
    },

    removeProvider: async (id) => {
      try {
        await api.providersRemove(id);
        await get().refreshProviderData();
        notify('info', '音源已移除', '');
      } catch (error) {
        notify('error', '移除音源失败', humanizeError(error));
      }
    },

  };
}
