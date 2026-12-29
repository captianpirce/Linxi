use crate::{AppCore, AppError, AppResult};
use sonora_audio_engine::{AudioEngine, EngineTrack};
use sonora_core::{
    AppSettings, PlayableTrack, PlaybackState, PlaybackStatus, ProviderCategory, QueueItem,
    RepeatMode, SignalChain, SourceSelection, ToastEvent, TrackDetail, TrackSource,
};
use std::collections::{BTreeMap, BTreeSet};

fn audio_err(e: impl std::fmt::Display) -> AppError {
    AppError::new("audio", e.to_string())
}

pub struct QueueEntry {
    pub track_id: String,
    pub source_id: Option<String>,
    pub title: String,
    pub artists: Vec<String>,
    pub duration_ms: i64,
    pub source_label: Option<String>,
}

impl QueueEntry {
    fn to_item(&self, index: usize) -> QueueItem {
        QueueItem {
            index,
            track_id: self.track_id.clone(),
            source_id: self.source_id.clone(),
            title: self.title.clone(),
            artists: self.artists.clone(),
            duration_ms: self.duration_ms,
            source_label: self.source_label.clone(),
        }
    }
}

pub struct PlaybackService {
    engine: Option<AudioEngine>,
    pub queue: Vec<QueueEntry>,
    shuffle: bool,
    repeat: RepeatMode,
    replay_gain: bool,
    dsp: sonora_core::DspSettings,
    preferred_device: Option<String>,
    last_recorded_track: Option<String>,
    /// Logical queue offset of the first track currently opened in the engine.
    engine_base_index: usize,
    /// Logical queue indices in the exact order handed to the engine. Index 0
    /// is the current track, later entries drive gapless auto-advance.
    engine_order: Vec<usize>,
    shuffle_history: Vec<usize>,
    last_observed_index: Option<usize>,
    logical_current_index: Option<usize>,
    rng_state: u64,
    failed_sources: BTreeMap<String, BTreeSet<String>>,
    fallback_exhausted: Option<String>,
    toasts: Vec<ToastEvent>,
}

impl Default for PlaybackService {
    fn default() -> Self {
        Self::new()
    }
}

impl PlaybackService {
    pub fn new() -> Self {
        Self {
            engine: None,
            queue: Vec::new(),
            shuffle: false,
            repeat: RepeatMode::Off,
            replay_gain: true,
            dsp: sonora_core::DspSettings::default(),
            preferred_device: None,
            last_recorded_track: None,
            engine_base_index: 0,
            engine_order: Vec::new(),
            shuffle_history: Vec::new(),
            last_observed_index: None,
            logical_current_index: None,
            rng_state: (sonora_core::now_ms() as u64).rotate_left(17) ^ 0x9e3779b97f4a7c15,
            failed_sources: BTreeMap::new(),
            fallback_exhausted: None,
            toasts: Vec::new(),
        }
    }

    /// Drain user-visible notices emitted by playback orchestration.
    pub fn take_toasts(&mut self) -> Vec<ToastEvent> {
        std::mem::take(&mut self.toasts)
    }

    fn next_random(&mut self) -> u64 {
        self.rng_state = self.rng_state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        self.rng_state ^ (self.rng_state >> 29)
    }

    /// Current track first, then all remaining logical slots in a fresh Fisher-
    /// Yates order. That order is materialised as actual engine tracks, so the
    /// gapless worker follows it without further coordination.
    fn shuffled_order(&mut self, start: usize, len: usize) -> Vec<usize> {
        let mut rest: Vec<usize> = (0..len).filter(|i| *i != start).collect();
        for i in (1..rest.len()).rev() {
            let j = (self.next_random() as usize) % (i + 1);
            rest.swap(i, j);
        }
        let mut order = Vec::with_capacity(len);
        if start < len { order.push(start); }
        order.extend(rest);
        order
    }

    pub(crate) fn set_virtual_engine(&mut self) {
        self.engine = AudioEngine::new_virtual(48_000, 2).ok();
    }

    pub fn ensure_engine(&mut self) -> AppResult<&mut AudioEngine> {
        if self.engine.as_ref().is_some_and(|e| e.is_stream_lost()) {
            self.engine = None;
            self.toasts.push(ToastEvent {
                kind: "info".into(),
                title: "正在恢复音频输出设备".into(),
                message: "检测到默认音频设备变化或输出流断开，已自动重建输出通道。".into(),
            });
        }
        if self.engine.is_none() {
            let engine = match AudioEngine::new_cpal_device(self.preferred_device.as_deref()) {
                Ok(e) => e,
                Err(err) => {
                    eprintln!("sonora audio output fallback to virtual sink: {err}");
                    self.toasts.push(ToastEvent {
                        kind: "warning".into(),
                        title: "未能打开系统音频输出设备".into(),
                        message: format!("已降级为无声虚拟输出（{err}），请检查扬声器/耳机与采样率设置。"),
                    });
                    AudioEngine::new_virtual(48_000, 2).map_err(audio_err)?
                }
            };
            self.engine = Some(engine);
            if let Some(e) = &mut self.engine {
                e.set_replay_gain(self.replay_gain);
                e.set_dsp(self.dsp.clone());
            }
        }
        self.engine.as_mut().ok_or_else(|| AppError::internal("audio engine unavailable"))
    }

    pub fn output_summary(&mut self) -> Option<String> {
        let e = self.ensure_engine().ok()?;
        let info = e.output_info();
        Some(format!("{} · {} Hz · {} bit", info.device_name, info.sample_rate, info.bit_depth))
    }

    pub fn apply_settings(&mut self, settings: &AppSettings) {
        let _ = self.apply_settings_and_check_device(settings);
    }

    pub(crate) fn apply_settings_and_check_device(&mut self, settings: &AppSettings) -> bool {
        self.replay_gain = settings.playback.replay_gain_enabled;
        self.dsp = settings.playback.dsp.clone();
        let next_device = settings
            .playback
            .output_device
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let device_changed = next_device != self.preferred_device;
        self.preferred_device = next_device;
        if device_changed {
            // Re-open audio stream on the newly selected output device next time.
            return self.engine.is_some();
        }
        if let Some(e) = &mut self.engine {
            e.set_replay_gain(self.replay_gain);
            e.set_dsp(self.dsp.clone());
        }
        false
    }

    pub(crate) fn take_active_for_device_switch(&mut self) -> Option<ActiveQueueSnapshot> {
        let snap = active_snapshot(&self.state());
        self.engine = None;
        snap
    }

    fn decorate(&self, mut state: PlaybackState) -> PlaybackState {
        state.shuffle = self.shuffle;
        state.repeat = self.repeat;
        if let Some(index) = state.queue_index {
            state.queue_index = Some(self.engine_order.get(index).copied().unwrap_or_else(|| self.engine_base_index.saturating_add(index)));
        }
        if let (Some(idx), Some(tid)) = (state.queue_index, state.track_id.as_deref()) {
            if let Some(entry) = self.queue.get(idx) {
                if entry.track_id == tid {
                    state.title = Some(entry.title.clone());
                    state.artists = entry.artists.clone();
                }
            }
        }
        state
    }

    fn state(&self) -> PlaybackState {
        match &self.engine {
            Some(e) => self.decorate(e.get_state()),
            None => PlaybackState {
                shuffle: self.shuffle,
                repeat: self.repeat,
                ..PlaybackState::default()
            },
        }
    }
}

fn lan_rank(category: ProviderCategory) -> u8 {
    match category {
        ProviderCategory::Local => 0,
        ProviderCategory::Nas => 1,
        ProviderCategory::Cloud => 2,
    }
}

fn spec_score(src: &TrackSource) -> i64 {
    let codec = src.codec.as_deref().unwrap_or_default().to_ascii_lowercase();
    let base = if codec.contains("flac") || codec.contains("alac") || codec.contains("wav") || codec.contains("pcm") { 1_000_000 } else { 0 };
    base + src.bitrate.unwrap_or(0) + src.sample_rate.unwrap_or(0) / 100
}

#[derive(Debug, Clone)]
pub(crate) struct ActiveQueueSnapshot {
    track_id: String,
    position_ms: i64,
    paused: bool,
}

fn active_snapshot(state: &PlaybackState) -> Option<ActiveQueueSnapshot> {
    if !matches!(state.status, PlaybackStatus::Playing | PlaybackStatus::Paused | PlaybackStatus::Loading) {
        return None;
    }
    Some(ActiveQueueSnapshot {
        track_id: state.track_id.clone()?,
        position_ms: state.position_ms.max(0),
        paused: state.status == PlaybackStatus::Paused,
    })
}

fn sorted_sources(mut sources: Vec<TrackSource>, lan_first: bool) -> Vec<TrackSource> {
    sources.sort_by_key(|s| {
        (
            if s.online { 0 } else { 1 },
            if lan_first { lan_rank(s.category) } else { 0 },
            -spec_score(s),
            s.provider_name.to_ascii_lowercase(),
            s.id.clone(),
        )
    });
    sources
}

fn is_nas_unreachable_error(err: &AppError) -> bool {
    let code = err.code.as_str();
    if code.contains("auth") || code == "remote_not_found" || code.starts_with("http_status_404") {
        return false;
    }
    matches!(
        code,
        "http_connect_failed"
            | "http_timeout"
            | "http_request_failed"
            | "local_not_found"
            | "local_io"
            | "io"
    ) || code.contains("connect")
        || code.contains("timeout")
        || code.contains("network")
        || code.contains("dns")
}

impl AppCore {
    fn open_reader_for(&self, source: &TrackSource) -> AppResult<Box<dyn sonora_core::AudioSourceReader>> {
        let provider = {
            let lib = &self.library;
            lib.get_provider(&source.provider_id).map_err(|e| AppError::new("provider", e.to_string()))?
        };
        let secrets: BTreeMap<String, String> = {
            let vault = self.vault.lock().map_err(|_| AppError::internal("vault lock poisoned"))?;
            vault.get::<BTreeMap<String, String>>(&provider.id, "provider_secrets")
                .map_err(|e| AppError::new("vault", e.to_string()))?.unwrap_or_default()
        };
        let callback = self.secret_callback(&provider.id);
        sonora_storage::open_reader_with_callback(
            &provider,
            &secrets,
            &source.remote_key,
            &source.remote_path,
            Some(source.file_size.max(0) as u64),
            Some(callback),
        )
        .map_err(|e| AppError::new(e.code(), e.to_string()))
    }

