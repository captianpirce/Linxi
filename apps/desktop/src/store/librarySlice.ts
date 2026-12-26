import { api } from '../lib/api';
import { clamp, humanizeError } from '../lib/format';
import type { Track } from '../types';
import type { AppStore, StoreGet, StoreHelpers, StoreSet } from './storeTypes';
import { LIBRARY_PAGE_SIZE, routeKey } from './storeTypes';

let routeSequence = 0;
let libraryPageLoading = false;

export function createLibrarySlice(
  set: StoreSet,
  get: StoreGet,
  helpers: StoreHelpers,
): Pick<
  AppStore,
  | 'loadRouteData'
  | 'loadMoreLibraryTracks'
  | 'refreshRouteData'
  | 'refreshPlaylists'
  | 'refreshProviderData'
  | 'setLibraryFilter'
  | 'setLibrarySort'
  | 'toggleLibrarySortDir'
  | 'setLibraryView'
  | 'toggleFavorite'
  | 'createPlaylist'
  | 'renamePlaylist'
  | 'deletePlaylist'
  | 'addTracksToPlaylist'
  | 'removeTracksFromPlaylist'
  | 'movePlaylistTrack'
> {
  const { notify } = helpers;
  return {
    loadRouteData: async (route, silent = false) => {
      if (route.name === 'settings') {
        set({ loading: false });
        return;
      }
      const seq = ++routeSequence;
      if (!silent) set({ loading: true });
      try {
        switch (route.name) {
          case 'library': {
            libraryPageLoading = false;
            const result = await api.libraryQueryTracks({
              search: null,
              filter: get().libraryFilter,
              sort: get().librarySort,
              descending: get().libraryDesc,
              limit: LIBRARY_PAGE_SIZE,
              offset: 0,
            });
            if (seq !== routeSequence) return;
            const hasMore = result.tracks.length > 0 && result.tracks.length < result.total;
            set({ tracks: result.tracks, trackTotal: result.total, trackHasMore: hasMore, loadingMoreTracks: false });
            break;
          }
          case 'folders': {
            const folders = await api.libraryListFolders({ search: null, limit: 0, offset: 0 });
            if (seq !== routeSequence) return;
            set({ folders });
            break;
          }
          case 'folder': {
            const detail = await api.libraryListFolderTracks(route.path);
            if (seq !== routeSequence) return;
            set({ folderDetail: { path: route.path, label: route.label, tracks: detail.tracks } });
            break;
          }
          case 'albums': {
            const albums = await api.libraryListAlbums({ search: null, limit: 0, offset: 0 });
            if (seq !== routeSequence) return;
            set({ albums });
            break;
          }
          case 'album': {
            const detail = await api.libraryGetAlbum(route.key);
            if (seq !== routeSequence) return;
            set({ albumDetail: detail });
            break;
          }
          case 'genres': {
            const genres = await api.libraryListGenres({ search: null, limit: 0, offset: 0 });
            if (seq !== routeSequence) return;
            set({ genres });
            break;
          }
          case 'genre': {
            const detail = await api.libraryGetGenre(route.genre);
            if (seq !== routeSequence) return;
            set({ genreDetail: { genre: route.genre, tracks: detail.tracks } });
            break;
          }
          case 'artists': {
            const artists = await api.libraryListArtists({ search: null, limit: 0, offset: 0 });
            if (seq !== routeSequence) return;
            set({ artists });
            break;
          }
          case 'artist': {
            const detail = await api.libraryGetArtist(route.artist);
            if (seq !== routeSequence) return;
            set({ artistDetail: detail });
            break;
          }
          case 'recent': {
            const recentTracks = await api.libraryListRecent({ search: null, limit: 200, offset: 0 });
            if (seq !== routeSequence) return;
            set({ recentTracks });
            break;
          }
          case 'favorites': {
            const favoriteTracks = await api.libraryListFavorites({ search: null, limit: 2000, offset: 0 });
            if (seq !== routeSequence) return;
            set({ favoriteTracks });
            break;
          }
          case 'playlists': {
            const playlists = await api.playlistsList();
            if (seq !== routeSequence) return;
            set({ playlists });
            break;
          }
          case 'playlist': {
            const detail = await api.playlistsGet(route.id);
            if (seq !== routeSequence) return;
            set({ playlistDetail: detail });
            break;
          }
          case 'search': {
            const query = route.query;
            const browse = { search: query, limit: 100, offset: 0 };
            const [trackResult, albums, artists] = await Promise.all([
              api.libraryQueryTracks({ search: query, filter: 'all', sort: 'title', descending: false, limit: 200, offset: 0 }),
              api.libraryListAlbums(browse),
              api.libraryListArtists(browse),
            ]);
            if (seq !== routeSequence) return;
            set({ searchResults: { query, tracks: trackResult.tracks, albums, artists } });
            break;
          }
          default:
            break;
        }
      } catch (error) {
        if (seq === routeSequence) notify('error', '读取内容失败', humanizeError(error));
      } finally {
        if (seq === routeSequence) set({ loading: false });
      }
    },

    loadMoreLibraryTracks: async () => {
      const state = get();
      if (state.route.name !== 'library' || !state.trackHasMore || libraryPageLoading) return;
      libraryPageLoading = true;
      const routeToken = routeSequence;
      const offset = state.tracks.length;
      set({ loadingMoreTracks: true });
      try {
        const result = await api.libraryQueryTracks({
          search: null,
          filter: state.libraryFilter,
          sort: state.librarySort,
          descending: state.libraryDesc,
          limit: LIBRARY_PAGE_SIZE,
          offset,
        });
        // A filter/sort/route change invalidates this page request.
        if (routeToken !== routeSequence || get().route.name !== 'library') return;
        const existing = get().tracks;
        const seen = new Set(existing.map((track) => track.id));
        const appended = result.tracks.filter((track) => !seen.has(track.id));
        const next = appended.length > 0 ? [...existing, ...appended] : existing;
        const hasMore = result.tracks.length > 0 && next.length < result.total;
        set({ tracks: next, trackTotal: result.total, trackHasMore: hasMore });
      } catch (error) {
        if (routeToken === routeSequence) notify('error', '续载曲库失败', humanizeError(error));
      } finally {
        if (routeToken === routeSequence) {
          libraryPageLoading = false;
          set({ loadingMoreTracks: false });
        }
      }
    },

    refreshRouteData: async () => {
      await get().loadRouteData(get().route, true);
    },

    refreshPlaylists: async () => {
      try {
        const playlists = await api.playlistsList();
        set((state) => ({
          playlists,
          counts: { ...state.counts, playlists: playlists.length },
        }));
        return playlists;
      } catch {
        return get().playlists;
      }
    },

    refreshProviderData: async () => {
      const boot = await api.bootstrap();
      set({
        providers: boot.providers,
        cloudChannels: boot.cloud_channels,
        counts: boot.library_counts,
      });
    },

    setLibraryFilter: (filter) => {
      set({ libraryFilter: filter });
      if (get().route.name === 'library') void get().loadRouteData({ name: 'library' }, true);
    },

    setLibrarySort: (sort, descending) => {
      const nextDesc =
        descending !== undefined
          ? descending
          : sort === 'added' || sort === 'last_played' || sort === 'play_count';
      set({ librarySort: sort, libraryDesc: nextDesc });
      if (get().route.name === 'library') void get().loadRouteData({ name: 'library' }, true);
    },

    toggleLibrarySortDir: () => {
      set((state) => ({ libraryDesc: !state.libraryDesc }));
      if (get().route.name === 'library') void get().loadRouteData({ name: 'library' }, true);
    },

    setLibraryView: async (view) => {
      await get().settingsUpdate({ appearance: { library_view: view } });
    },

    toggleFavorite: async (trackId, desired) => {
      const current = get();
      const target =
        current.tracks.find((t) => t.id === trackId) ??
        current.favoriteTracks.find((t) => t.id === trackId) ??
        current.recentTracks.find((t) => t.id === trackId) ??
        current.albumDetail?.tracks.find((t) => t.id === trackId) ??
        current.artistDetail?.tracks.find((t) => t.id === trackId) ??
        current.genreDetail?.tracks.find((t) => t.id === trackId) ??
        current.folderDetail?.tracks.find((t) => t.id === trackId) ??
        current.playlistDetail?.tracks.find((t) => t.id === trackId) ??
        current.searchResults?.tracks.find((t) => t.id === trackId);
      const nextFavorite = desired ?? !(target?.favorite ?? false);
      const updateList = (list: Track[]) => list.map((t) => (t.id === trackId ? { ...t, favorite: nextFavorite } : t));
      set((state) => ({
        tracks: updateList(state.tracks),
        favoriteTracks:
          state.route.name === 'favorites' && !nextFavorite
            ? state.favoriteTracks.filter((t) => t.id !== trackId)
            : state.favoriteTracks.map((t) => (t.id === trackId ? { ...t, favorite: nextFavorite } : t)),
        recentTracks: updateList(state.recentTracks),
        searchResults: state.searchResults
          ? { ...state.searchResults, tracks: updateList(state.searchResults.tracks) }
          : null,
        albumDetail: state.albumDetail ? { ...state.albumDetail, tracks: updateList(state.albumDetail.tracks) } : null,
        artistDetail: state.artistDetail ? { ...state.artistDetail, tracks: updateList(state.artistDetail.tracks) } : null,
        genreDetail: state.genreDetail ? { ...state.genreDetail, tracks: updateList(state.genreDetail.tracks) } : null,
        folderDetail: state.folderDetail ? { ...state.folderDetail, tracks: updateList(state.folderDetail.tracks) } : null,
        playlistDetail: state.playlistDetail ? { ...state.playlistDetail, tracks: updateList(state.playlistDetail.tracks) } : null,
      }));
      try {
        await api.librarySetFavorite(trackId, nextFavorite);
        if (nextFavorite) notify('success', '已加入我的收藏', target?.title ?? '');
        else notify('info', '已取消收藏', target?.title ?? '');
      } catch (error) {
        // Re-read the route so optimistic state cannot drift from the backend.
        await get().refreshRouteData();
        notify('error', '更新收藏失败', humanizeError(error));
      }
    },

    createPlaylist: async (name, description, open = false) => {
      try {
        const playlist = await api.playlistsCreate(name, description ?? null);
        await get().refreshPlaylists();
        notify('success', '歌单已创建', playlist.name);
        if (open) get().navigate({ name: 'playlist', id: playlist.id });
        return playlist;
      } catch (error) {
        notify('error', '创建歌单失败', humanizeError(error));
        throw error;
      }
    },

    renamePlaylist: async (id, name) => {
      try {
        await api.playlistsRename(id, name);
        await get().refreshPlaylists();
        if (get().route.name === 'playlist') await get().refreshRouteData();
        notify('success', '歌单已重命名', name.trim());
      } catch (error) {
        notify('error', '重命名失败', humanizeError(error));
      }
    },

    deletePlaylist: async (id) => {
      try {
        await api.playlistsDelete(id);
        await get().refreshPlaylists();
        notify('info', '歌单已删除', '曲目仍保留在音乐库中');
        get().navigate({ name: 'playlists' });
      } catch (error) {
        notify('error', '删除歌单失败', humanizeError(error));
      }
    },

    addTracksToPlaylist: async (playlistId, trackIds) => {
      try {
        await api.playlistsAddTracks(playlistId, trackIds);
        await get().refreshPlaylists();
        if (get().route.name === 'playlist' && (get().route as { name: 'playlist'; id: string }).id === playlistId) {
          await get().refreshRouteData();
        }
        const playlist = get().playlists.find((p) => p.id === playlistId);
        notify('success', '已添加到歌单', `${playlist?.name ?? ''} · ${trackIds.length} 首曲目`);
      } catch (error) {
        notify('error', '添加曲目失败', humanizeError(error));
        throw error;
      }
    },

    removeTracksFromPlaylist: async (playlistId, trackIds) => {
      try {
        await api.playlistsRemoveTracks(playlistId, trackIds);
        await get().refreshPlaylists();
        if (get().route.name === 'playlist') await get().refreshRouteData();
        notify('info', '已从歌单移除', `${trackIds.length} 首曲目`);
      } catch (error) {
        notify('error', '移除曲目失败', humanizeError(error));
      }
    },

    movePlaylistTrack: async (playlistId, fromIndex, toIndex, trackId) => {
      try {
        await api.playlistsMoveTrack(playlistId, fromIndex, toIndex, trackId);
        if (get().route.name === 'playlist') await get().refreshRouteData();
      } catch (error) {
        notify('error', '调整曲目顺序失败', humanizeError(error));
      }
    },

  };
}