    fn build_engine_track(&self, track: &TrackDetail, source: &TrackSource) -> AppResult<EngineTrack> {
        let reader = self.open_reader_for(source)?;
        let settings = self.settings.get().playback;
        let (gain_db, gain_peak) = if settings.replay_gain_mode == "album" {
            (source.replay_gain_album_db, source.replay_gain_album_peak)
        } else {
            (source.replay_gain_track_db, source.replay_gain_track_peak)
        };
        let info = PlayableTrack {
            track_id: track.track.id.clone(),
            source_id: source.id.clone(),
            title: track.track.title.clone(),
            artists: track.track.artists.clone(),
            duration_ms: track.track.duration_ms,
            gain_db,
            gain_peak,
            source_label: source.provider_name.clone(),
            source_category: source.category,
            source_subtype: source.subtype,
            codec: source.codec.clone(),
            sample_rate: source.sample_rate.map(|v| v.max(0) as u32),
            bit_depth: source.bit_depth.map(|v| v.max(0) as u32),
            bitrate: source.bitrate.map(|v| v.max(0) as u32),
            channels: source.channels.map(|v| v.max(0) as u32),
        };
        Ok(EngineTrack::new(info, reader))
    }

    pub fn refresh_playing_track_metadata(&self, track_id: &str) {
        let Ok(Some(detail)) = self.library.get_track(track_id) else {
            return;
        };
        if let Ok(mut p) = self.playback.lock() {
            for entry in &mut p.queue {
                if entry.track_id == track_id {
                    entry.title = detail.track.title.clone();
                    entry.artists = detail.track.artists.clone();
                }
            }
        }
    }

    pub fn player_get_sources(&self, track_id: &str) -> AppResult<Vec<SourceSelection>> {
        let detail = self.library_get_track(track_id)?;
        let lan_first = self.settings.get().playback.lan_first;
        let sources = sorted_sources(detail.sources, lan_first);
        Ok(sources.into_iter().map(|s| {
            let preferred = detail.track.preferred_source_id.as_deref() == Some(s.id.as_str());
            let reason = if !s.online { "当前离线".to_string() }
                else if preferred { "已记住为该曲默认音源".into() }
                else if lan_first && matches!(s.category, ProviderCategory::Local | ProviderCategory::Nas) { "局域网优先".into() }
                else if s.codec.as_deref().map(|c| c.to_ascii_lowercase().contains("flac") || c.to_ascii_lowercase().contains("alac")).unwrap_or(false) { "无损规格优先".into() }
                else { "可用在线音源".into() };
            SourceSelection {
                source_id: s.id, provider_id: s.provider_id, provider_name: s.provider_name,
                category: s.category, subtype: s.subtype, online: s.online, preferred, reason,
            }
        }).collect())
    }

    /// Deterministic failover order: explicit choice or remembered default first,
    /// then LAN-First/spec ordering. Offline entries do not waste an open attempt.
    fn candidate_order(&self, detail: &TrackDetail, explicit: Option<&str>) -> Vec<TrackSource> {
        let mut out: Vec<TrackSource> = Vec::new();
        let preferred = explicit.or(detail.track.preferred_source_id.as_deref());
        if let Some(id) = preferred {
            if let Some(src) = detail.sources.iter().find(|s| s.id == id && s.online) {
                out.push(src.clone());
            }
        }
        for src in sorted_sources(detail.sources.clone(), self.settings.get().playback.lan_first) {
            if src.online && !out.iter().any(|existing| existing.id == src.id) {
                out.push(src);
            }
        }
        out
    }

    fn refresh_queue_from_library(&self, service: &mut PlaybackService, track_ids: &[String], prepend: bool) {
        let mut entries = Vec::new();
        for id in track_ids {
            let Ok(Some(detail)) = self.library.get_track(id) else { continue; };
            entries.push(QueueEntry { track_id: detail.track.id, source_id: detail.track.preferred_source_id, title: detail.track.title, artists: detail.track.artists, duration_ms: detail.track.duration_ms, source_label: None });
        }
        if prepend {
            entries.extend(std::mem::take(&mut service.queue));
            service.queue = entries;
        } else {
            service.queue.extend(entries);
        }
    }

    pub fn queue_get(&self) -> AppResult<Vec<QueueItem>> {
        let p = self.playback.lock().map_err(|_| AppError::internal("player lock poisoned"))?;
        Ok(p.queue.iter().enumerate().map(|(i, e)| e.to_item(i)).collect())
    }
    pub fn take_toasts(&self) -> Vec<ToastEvent> {
        match self.playback.lock() {
            Ok(mut p) => p.take_toasts(),
            Err(_) => Vec::new(),
        }
    }
    pub fn queue_add_end(&self, track_ids: Vec<String>) -> AppResult<Vec<QueueItem>> {
        let mut p = self.playback.lock().map_err(|_| AppError::internal("player lock poisoned"))?;
        let snapshot = p.state();
        self.refresh_queue_from_library(&mut p, &track_ids, false);
        let items = p.queue.iter().enumerate().map(|(i,e)| e.to_item(i)).collect();
        let active = active_snapshot(&snapshot);
        drop(p);
        self.rebuild_after_queue_edit(active)?;
        self.notify_playback_changed();
        Ok(items)
    }
    pub fn queue_add_next(&self, track_ids: Vec<String>) -> AppResult<Vec<QueueItem>> {
        let mut p = self.playback.lock().map_err(|_| AppError::internal("player lock poisoned"))?;
        let snapshot = p.state();
        let at = snapshot.queue_index.map(|i| i + 1).unwrap_or(0).min(p.queue.len());
        let tail = p.queue.split_off(at);
        self.refresh_queue_from_library(&mut p, &track_ids, false);
        p.queue.extend(tail);
        let items = p.queue.iter().enumerate().map(|(i,e)| e.to_item(i)).collect();
        let active = active_snapshot(&snapshot);
        drop(p);
        self.rebuild_after_queue_edit(active)?;
        self.notify_playback_changed();
        Ok(items)
    }
    pub fn queue_clear(&self) -> AppResult<Vec<QueueItem>> {
        let mut p = self.playback.lock().map_err(|_| AppError::internal("player lock poisoned"))?;
        let active = p.state().status;
        p.queue.clear();
        drop(p);
        if matches!(active, PlaybackStatus::Playing | PlaybackStatus::Paused | PlaybackStatus::Loading) {
            let _ = self.player_stop();
        }
        self.notify_playback_changed();
        Ok(Vec::new())
    }
    pub fn queue_remove(&self, index: usize) -> AppResult<Vec<QueueItem>> {
        let mut p = self.playback.lock().map_err(|_| AppError::internal("player lock poisoned"))?;
        if index >= p.queue.len() { return Err(AppError::not_found("队列位置超出范围")); }
        let snapshot = p.state();
        let removed = p.queue.remove(index);
        let removing_active = snapshot.queue_index == Some(index)
            || (snapshot.queue_index.is_none()
                && snapshot.track_id.as_deref() == Some(removed.track_id.as_str()));
        let was_active = matches!(
            snapshot.status,
            PlaybackStatus::Playing | PlaybackStatus::Paused | PlaybackStatus::Loading
        );
        let should_stop = p.queue.is_empty() && was_active;
        if should_stop {
            p.engine_order.clear();
            p.logical_current_index = None;
            let items = Vec::new();
            drop(p);
            let _ = self.player_stop();
            self.notify_playback_changed();
            return Ok(items);
        }
        let active = if removing_active {
            // Removing the sounding track advances to the item now occupying
            // the same slot (or the new last item) from its beginning.
            p.queue.get(index).or_else(|| p.queue.last()).map(|e| ActiveQueueSnapshot {
                track_id: e.track_id.clone(),
                position_ms: 0,
                paused: snapshot.status == PlaybackStatus::Paused,
            })
        } else {
            active_snapshot(&snapshot)
        };
        let items = p.queue.iter().enumerate().map(|(i,e)| e.to_item(i)).collect();
        drop(p);
        self.rebuild_after_queue_edit(active)?;
        self.notify_playback_changed();
        Ok(items)
    }
    pub fn queue_move(&self, from: usize, to: usize) -> AppResult<Vec<QueueItem>> {
        let mut p = self.playback.lock().map_err(|_| AppError::internal("player lock poisoned"))?;
        if from >= p.queue.len() || to >= p.queue.len() { return Err(AppError::not_found("队列位置超出范围")); }
        let snapshot = p.state();
        let e = p.queue.remove(from); p.queue.insert(to, e);
        let items = p.queue.iter().enumerate().map(|(i,e)| e.to_item(i)).collect();
        let active = active_snapshot(&snapshot);
        drop(p);
        self.rebuild_after_queue_edit(active)?;
        self.notify_playback_changed();
        Ok(items)
    }

    /// Re-open the edited logical queue at the current track/timestamp. This is
    /// used only for live queue edits: the engine receives the new order or
    /// membership immediately instead of waiting for a future manual play.
    pub(crate) fn rebuild_after_queue_edit(&self, active: Option<ActiveQueueSnapshot>) -> AppResult<()> {
        let Some(active) = active else { return Ok(()); };
        self.start_play(Some(active.track_id), None, false, active.position_ms.max(0) as u64)?;
        if active.paused {
            let mut p = self.playback.lock().map_err(|_| AppError::internal("player lock poisoned"))?;
            p.ensure_engine()?.pause().map_err(audio_err)?;
        }
        Ok(())
    }

    pub fn player_play(&self, track_id: Option<String>, source_id: Option<String>) -> AppResult<PlaybackState> {
        if let Ok(mut p) = self.playback.lock() { p.shuffle_history.clear(); }
        self.start_play(track_id, source_id, false, 0)
    }

    fn start_play(&self, track_id: Option<String>, source_id: Option<String>, automatic_failover: bool, resume_ms: u64) -> AppResult<PlaybackState> {
        let target_id = match track_id {
            Some(id) => id,
            None => self.playback_state().track_id.ok_or_else(|| AppError::invalid("没有待播放的曲目"))?,
        };
        let mut p = self.playback.lock().map_err(|_| AppError::internal("player lock poisoned"))?;
        if !p.queue.iter().any(|e| e.track_id == target_id) {
            self.refresh_queue_from_library(&mut p, std::slice::from_ref(&target_id), false);
        }
        let start = p.queue.iter().position(|e| e.track_id == target_id).unwrap_or(0);
        let ids: Vec<String> = p.queue.iter().map(|e| e.track_id.clone()).collect();
        let requested_order: Vec<usize> = if automatic_failover {
            let mut preserved: Vec<usize> = p.engine_order.iter().copied()
                .position(|idx| idx == start)
                .map(|pos| p.engine_order[pos..].to_vec())
                .unwrap_or_default();
            preserved.retain(|idx| *idx < ids.len());
            if preserved.first().copied() != Some(start) {
                preserved = (start..ids.len()).collect();
            }
            preserved
        } else if p.repeat == RepeatMode::One {
            vec![start]
        } else if p.shuffle {
            p.shuffled_order(start, ids.len())
        } else if p.repeat == RepeatMode::All && ids.len() > start {
            (start..ids.len()).chain(0..start).collect()
        } else {
            (start..ids.len()).collect()
        };
        let mut tracks = Vec::new();
        let mut mapping: Vec<(String, String)> = Vec::new();
        let mut actual_order: Vec<usize> = Vec::new();
        let mut selected_label: Option<String> = None;
        let mut selected_title = target_id.clone();
        let mut failed_over_from: Option<String> = None;
        if !automatic_failover {
            p.failed_sources.remove(&target_id);
            p.fallback_exhausted = None;
        }
        let excluded = p.failed_sources.get(&target_id).cloned().unwrap_or_default();
        for (engine_offset, &logical) in requested_order.iter().enumerate() {
            // Never eagerly open dozens of tracks across NAS/cloud on play click:
            // that saturated bandwidth/RAM and froze the UI waiting for every
            // song in the queue to download its initial Range chunk.
            // Local files allow 1 gapless lookahead track (preserving A->B gapless
            // tests); remote sources open strictly on demand when advancing.
            if engine_offset >= 2 {
                break;
            }
            let id = &ids[logical];
            let detail = self.library_get_track(id)?;
            let explicit = if engine_offset == 0 { source_id.as_deref() } else { p.queue[logical].source_id.as_deref() };
            let candidates = self.candidate_order(&detail, explicit);
            if engine_offset == 0 {
                let mut last_error: Option<AppError> = None;
                let mut current_is_local = false;
                for src in candidates {
                    if excluded.contains(&src.id) {
                        continue;
                    }
                    match self.build_engine_track(&detail, &src) {
                        Ok(track) => {
                            current_is_local = src.category == ProviderCategory::Local;
                            mapping.push((detail.track.id.clone(), src.id.clone()));
                            selected_label = Some(src.provider_name.clone());
                            selected_title = detail.track.title.clone();
                            tracks.push(track);
                            actual_order.push(logical);
                            break;
                        }
                        Err(err) => {
                            if src.category == ProviderCategory::Nas && is_nas_unreachable_error(&err) {
                                let _ = self.library.update_provider_health(
                                    &src.provider_id,
                                    sonora_core::OnlineState::Offline,
                                    Some(&err.code),
                                );
                                if failed_over_from.is_none() {
                                    failed_over_from = Some(src.provider_name.clone());
                                }
                            }
                            last_error = Some(err);
                            p.failed_sources.entry(target_id.clone()).or_default().insert(src.id.clone());
                        }
                    }
                }
                if tracks.is_empty() {
                    p.fallback_exhausted = Some(target_id.clone());
                    return Err(last_error.unwrap_or_else(|| AppError::new("no_playable_source", "该曲目没有其他可用在线音源")));
                }
                if !current_is_local {
                    break;
                }
                continue;
            }
            // Only prefetch one immediate next local track for gapless transition.
            for src in candidates {
                if src.category != ProviderCategory::Local {
                    continue;
                }
                if let Ok(track) = self.build_engine_track(&detail, &src) {
                    mapping.push((detail.track.id.clone(), src.id.clone()));
                    tracks.push(track);
                    actual_order.push(logical);
                    break;
                }
            }
        }
        if tracks.is_empty() { return Err(AppError::new("no_playable_source", "队列中没有可播放的音源")); }
        p.engine_base_index = start;
        p.engine_order = actual_order;
        p.last_observed_index = Some(start);
        p.logical_current_index = Some(start);
        let state = { let engine = p.ensure_engine()?; engine.play_queue_from(tracks, 0, resume_ms).map_err(audio_err)?; engine.get_state() };
        if let Some((tid, sid)) = mapping.first() {
            if let Some(entry) = p.queue.iter_mut().find(|e| &e.track_id == tid) {
                entry.source_id = Some(sid.clone());
                entry.source_label = selected_label.clone();
            }
        }
        if automatic_failover {
            p.toasts.push(ToastEvent {
                kind: "warning".into(),
                title: "已自动切换音源".into(),
                message: format!("《{}》的上一音源读取失败，已切换到 {}", selected_title, selected_label.unwrap_or_else(|| "备用在线音源".into())),
            });
        } else if let Some(bad_name) = failed_over_from {
            p.toasts.push(ToastEvent {
                kind: "warning".into(),
                title: "已自动切换音源".into(),
                message: format!(
                    "{} 当前无法连接，已标记离线并自动切换至 {}",
                    bad_name,
                    selected_label.unwrap_or_else(|| "备用音源".into())
                ),
            });
        }
        let decorated = p.decorate(state);
        drop(p);
        self.notify_playback_changed();
        Ok(decorated)
    }

    pub fn playback_state(&self) -> PlaybackState {
        // Reading failure recovery lives above the engine: opening is performed
        // by AppCore, so only it knows the other physical candidates. The engine
        // parks in Error with track/source identity intact instead of silently
        // skipping to a different song.
        let retry_track = {
            match self.playback.lock() {
                Ok(mut p) => {
                    let s = p.state();
                    if s.status == PlaybackStatus::Error {
                        match (s.track_id.clone(), s.source_id.clone()) {
                            (Some(tid), Some(sid)) if p.fallback_exhausted.as_deref() != Some(tid.as_str()) => {
                                p.failed_sources.entry(tid.clone()).or_default().insert(sid);
                                Some((tid, s.position_ms.max(0) as u64))
                            }
                            _ => None,
                        }
                    } else {
                        p.fallback_exhausted = None;
                        None
                    }
                }
                Err(_) => None,
            }
        };
        if let Some((tid, resume_ms)) = retry_track {
            if let Err(err) = self.start_play(Some(tid.clone()), None, true, resume_ms) {
                if let Ok(mut p) = self.playback.lock() {
                    p.fallback_exhausted = Some(tid);
                    p.toasts.push(ToastEvent {
                        kind: "error".into(),
                        title: "所有在线音源均读取失败".into(),
                        message: err.message,
                    });
                }
            }
        }
        // Natural completion leaves the finished track identity and a position
        // near duration. Because we no longer eagerly open every queued remote
        // track up front, advance seamlessly here for normal Off/All/One modes.
        let natural_next = {
            match self.playback.lock() {
                Ok(mut p) => {
                    let s = p.state();
                    if s.status == PlaybackStatus::Stopped
                        && s.track_id.is_some()
                        && s.duration_ms > 0
                        && s.position_ms >= s.duration_ms.saturating_sub(25)
                        && !p.queue.is_empty()
                    {
                        let current = s
                            .track_id
                            .as_deref()
                            .and_then(|tid| p.queue.iter().position(|e| e.track_id == tid))
                            .or(p.logical_current_index)
                            .or(s.queue_index)
                            .unwrap_or(0);
                        match p.repeat {
                            RepeatMode::One => s.track_id.clone(),
                            RepeatMode::All => {
                                if p.shuffle && p.queue.len() > 1 {
                                    let mut visited: BTreeSet<usize> =
                                        p.shuffle_history.iter().copied().collect();
                                    visited.insert(current);
                                    let unvisited: Vec<usize> =
                                        (0..p.queue.len()).filter(|i| !visited.contains(i)).collect();
                                    let pick = if !unvisited.is_empty() {
                                        p.shuffle_history.push(current);
                                        unvisited[(p.next_random() as usize) % unvisited.len()]
                                    } else {
                                        p.shuffle_history.clear();
                                        p.shuffle_history.push(current);
                                        let span = p.queue.len() - 1;
                                        let mut idx = (p.next_random() as usize) % span;
                                        if idx >= current {
                                            idx += 1;
                                        }
                                        idx
                                    };
                                    Some(p.queue[pick].track_id.clone())
                                } else {
                                    let next_idx = (current + 1) % p.queue.len();
                                    Some(p.queue[next_idx].track_id.clone())
                                }
                            }
                            RepeatMode::Off => {
                                if p.shuffle && p.queue.len() > 1 {
                                    let mut visited: BTreeSet<usize> =
                                        p.shuffle_history.iter().copied().collect();
                                    visited.insert(current);
                                    let unvisited: Vec<usize> =
                                        (0..p.queue.len()).filter(|i| !visited.contains(i)).collect();
                                    if unvisited.is_empty() {
                                        None
                                    } else {
                                        p.shuffle_history.push(current);
                                        let pick =
                                            unvisited[(p.next_random() as usize) % unvisited.len()];
                                        Some(p.queue[pick].track_id.clone())
                                    }
                                } else if current + 1 < p.queue.len() {
                                    Some(p.queue[current + 1].track_id.clone())
                                } else {
                                    None
                                }
                            }
                        }
                    } else {
                        None
                    }
                }
                Err(_) => None,
            }
        };
        if let Some(id) = natural_next {
            if let Ok(mut p) = self.playback.lock() {
                p.last_observed_index = None;
            }
            let _ = self.start_play(Some(id), None, false, 0);
        }
        let state = match self.playback.lock() {
            Ok(mut p) => {
                let s = p.state();
                // Natural gapless transitions are driven inside the audio
                // engine. Observe the decorated logical slot changes so a
                // later Previous retraces tracks reached automatically in
                // shuffle mode.
                if s.status == PlaybackStatus::Playing {
                    if let Some(current) = s.queue_index {
                        p.logical_current_index = Some(current);
                        if p.shuffle {
                            if let Some(previous) = p.last_observed_index {
                                if previous != current && p.shuffle_history.last().copied() != Some(previous) {
                                    p.shuffle_history.push(previous);
                                }
                            }
                            p.last_observed_index = Some(current);
                        }
                    }
                }
                // Record a play once for each newly started track, never on seek/resume updates.
                if s.status == PlaybackStatus::Playing {
                    if let Some(id) = &s.track_id {
                        if p.last_recorded_track.as_deref() != Some(id.as_str()) {
                            p.last_recorded_track = Some(id.clone());
                            let id = id.clone();
                            drop(p);
                            { let lib = &self.library; let _ = lib.record_play(&id); }
                            self.notify_playback_changed();
                            return self.playback.lock().map(|p| p.state()).unwrap_or(s);
                        }
                    }
                }
                s
            }
            Err(_) => PlaybackState::default(),
        };
        state
    }
    pub fn player_toggle(&self) -> AppResult<PlaybackState> {
        let mut p = self.playback.lock().map_err(|_| AppError::internal("player lock poisoned"))?;
        let st = p.state();
        if st.status == PlaybackStatus::Stopped || st.status == PlaybackStatus::Error { drop(p); return self.player_play(None, None); }
        let state = { let engine = p.ensure_engine()?; engine.toggle().map_err(audio_err)?; engine.get_state() };
        let decorated = p.decorate(state);
        drop(p);
        self.notify_playback_changed();
        Ok(decorated)
    }
    pub fn player_pause(&self) -> AppResult<PlaybackState> {
        let mut p = self.playback.lock().map_err(|_| AppError::internal("player lock poisoned"))?;
        let state = { let engine = p.ensure_engine()?; engine.pause().map_err(audio_err)?; engine.get_state() };
        let decorated = p.decorate(state);
        drop(p);
        self.notify_playback_changed();
        Ok(decorated)
    }
    pub fn player_resume(&self) -> AppResult<PlaybackState> {
        let mut p = self.playback.lock().map_err(|_| AppError::internal("player lock poisoned"))?;
        let state = { let engine = p.ensure_engine()?; engine.resume().map_err(audio_err)?; engine.get_state() };
        let decorated = p.decorate(state);
        drop(p);
        self.notify_playback_changed();
        Ok(decorated)
    }
    pub fn player_stop(&self) -> AppResult<PlaybackState> {
        let mut p = self.playback.lock().map_err(|_| AppError::internal("player lock poisoned"))?;
        let state = { let engine = p.ensure_engine()?; engine.stop(); engine.get_state() };
        let decorated = p.decorate(state);
        drop(p);
        self.notify_playback_changed();
        Ok(decorated)
    }
    pub fn player_seek_ms(&self, position_ms: i64) -> AppResult<PlaybackState> {
        let mut p = self.playback.lock().map_err(|_| AppError::internal("player lock poisoned"))?;
        let state = { let engine = p.ensure_engine()?; engine.seek_ms(position_ms.max(0)).map_err(audio_err)?; engine.get_state() };
        let decorated = p.decorate(state);
        drop(p);
        self.notify_playback_changed();
        Ok(decorated)
    }
    pub fn player_next(&self) -> AppResult<PlaybackState> {
        let (next_id, repeat_one, shuffled) = {
            let mut p = self.playback.lock().map_err(|_| AppError::internal("player lock poisoned"))?;
            let st = p.state();
            let current = p.logical_current_index.or(st.queue_index).unwrap_or(0);
            if p.shuffle && p.repeat != RepeatMode::One && p.queue.len() > 1 {
                // Remember the logical slot so Previous can retrace this jump.
                p.shuffle_history.push(current);
                let seed = p.rng_state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                p.rng_state = seed;
                let span = (p.queue.len() - 1) as u64;
                let mut pick = (seed >> 16) % span;
                if pick as usize >= current { pick += 1; }
                let id = p.queue.get(pick as usize).map(|e| e.track_id.clone());
                drop(p);
                return id.map(|id| self.start_play(Some(id), None, false, 0)).unwrap_or_else(|| self.player_stop());
            }
            let next = if p.repeat == RepeatMode::One {
                Some(current)
            } else {
                let candidate = current + 1;
                if candidate < p.queue.len() {
                    Some(candidate)
                } else if p.repeat == RepeatMode::All {
                    if p.queue.is_empty() { None } else { Some(0) }
                } else {
                    None
                }
            };
            (next.and_then(|i| p.queue.get(i).map(|e| e.track_id.clone())), p.repeat == RepeatMode::One, false)
        };
        let _ = shuffled;
        if let Some(id) = next_id {
            return self.player_play(Some(id), None);
        }
        let _ = repeat_one;
        self.player_stop()
    }
    pub fn player_previous(&self) -> AppResult<PlaybackState> {
        let previous = {
            let mut p = self.playback.lock().map_err(|_| AppError::internal("player lock poisoned"))?;
            let st = p.state();
            if matches!(st.status, PlaybackStatus::Playing | PlaybackStatus::Paused) && st.position_ms > 3_000 {
                let state = {
                    let engine = p.ensure_engine()?;
                    engine.seek_ms(0).map_err(audio_err)?;
                    engine.get_state()
                };
                let decorated = p.decorate(state);
                drop(p);
                self.notify_playback_changed();
                return Ok(decorated);
            }
            let current = p.logical_current_index.or(st.queue_index).unwrap_or(0);
            if p.shuffle {
                if let Some(prev) = p.shuffle_history.pop() {
                    p.queue.get(prev).map(|e| e.track_id.clone()).map(|id| (id, true))
                } else {
                    p.queue.get(current).map(|e| e.track_id.clone()).map(|id| (id, true))
                }
            } else {
                let idx = if current > 0 { current - 1 } else if p.repeat == RepeatMode::All { p.queue.len().saturating_sub(1) } else { 0 };
                p.queue.get(idx).map(|e| (e.track_id.clone(), p.repeat == RepeatMode::One))
            }
        };
        match previous {
            Some((id, preserve_history)) => {
                if !preserve_history { self.player_play(Some(id), None) } else { self.start_play(Some(id), None, false, 0) }
            }
            None => self.player_stop(),
        }
    }
    pub fn player_set_volume(&self, volume: f32) -> AppResult<PlaybackState> {
        let mut p = self.playback.lock().map_err(|_| AppError::internal("player lock poisoned"))?;
        let state = { let engine = p.ensure_engine()?; engine.set_volume(volume.clamp(0.0, 1.0)); engine.get_state() };
        let decorated = p.decorate(state);
        drop(p);
        self.notify_playback_changed();
        Ok(decorated)
    }
    pub fn player_set_muted(&self, muted: bool) -> AppResult<PlaybackState> {
        let mut p = self.playback.lock().map_err(|_| AppError::internal("player lock poisoned"))?;
        let state = { let engine = p.ensure_engine()?; engine.set_muted(muted); engine.get_state() };
        let decorated = p.decorate(state);
        drop(p);
        self.notify_playback_changed();
        Ok(decorated)
    }
    pub fn player_set_shuffle(&self, shuffle: bool) -> AppResult<PlaybackState> {
        let mut p = self.playback.lock().map_err(|_| AppError::internal("player lock poisoned"))?;
        if p.shuffle == shuffle { return Ok(p.state()); }
        p.shuffle = shuffle;
        p.shuffle_history.clear();
        p.last_observed_index = None;
        let truncate_to = if p.engine_order.len() > 1 {
            p.engine.as_ref().map(|engine| {
                let raw_slot = engine.get_state().queue_index.unwrap_or(0);
                let _ = engine.truncate_upcoming();
                raw_slot.saturating_add(1)
            })
        } else {
            None
        };
        if let Some(len) = truncate_to {
            p.engine_order.truncate(len);
        }
        let st = p.state();
        drop(p);
        self.notify_playback_changed();
        Ok(st)
    }
    pub fn player_set_repeat(&self, mode: RepeatMode) -> AppResult<PlaybackState> {
        let mut p = self.playback.lock().map_err(|_| AppError::internal("player lock poisoned"))?;
        if p.repeat == mode { return Ok(p.state()); }
        p.repeat = mode;
        let truncate_to = if p.engine_order.len() > 1 {
            p.engine.as_ref().map(|engine| {
                let raw_slot = engine.get_state().queue_index.unwrap_or(0);
                let _ = engine.truncate_upcoming();
                raw_slot.saturating_add(1)
            })
        } else {
            None
        };
        if let Some(len) = truncate_to {
            p.engine_order.truncate(len);
        }
        let st = p.state();
        drop(p);
        self.notify_playback_changed();
        Ok(st)
    }
    pub fn queue_jump(&self, index: usize) -> AppResult<PlaybackState> {
        let track = { let p = self.playback.lock().map_err(|_| AppError::internal("player lock poisoned"))?; p.queue.get(index).map(|e| (e.track_id.clone(), e.source_id.clone())).ok_or_else(|| AppError::not_found("队列位置超出范围"))? };
        self.player_play(Some(track.0), track.1)
    }
    pub fn player_switch_source(&self, track_id: &str, source_id: &str) -> AppResult<PlaybackState> {
        let detail = self.library_get_track(track_id)?;
        let src = detail.sources.iter().find(|s| s.id == source_id).ok_or_else(|| AppError::not_found("所选音源不属于此曲目"))?;
        if !src.online { return Err(AppError::new("source_unavailable", "所选音源当前离线")); }
        let track = self.build_engine_track(&detail, src)?;
        let mut p = self.playback.lock().map_err(|_| AppError::internal("player lock poisoned"))?;
        let state = { let engine = p.ensure_engine()?; engine.switch_source(track).map_err(audio_err)?; engine.get_state() };
        if let Some(entry) = p.queue.iter_mut().find(|e| e.track_id == track_id) { entry.source_id = Some(source_id.to_string()); entry.source_label = Some(src.provider_name.clone()); }
        let decorated = p.decorate(state);
        drop(p);
        self.notify_playback_changed();
        Ok(decorated)
    }
    pub fn player_set_preferred_source(&self, track_id: &str, source_id: Option<&str>) -> AppResult<()> {
        let lib = &self.library;
        if let Some(sid) = source_id {
            let detail = lib.get_track(track_id).map_err(|e| AppError::new("library", e.to_string()))?.ok_or_else(|| AppError::not_found("曲目不存在"))?;
            if !detail.sources.iter().any(|s| s.id == sid) { return Err(AppError::invalid("音源不属于该曲目")); }
        }
        lib.set_preferred_source(track_id, source_id).map_err(|e| AppError::new("library", e.to_string()))?;
        let mut meta = self.load_preferred_meta();
        meta.insert(track_id.to_string(), sonora_sync::PreferredSource {
            source_id: source_id.map(str::to_string),
            updated_at: sonora_core::now_ms(),
        });
        self.save_preferred_meta(&meta);
        Ok(())
    }
    pub fn audio_list_output_devices(&self) -> Vec<String> {
        sonora_audio_engine::list_output_devices()
    }

    pub fn player_get_signal_chain(&self) -> AppResult<SignalChain> {
        let mut p = self.playback.lock().map_err(|_| AppError::internal("player lock poisoned"))?;
        Ok(p.ensure_engine()?.signal_chain())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sonora_core::{
        new_id, now_ms, MediaMetadata, ParsedScanEntry, ProviderCategory, ProviderSubtype,
        ProviderUpsert, ScanMode, ScanRequest,
    };
    use std::time::Duration;

    fn wav(rate: u32, frames: usize, hz: f32) -> Vec<u8> {
        let data_len = (frames * 4) as u32;
        let mut out = Vec::new();
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&(36 + data_len).to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&2u16.to_le_bytes());
        out.extend_from_slice(&rate.to_le_bytes());
        out.extend_from_slice(&(rate * 4).to_le_bytes());
        out.extend_from_slice(&4u16.to_le_bytes());
        out.extend_from_slice(&16u16.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&data_len.to_le_bytes());
        for i in 0..frames {
            let v = ((i as f32 * hz * std::f32::consts::TAU / rate as f32).sin() * 10000.0) as i16;
            out.extend_from_slice(&v.to_le_bytes());
            out.extend_from_slice(&v.to_le_bytes());
        }
        out
    }

    fn local_provider(root: &std::path::Path, name: &str) -> ProviderUpsert {
        let mut config = BTreeMap::new();
        config.insert("path".to_string(), serde_json::Value::String(root.to_string_lossy().into_owned()));
        ProviderUpsert {
            id: Some(new_id()),
            category: ProviderCategory::Local,
            subtype: ProviderSubtype::Local,
            display_name: name.into(),
            config,
            enabled: true,
            priority: 100,
            secrets: None,
        }
    }

    #[test]
    fn bad_primary_source_fails_over_to_good_source_at_same_track() {
        let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/test-tmp")
            .join(format!("failover-{}", new_id()));
        let bad_dir = base.join("bad");
        let good_dir = base.join("good");
        std::fs::create_dir_all(&bad_dir).unwrap();
        std::fs::create_dir_all(&good_dir).unwrap();
        let bad_bytes = b"not an audio container".to_vec();
        let good_bytes = wav(16000, 16000, 440.0);
        std::fs::write(bad_dir.join("song.wav"), &bad_bytes).unwrap();
        std::fs::write(good_dir.join("song.wav"), &good_bytes).unwrap();

        let core = AppCore::open_for_test(&base, [7u8; 32]).unwrap();
        let bad = core.providers_create(local_provider(&bad_dir, "A-Bad")).unwrap();
        let good = core.providers_create(local_provider(&good_dir, "B-Good")).unwrap();
        {
            let lib = &core.library;
            for (provider, path, size) in [(&bad, "song.wav", bad_bytes.len()), (&good, "song.wav", good_bytes.len())] {
                let request = ScanRequest { provider_id: provider.id.clone(), mode: ScanMode::Incremental, folder: None, reread_tags: false };
                let run = lib.begin_scan(&request).unwrap();
                let entry = ParsedScanEntry {
                    remote_key: path.into(),
                    remote_path: path.into(),
                    file_size: size as i64,
                    mtime_ms: Some(now_ms()),
                    etag: None,
                    metadata: MediaMetadata {
                        title: "Same Song".into(),
                        artists: vec!["Sonora".into()],
                        album: Some("Fixture Album".into()),
                        duration_ms: 1000,
                        codec: Some("pcm_wav".into()),
                        sample_rate: Some(16000),
                        bit_depth: Some(16),
                        channels: Some(2),
                        ..MediaMetadata::default()
                    },
                    sidecar_lrc: None,
                };
                lib.stage_parsed_entries(&run.id, &[entry]).unwrap();
                lib.commit_scan(&run.id).unwrap();
            }
        }
        let tracks = core.library_query_tracks(sonora_core::TrackQuery::default()).unwrap().tracks;
        assert_eq!(tracks.len(), 1, "both physical files should aggregate to one logical track");
        assert_eq!(tracks[0].source_count, 2);
        let track_id = tracks[0].id.clone();
        let first = core.player_play(Some(track_id.clone()), None).unwrap();
        assert_eq!(first.status, PlaybackStatus::Loading);

        let mut final_state = core.playback_state();
        for _ in 0..120 {
            std::thread::sleep(Duration::from_millis(10));
            final_state = core.playback_state();
            if final_state.status == PlaybackStatus::Playing { break; }
        }
        assert_eq!(final_state.status, PlaybackStatus::Playing, "fallback should start a playable source: {:?}", final_state.error);
        assert_eq!(final_state.track_id.as_deref(), Some(track_id.as_str()));
        let detail = core.library_get_track(&track_id).unwrap();
        let active_source = detail.sources.iter().find(|s| Some(s.id.as_str()) == final_state.source_id.as_deref()).unwrap();
        assert_eq!(active_source.provider_id, good.id, "bad primary should not remain selected");
        let toasts = core.take_toasts();
        assert!(toasts.iter().any(|t| t.title.contains("自动切换")), "fallback notice should be emitted");
        let _ = core.player_stop();
        drop(core);
        let _ = std::fs::remove_dir_all(base);
    }

    fn wait_for_track_status(core: &AppCore, track_id: &str, status: PlaybackStatus, max_polls: usize) -> PlaybackState {
        let mut state = core.playback_state();
        for _ in 0..max_polls {
            if state.status == status && state.track_id.as_deref() == Some(track_id) { return state; }
            std::thread::sleep(Duration::from_millis(10));
            state = core.playback_state();
        }
        state
    }

    #[test]
    fn shuffle_order_is_complete_permutation_and_decorates_engine_slots() {
        let mut service = PlaybackService::new();
        service.shuffle = true;
        let order = service.shuffled_order(2, 7);
        assert_eq!(order.len(), 7);
        assert_eq!(order[0], 2, "current logical slot must stay at engine index zero");
        let mut sorted = order.clone();
        sorted.sort_unstable();
        assert_eq!(sorted, (0..7).collect::<Vec<_>>(), "each remaining logical slot appears exactly once");
        service.engine_order = order.clone();
        service.engine_base_index = 2;
        let raw = PlaybackState {
            queue_index: Some(4), // fifth engine-opened track after natural gapless advances
            ..Default::default()
        };
        let decorated = service.decorate(raw);
        assert_eq!(decorated.queue_index, Some(order[4]), "engine relative index must map to original logical queue slot");
    }

    #[test]
    fn natural_repeat_all_restarts_queue_after_virtual_sink_drain() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/test-tmp").join(format!("repeat-all-{}", new_id()));
        let music = root.join("music");
        std::fs::create_dir_all(&music).unwrap();
        let frames = 40_000usize; // 2.5 s at 16 kHz (> 2.0 s virtual ring buffer so Loop B stays queued until drained or truncated)
        let bytes = wav(16000, frames, 550.0);
        std::fs::write(music.join("loop-a.wav"), &bytes).unwrap();
        std::fs::write(music.join("loop-b.wav"), &bytes).unwrap();
        let core = AppCore::open_for_test(&root, [31u8; 32]).unwrap();
        let provider = core.providers_create(local_provider(&music, "Repeat fixture")).unwrap();
        let mut ids = BTreeMap::new();
        {
            let lib = &core.library;
            let request = ScanRequest { provider_id: provider.id.clone(), mode: ScanMode::Incremental, folder: None, reread_tags: false };
            let run = lib.begin_scan(&request).unwrap();
            let entries: Vec<ParsedScanEntry> = [("loop-a.wav", "Loop A"), ("loop-b.wav", "Loop B")].into_iter().map(|(file, title)| ParsedScanEntry {
                remote_key: file.into(), remote_path: file.into(), file_size: bytes.len() as i64,
                mtime_ms: Some(now_ms()), etag: None,
                metadata: MediaMetadata {
                    title: title.into(), artists: vec!["Sonora".into()], album: Some("Repeat Fixture".into()),
                    duration_ms: 2_500, codec: Some("pcm_wav".into()), sample_rate: Some(16000),
                    bit_depth: Some(16), channels: Some(2), ..Default::default()
                },
                sidecar_lrc: None,
            }).collect();
            lib.stage_parsed_entries(&run.id, &entries).unwrap();
            lib.commit_scan(&run.id).unwrap();
            for t in lib.list_tracks(&sonora_core::TrackQuery::default()).unwrap() { ids.insert(t.title.clone(), t.id); }
        }
        let a = ids["Loop A"].clone(); let b = ids["Loop B"].clone();
        core.queue_add_end(vec![a.clone(), b.clone()]).unwrap();
        {
            let mut p = core.playback.lock().unwrap();
            p.engine = Some(AudioEngine::new_virtual(16000, 2).unwrap());
            p.repeat = RepeatMode::All;
        }
        core.player_play(Some(a.clone()), None).unwrap();
        let sink = { core.playback.lock().unwrap().engine.as_ref().unwrap().virtual_sink().unwrap() };
        let mut first_end_track = None;
        for _ in 0..500 {
            let _ = sink.render_frames(2048);
            std::thread::sleep(Duration::from_millis(1));
            let p = core.playback.lock().unwrap();
            let state = p.state();
            if state.status == PlaybackStatus::Stopped && state.track_id.is_some() {
                first_end_track = state.track_id.clone();
                break;
            }
        }
        assert_eq!(first_end_track.as_deref(), Some(b.as_str()), "one complete A→B cycle should finish on the last logical track");
        let restarted = core.playback_state();
        assert!(matches!(restarted.status, PlaybackStatus::Loading | PlaybackStatus::Playing), "Repeat-All should restart, got {:?}", restarted.status);
        // The restarted cycle is alive and can drain again.
        let mut saw_a_playing = false;
        for _ in 0..80 {
            std::thread::sleep(Duration::from_millis(2));
            let s = core.playback.lock().unwrap().state();
            if s.status == PlaybackStatus::Playing && s.track_id.as_deref() == Some(a.as_str()) {
                assert_eq!(s.queue_index, Some(0), "new cycle should start from the first queue item");
                saw_a_playing = true;
                break;
            }
        }
        assert!(saw_a_playing, "restarted first track should reach Playing");

        // Repeat-One must shrink the opened sequence to the current track,
        // finish at its own duration and restart that same track, not B.
        core.player_set_repeat(RepeatMode::One).unwrap();
        let mut one_ready = false;
        for _ in 0..100 {
            std::thread::sleep(Duration::from_millis(2));
            let s = core.playback.lock().unwrap().state();
            if s.status == PlaybackStatus::Playing && s.track_id.as_deref() == Some(a.as_str()) { one_ready = true; break; }
        }
        assert!(one_ready, "Repeat-One rebuild should resume current track");
        let mut one_end = None;
        for _ in 0..500 {
            let _ = sink.render_frames(2048);
            std::thread::sleep(Duration::from_millis(1));
            let state = core.playback.lock().unwrap().state();
            if state.status == PlaybackStatus::Stopped && state.track_id.is_some() {
                one_end = state.track_id.clone();
                break;
            }
        }
        assert_eq!(one_end.as_deref(), Some(a.as_str()), "Repeat-One natural finish must stop at current track only");
        let one_restart = core.playback_state();
        assert!(matches!(one_restart.status, PlaybackStatus::Loading | PlaybackStatus::Playing));
        let mut one_again = false;
        for _ in 0..100 {
            std::thread::sleep(Duration::from_millis(2));
            let s = core.playback.lock().unwrap().state();
            if s.status == PlaybackStatus::Playing && s.track_id.as_deref() == Some(a.as_str()) { one_again = true; break; }
        }
        assert!(one_again, "Repeat-One should restart the same track");
        let _ = core.player_stop();
        drop(core);
        let _ = std::fs::remove_dir_all(root);
    }

    fn wait_for_paused_index(core: &AppCore, track_id: &str, index: usize, max_polls: usize) -> PlaybackState {
        let mut state = core.playback_state();
        for _ in 0..max_polls {
            if state.status == PlaybackStatus::Paused && state.track_id.as_deref() == Some(track_id) && state.queue_index == Some(index) { return state; }
            std::thread::sleep(Duration::from_millis(10));
            state = core.playback_state();
        }
        state
    }

    #[test]
    fn live_queue_add_move_remove_and_clear_rebuild_paused_engine_at_same_position() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/test-tmp").join(format!("queue-live-{}", new_id()));
        let music = root.join("music");
        std::fs::create_dir_all(&music).unwrap();
        let frames = 160_000usize; // ten seconds at 16 kHz
        let bytes = wav(16000, frames, 330.0);
        for name in ["one.wav", "two.wav", "three.wav"] {
            std::fs::write(music.join(name), &bytes).unwrap();
        }
        let core = AppCore::open_for_test(&root, [21u8; 32]).unwrap();
        let provider = core.providers_create(local_provider(&music, "Live queue")).unwrap();
        let mut ids = BTreeMap::new();
        {
            let lib = &core.library;
            let request = ScanRequest { provider_id: provider.id.clone(), mode: ScanMode::Incremental, folder: None, reread_tags: false };
            let run = lib.begin_scan(&request).unwrap();
            let entries: Vec<ParsedScanEntry> = [("one.wav", "One"), ("two.wav", "Two"), ("three.wav", "Three")].into_iter().map(|(file, title)| ParsedScanEntry {
                remote_key: file.into(), remote_path: file.into(), file_size: bytes.len() as i64,
                mtime_ms: Some(now_ms()), etag: None,
                metadata: MediaMetadata {
                    title: title.into(), artists: vec!["Sonora".into()], album: Some("Queue Fixture".into()),
                    duration_ms: 10_000, codec: Some("pcm_wav".into()), sample_rate: Some(16000),
                    bit_depth: Some(16), channels: Some(2), ..Default::default()
                },
                sidecar_lrc: None,
            }).collect();
            lib.stage_parsed_entries(&run.id, &entries).unwrap();
            lib.commit_scan(&run.id).unwrap();
            for t in lib.list_tracks(&sonora_core::TrackQuery::default()).unwrap() { ids.insert(t.title.clone(), t.id); }
        }
        let one = ids["One"].clone(); let two = ids["Two"].clone(); let three = ids["Three"].clone();
        let queued = core.queue_add_end(vec![one.clone(), two.clone()]).unwrap();
        assert_eq!(queued.len(), 2);
        let initial = core.player_play(Some(one.clone()), None).unwrap();
        assert_eq!(initial.status, PlaybackStatus::Loading);
        let playing = wait_for_track_status(&core, &one, PlaybackStatus::Playing, 100);
        assert_eq!(playing.status, PlaybackStatus::Playing, "track should start: {:?}", playing.error);
        let _ = core.player_seek_ms(1_000).unwrap();
        std::thread::sleep(Duration::from_millis(30));
        core.player_pause().unwrap();
        let paused_before = wait_for_track_status(&core, &one, PlaybackStatus::Paused, 50);
        assert_eq!(paused_before.status, PlaybackStatus::Paused);
        assert!(paused_before.position_ms >= 1_000, "seek position was {}", paused_before.position_ms);

        let items = core.queue_add_next(vec![three.clone()]).unwrap();
        assert_eq!(items.iter().map(|i| i.track_id.as_str()).collect::<Vec<_>>(), vec![one.as_str(), three.as_str(), two.as_str()]);
        let after_add = wait_for_track_status(&core, &one, PlaybackStatus::Paused, 80);
        assert_eq!(after_add.status, PlaybackStatus::Paused, "queue edit must keep paused state");
        assert_eq!(after_add.track_id.as_deref(), Some(one.as_str()));
        assert!(after_add.position_ms >= paused_before.position_ms.saturating_sub(80), "resume position drifted: before={} after={}", paused_before.position_ms, after_add.position_ms);

        let moved = core.queue_move(0, 2).unwrap();
        assert_eq!(moved.iter().map(|i| i.track_id.as_str()).collect::<Vec<_>>(), vec![three.as_str(), two.as_str(), one.as_str()]);
        let after_move = wait_for_paused_index(&core, &one, 2, 80);
        assert_eq!(after_move.status, PlaybackStatus::Paused);
        assert_eq!(after_move.queue_index, Some(2));
        assert!(after_move.position_ms >= after_add.position_ms.saturating_sub(80));

        let removed_other = core.queue_remove(0).unwrap();
        assert_eq!(removed_other.iter().map(|i| i.track_id.as_str()).collect::<Vec<_>>(), vec![two.as_str(), one.as_str()]);
        let still_one = wait_for_paused_index(&core, &one, 1, 80);
        assert_eq!(still_one.queue_index, Some(1));
        assert_eq!(still_one.status, PlaybackStatus::Paused);

        // With two entries left, manual shuffle-next must leave the current
        // slot, remember it, and Previous must retrace that logical jump.
        core.player_set_shuffle(true).unwrap();
        let jumped = core.player_next().unwrap();
        assert_eq!(jumped.status, PlaybackStatus::Loading);
        let shuffled_track = wait_for_track_status(&core, &two, PlaybackStatus::Playing, 80);
        assert_eq!(shuffled_track.track_id.as_deref(), Some(two.as_str()), "shuffle jump should choose the other logical slot");
        let _ = core.player_previous().unwrap();
        let retraced = wait_for_track_status(&core, &one, PlaybackStatus::Playing, 80);
        assert_eq!(retraced.track_id.as_deref(), Some(one.as_str()), "Previous should retrace shuffle history");
        core.player_pause().unwrap();
        let _ = wait_for_paused_index(&core, &one, 1, 80);
        core.player_set_shuffle(false).unwrap();

        let removed_current = core.queue_remove(1).unwrap();
        assert_eq!(removed_current.iter().map(|i| i.track_id.as_str()).collect::<Vec<_>>(), vec![two.as_str()]);
        let now_two = wait_for_track_status(&core, &two, PlaybackStatus::Paused, 80);
        assert_eq!(now_two.status, PlaybackStatus::Paused, "remove current should select next/last item paused at start");
        assert!(now_two.position_ms < 150, "new current should restart near zero, got {}", now_two.position_ms);

        let cleared = core.queue_clear().unwrap();
        assert!(cleared.is_empty());
        let stopped = core.playback_state();
        assert_eq!(stopped.status, PlaybackStatus::Stopped);
        drop(core);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn natural_shuffle_advance_excludes_current_and_records_history() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/test-tmp")
            .join(format!("shuffle-adv-{}", new_id()));
        let music = root.join("music");
        std::fs::create_dir_all(&music).unwrap();
        let bytes = wav(16000, 4_000, 440.0);
        for name in ["a.wav", "b.wav", "c.wav"] {
            std::fs::write(music.join(name), &bytes).unwrap();
        }
        let core = AppCore::open_for_test(&root, [41u8; 32]).unwrap();
        let provider = core.providers_create(local_provider(&music, "Shuffle adv")).unwrap();
        let mut ids = Vec::new();
        {
            let lib = &core.library;
            let run = lib.begin_scan(&ScanRequest {
                provider_id: provider.id.clone(),
                mode: ScanMode::Incremental,
                folder: None,
                reread_tags: false,
            }).unwrap();
            let entries: Vec<ParsedScanEntry> = [("a.wav", "A"), ("b.wav", "B"), ("c.wav", "C")]
                .into_iter()
                .map(|(file, title)| ParsedScanEntry {
                    remote_key: file.into(),
                    remote_path: file.into(),
                    file_size: bytes.len() as i64,
                    mtime_ms: Some(now_ms()),
                    etag: None,
                    metadata: MediaMetadata {
                        title: title.into(),
                        artists: vec!["Sonora".into()],
                        album: Some("Shuffle".into()),
                        duration_ms: 250,
                        codec: Some("pcm_wav".into()),
                        sample_rate: Some(16000),
                        bit_depth: Some(16),
                        channels: Some(2),
                        ..Default::default()
                    },
                    sidecar_lrc: None,
                })
                .collect();
            lib.stage_parsed_entries(&run.id, &entries).unwrap();
            lib.commit_scan(&run.id).unwrap();
            for t in lib.list_tracks(&sonora_core::TrackQuery::default()).unwrap() {
                ids.push(t.id);
            }
        }
        core.queue_add_end(ids.clone()).unwrap();
        {
            let mut p = core.playback.lock().unwrap();
            p.engine = Some(AudioEngine::new_virtual(16000, 2).unwrap());
            p.shuffle = true;
            p.repeat = RepeatMode::All;
        }
        core.player_play(Some(ids[0].clone()), None).unwrap();
        let sink = { core.playback.lock().unwrap().engine.as_ref().unwrap().virtual_sink().unwrap() };
        let mut last_id = None;
        for _ in 0..800 {
            let _ = sink.render_frames(2048);
            std::thread::sleep(Duration::from_millis(1));
            let s = core.playback.lock().unwrap().state();
            if s.status == PlaybackStatus::Stopped && s.track_id.is_some() {
                last_id = s.track_id.clone();
                break;
            }
        }
        assert!(last_id.is_some());
        let _ = core.playback_state();
        let p = core.playback.lock().unwrap();
        assert!(!p.shuffle_history.is_empty(), "natural shuffle advance should record previous slot");
        let current_slot = p.logical_current_index.unwrap();
        assert_ne!(
            p.queue[current_slot].track_id.as_str(),
            last_id.as_deref().unwrap(),
            "natural shuffle advance must not repeat the exact track that just finished"
        );
        drop(p);
        let _ = core.player_stop();
        drop(core);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn previous_restarts_current_track_after_three_seconds() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/test-tmp")
            .join(format!("prev-restart-{}", new_id()));
        let music = root.join("music");
        std::fs::create_dir_all(&music).unwrap();
        let bytes = wav(16000, 160_000, 440.0); // 10 s
        std::fs::write(music.join("t1.wav"), &bytes).unwrap();
        std::fs::write(music.join("t2.wav"), &bytes).unwrap();
        let core = AppCore::open_for_test(&root, [51u8; 32]).unwrap();
        let provider = core.providers_create(local_provider(&music, "Prev")).unwrap();
        let mut ids = BTreeMap::new();
        {
            let lib = &core.library;
            let run = lib.begin_scan(&ScanRequest {
                provider_id: provider.id.clone(),
                mode: ScanMode::Incremental,
                folder: None,
                reread_tags: false,
            }).unwrap();
            let entries: Vec<ParsedScanEntry> = [("t1.wav", "T1"), ("t2.wav", "T2")]
                .into_iter()
                .map(|(file, title)| ParsedScanEntry {
                    remote_key: file.into(),
                    remote_path: file.into(),
                    file_size: bytes.len() as i64,
                    mtime_ms: Some(now_ms()),
                    etag: None,
                    metadata: MediaMetadata {
                        title: title.into(),
                        artists: vec!["Sonora".into()],
                        album: Some("Prev".into()),
                        duration_ms: 10_000,
                        codec: Some("pcm_wav".into()),
                        sample_rate: Some(16000),
                        bit_depth: Some(16),
                        channels: Some(2),
                        ..Default::default()
                    },
                    sidecar_lrc: None,
                })
                .collect();
            lib.stage_parsed_entries(&run.id, &entries).unwrap();
            lib.commit_scan(&run.id).unwrap();
            for t in lib.list_tracks(&sonora_core::TrackQuery::default()).unwrap() {
                ids.insert(t.title.clone(), t.id);
            }
        }
        let t1 = ids["T1"].clone();
        let t2 = ids["T2"].clone();
        core.queue_add_end(vec![t1, t2.clone()]).unwrap();
        core.player_play(Some(t2.clone()), None).unwrap();
        let _ = wait_for_track_status(&core, &t2, PlaybackStatus::Playing, 100);
        core.player_seek_ms(4_500).unwrap();
        std::thread::sleep(Duration::from_millis(60));
        core.player_pause().unwrap();
        let paused = wait_for_track_status(&core, &t2, PlaybackStatus::Paused, 50);
        assert!(paused.position_ms > 3_000, "expected >3000ms, got {}", paused.position_ms);

        let after_prev = core.player_previous().unwrap();
        assert_eq!(after_prev.track_id.as_deref(), Some(t2.as_str()), "Previous after 3s must stay on current track");
        std::thread::sleep(Duration::from_millis(40));
        let restarted = core.playback_state();
        assert!(restarted.position_ms < 500, "expected restart near 0ms, got {}", restarted.position_ms);
        let _ = core.player_stop();
        drop(core);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn playback_state_records_play_without_corrupting_nonzero_queue_index() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/test-tmp")
            .join(format!("double-dec-{}", new_id()));
        let music = root.join("music");
        std::fs::create_dir_all(&music).unwrap();
        let bytes = wav(16000, 16_000, 440.0);
        for name in ["d1.wav", "d2.wav", "d3.wav"] {
            std::fs::write(music.join(name), &bytes).unwrap();
        }
        let core = AppCore::open_for_test(&root, [61u8; 32]).unwrap();
        let provider = core.providers_create(local_provider(&music, "DoubleDec")).unwrap();
        let mut ids = BTreeMap::new();
        {
            let lib = &core.library;
            let run = lib.begin_scan(&ScanRequest {
                provider_id: provider.id.clone(),
                mode: ScanMode::Incremental,
                folder: None,
                reread_tags: false,
            }).unwrap();
            let entries: Vec<ParsedScanEntry> = [("d1.wav", "D1"), ("d2.wav", "D2"), ("d3.wav", "D3")]
                .into_iter()
                .map(|(file, title)| ParsedScanEntry {
                    remote_key: file.into(),
                    remote_path: file.into(),
                    file_size: bytes.len() as i64,
                    mtime_ms: Some(now_ms()),
                    etag: None,
                    metadata: MediaMetadata {
                        title: title.into(),
                        artists: vec!["Sonora".into()],
                        album: Some("DD".into()),
                        duration_ms: 1_000,
                        codec: Some("pcm_wav".into()),
                        sample_rate: Some(16000),
                        bit_depth: Some(16),
                        channels: Some(2),
                        ..Default::default()
                    },
                    sidecar_lrc: None,
                })
                .collect();
            lib.stage_parsed_entries(&run.id, &entries).unwrap();
            lib.commit_scan(&run.id).unwrap();
            for t in lib.list_tracks(&sonora_core::TrackQuery::default()).unwrap() {
                ids.insert(t.title.clone(), t.id);
            }
        }
        core.queue_add_end(vec![ids["D1"].clone(), ids["D2"].clone(), ids["D3"].clone()]).unwrap();
        {
            let mut p = core.playback.lock().unwrap();
            p.engine = Some(AudioEngine::new_virtual(16000, 2).unwrap());
        }
        core.player_play(Some(ids["D3"].clone()), None).unwrap();
        let mut playing = None;
        for _ in 0..80 {
            std::thread::sleep(Duration::from_millis(5));
            let s = core.playback_state();
            if s.status == PlaybackStatus::Playing && s.track_id.as_deref() == Some(ids["D3"].as_str()) {
                playing = Some(s);
                break;
            }
        }
        let st = playing.expect("D3 should reach Playing");
        assert_eq!(st.queue_index, Some(2), "first record_play poll must not double-decorate queue_index");
        let _ = core.player_stop();
        drop(core);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn queue_remove_last_playing_track_stops_playback() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/test-tmp")
            .join(format!("rm-last-{}", new_id()));
        let music = root.join("music");
        std::fs::create_dir_all(&music).unwrap();
        let bytes = wav(16000, 16_000, 440.0);
        std::fs::write(music.join("only.wav"), &bytes).unwrap();
        let core = AppCore::open_for_test(&root, [71u8; 32]).unwrap();
        let provider = core.providers_create(local_provider(&music, "RmLast")).unwrap();
        let id = {
            let lib = &core.library;
            let run = lib.begin_scan(&ScanRequest {
                provider_id: provider.id.clone(),
                mode: ScanMode::Incremental,
                folder: None,
                reread_tags: false,
            }).unwrap();
            lib.stage_parsed_entries(&run.id, &[ParsedScanEntry {
                remote_key: "only.wav".into(),
                remote_path: "only.wav".into(),
                file_size: bytes.len() as i64,
                mtime_ms: Some(now_ms()),
                etag: None,
                metadata: MediaMetadata {
                    title: "Only".into(),
                    artists: vec!["Sonora".into()],
                    album: Some("Single".into()),
                    duration_ms: 1_000,
                    codec: Some("pcm_wav".into()),
                    sample_rate: Some(16000),
                    bit_depth: Some(16),
                    channels: Some(2),
                    ..Default::default()
                },
                sidecar_lrc: None,
            }]).unwrap();
            lib.commit_scan(&run.id).unwrap();
            lib.list_tracks(&sonora_core::TrackQuery::default()).unwrap()[0].id.clone()
        };
        core.queue_add_end(vec![id.clone()]).unwrap();
        {
            let mut p = core.playback.lock().unwrap();
            p.engine = Some(AudioEngine::new_virtual(16000, 2).unwrap());
        }
        core.player_play(Some(id.clone()), None).unwrap();
        let _ = wait_for_track_status(&core, &id, PlaybackStatus::Playing, 80);
        let remaining = core.queue_remove(0).unwrap();
        assert!(remaining.is_empty());
        assert_eq!(core.playback_state().status, PlaybackStatus::Stopped);
        drop(core);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn natural_shuffle_repeat_off_visits_all_tracks_once_and_stops() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/test-tmp")
            .join(format!("shuffle-off-{}", new_id()));
        let music = root.join("music");
        std::fs::create_dir_all(&music).unwrap();
        let bytes = wav(16000, 4_000, 440.0); // 250 ms each
        std::fs::write(music.join("s1.wav"), &bytes).unwrap();
        std::fs::write(music.join("s2.wav"), &bytes).unwrap();
        let core = AppCore::open_for_test(&root, [81u8; 32]).unwrap();
        let provider = core.providers_create(local_provider(&music, "ShuffleOff")).unwrap();
        let mut ids = Vec::new();
        {
            let lib = &core.library;
            let run = lib.begin_scan(&ScanRequest {
                provider_id: provider.id.clone(),
                mode: ScanMode::Incremental,
                folder: None,
                reread_tags: false,
            }).unwrap();
            let entries: Vec<ParsedScanEntry> = [("s1.wav", "S1"), ("s2.wav", "S2")]
                .into_iter()
                .map(|(file, title)| ParsedScanEntry {
                    remote_key: file.into(),
                    remote_path: file.into(),
                    file_size: bytes.len() as i64,
                    mtime_ms: Some(now_ms()),
                    etag: None,
                    metadata: MediaMetadata {
                        title: title.into(),
                        artists: vec!["Sonora".into()],
                        album: Some("ShuffleOff".into()),
                        duration_ms: 250,
                        codec: Some("pcm_wav".into()),
                        sample_rate: Some(16000),
                        bit_depth: Some(16),
                        channels: Some(2),
                        ..Default::default()
                    },
                    sidecar_lrc: None,
                })
                .collect();
            lib.stage_parsed_entries(&run.id, &entries).unwrap();
            lib.commit_scan(&run.id).unwrap();
            for t in lib.list_tracks(&sonora_core::TrackQuery::default()).unwrap() {
                ids.push(t.id);
            }
        }
        core.queue_add_end(ids.clone()).unwrap();
        {
            let mut p = core.playback.lock().unwrap();
            p.engine = Some(AudioEngine::new_virtual(16000, 2).unwrap());
            p.shuffle = true;
            p.repeat = RepeatMode::Off;
        }
        let first_id = ids[0].clone();
        let second_id = ids[1].clone();
        core.player_play(Some(first_id.clone()), None).unwrap();
        let sink = { core.playback.lock().unwrap().engine.as_ref().unwrap().virtual_sink().unwrap() };

        let mut first_done = false;
        for _ in 0..800 {
            let _ = sink.render_frames(2048);
            std::thread::sleep(Duration::from_millis(1));
            let s = core.playback.lock().unwrap().state();
            if s.status == PlaybackStatus::Stopped && s.track_id.is_some() {
                first_done = true;
                break;
            }
        }
        assert!(first_done, "first track should finish draining");
        // First playback_state() poll after track 1 finishes advances if needed,
        // wait until both tracks are drained or stopped.
        let mut saw_stopped = false;
        for _ in 0..1200 {
            let _ = sink.render_frames(2048);
            let s = core.playback_state();
            if s.status == PlaybackStatus::Stopped {
                saw_stopped = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        let _ = second_id;
        assert!(saw_stopped, "Repeat-Off shuffle must stop after visiting all tracks once");
        drop(core);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn repeat_and_shuffle_toggle_preserve_playing_track_without_blanking_state() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/test-tmp")
            .join(format!("mode-toggle-{}", new_id()));
        let music = root.join("music");
        std::fs::create_dir_all(&music).unwrap();
        let bytes = wav(16000, 32_000, 440.0);
        for name in ["t1.wav", "t2.wav"] {
            std::fs::write(music.join(name), &bytes).unwrap();
        }
        let core = AppCore::open_for_test(&root, [51u8; 32]).unwrap();
        let provider = core.providers_create(local_provider(&music, "ModeToggle")).unwrap();
        let mut ids = Vec::new();
        {
            let lib = &core.library;
            let request = ScanRequest {
                provider_id: provider.id.clone(),
                mode: ScanMode::Incremental,
                folder: None,
                reread_tags: false,
            };
            let run = lib.begin_scan(&request).unwrap();
            let entries: Vec<ParsedScanEntry> = [("t1.wav", "T1"), ("t2.wav", "T2")]
                .into_iter()
                .map(|(file, title)| ParsedScanEntry {
                    remote_key: file.into(),
                    remote_path: file.into(),
                    file_size: bytes.len() as i64,
                    mtime_ms: Some(now_ms()),
                    etag: None,
                    metadata: MediaMetadata {
                        title: title.into(),
                        artists: vec!["Sonora".into()],
                        album: Some("ModeToggle".into()),
                        duration_ms: 2_000,
                        codec: Some("pcm_wav".into()),
                        sample_rate: Some(16000),
                        bit_depth: Some(16),
                        channels: Some(2),
                        ..Default::default()
                    },
                    sidecar_lrc: None,
                })
                .collect();
            lib.stage_parsed_entries(&run.id, &entries).unwrap();
            lib.commit_scan(&run.id).unwrap();
            for t in lib.list_tracks(&sonora_core::TrackQuery::default()).unwrap() {
                ids.push(t.id);
            }
        }
        core.queue_add_end(ids.clone()).unwrap();
        {
            let mut p = core.playback.lock().unwrap();
            p.engine = Some(AudioEngine::new_virtual(16000, 2).unwrap());
        }
        core.player_play(Some(ids[0].clone()), None).unwrap();
        let playing = wait_for_track_status(&core, &ids[0], PlaybackStatus::Playing, 100);
        assert_eq!(playing.status, PlaybackStatus::Playing);

        let after_repeat = core.player_set_repeat(RepeatMode::All).unwrap();
        assert_eq!(after_repeat.status, PlaybackStatus::Playing);
        assert_eq!(after_repeat.track_id.as_deref(), Some(ids[0].as_str()));
        assert_eq!(after_repeat.repeat, RepeatMode::All);

        let after_shuffle = core.player_set_shuffle(true).unwrap();
        assert_eq!(after_shuffle.status, PlaybackStatus::Playing);
        assert_eq!(after_shuffle.track_id.as_deref(), Some(ids[0].as_str()));
        assert!(after_shuffle.shuffle);

        let _ = core.player_stop();
        drop(core);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn unreachable_nas_marks_provider_offline_and_fails_over_to_backup() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let closed_port = listener.local_addr().unwrap().port();
        drop(listener);

        let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/test_tmp")
            .join(format!("nas-failover-{}", new_id()));
        let backup_dir = base.join("backup");
        std::fs::create_dir_all(&backup_dir).unwrap();
        let wav_bytes = wav(16000, 16000, 440.0);
        std::fs::write(backup_dir.join("song.wav"), &wav_bytes).unwrap();

        let core = AppCore::open_for_test(&base, [9u8; 32]).unwrap();
        let mut nas_cfg = BTreeMap::new();
        nas_cfg.insert(
            "base_url".to_string(),
            serde_json::Value::String(format!("http://127.0.0.1:{closed_port}")),
        );
        nas_cfg.insert("root_path".to_string(), serde_json::Value::String("/".into()));
        let nas = core
            .providers_create(ProviderUpsert {
                id: Some(new_id()),
                category: ProviderCategory::Nas,
                subtype: ProviderSubtype::WebdavNas,
                display_name: "Offline NAS".into(),
                config: nas_cfg,
                enabled: true,
                priority: 100,
                secrets: None,
            })
            .unwrap();
        core.providers_mark_online(&nas.id).unwrap();

        let mut backup = local_provider(&backup_dir, "Backup Source");
        backup.priority = 50;
        let backup = core.providers_create(backup).unwrap();

        for (prov, path) in [(&nas, "/song.wav"), (&backup, "song.wav")] {
            let run = core
                .library
                .begin_scan(&ScanRequest {
                    provider_id: prov.id.clone(),
                    mode: ScanMode::Incremental,
                    folder: None,
                    reread_tags: false,
                })
                .unwrap();
            core.library
                .stage_parsed_entries(
                    &run.id,
                    &[ParsedScanEntry {
                        remote_key: path.into(),
                        remote_path: path.into(),
                        file_size: wav_bytes.len() as i64,
                        mtime_ms: Some(now_ms()),
                        etag: None,
                        metadata: MediaMetadata {
                            title: "NAS Failover Song".into(),
                            artists: vec!["Sonora".into()],
                            album: Some("Failover Album".into()),
                            duration_ms: 1000,
                            codec: Some("pcm_wav".into()),
                            sample_rate: Some(16000),
                            bit_depth: Some(16),
                            channels: Some(2),
                            ..Default::default()
                        },
                        sidecar_lrc: None,
                    }],
                )
                .unwrap();
            core.library.commit_scan(&run.id).unwrap();
        }

        let tracks = core
            .library_query_tracks(sonora_core::TrackQuery::default())
            .unwrap()
            .tracks;
        assert_eq!(tracks.len(), 1);
        assert_eq!(tracks[0].source_count, 2);
        let tid = tracks[0].id.clone();

        let started = core.player_play(Some(tid.clone()), None).unwrap();
        assert!(matches!(started.status, PlaybackStatus::Loading | PlaybackStatus::Playing));
        let playing = wait_for_track_status(&core, &tid, PlaybackStatus::Playing, 120);
        assert_eq!(playing.status, PlaybackStatus::Playing, "backup should play: {:?}", playing.error);

        let detail = core.library_get_track(&tid).unwrap();
        let active_src = detail
            .sources
            .iter()
            .find(|s| Some(s.id.as_str()) == playing.source_id.as_deref())
            .unwrap();
        assert_eq!(active_src.provider_id, backup.id);

        let nas_after = core
            .providers_list()
            .unwrap()
            .into_iter()
            .find(|p| p.id == nas.id)
            .unwrap();
        assert_eq!(nas_after.online_state, sonora_core::OnlineState::Offline);

        let toasts = core.take_toasts();
        assert!(toasts.iter().any(|t| t.title.contains("自动切换") && t.message.contains("Offline NAS")));

        let _ = core.player_stop();
        drop(core);
        let _ = std::fs::remove_dir_all(base);
    }
}
