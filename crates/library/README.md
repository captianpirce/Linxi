# sonora-library

SQLite + lofty music library for Sonora. All blocking methods take `&self` and
recover mutex poison instead of panicking.

## Core API

- Open: `Library::open(path)`, `Library::open_with_artwork(path, artwork_dir)`,
  `Library::open_in_memory()`, `set_artwork_dir`, `artwork_dir`.
- Providers: `list_providers`, `list_enabled_providers`, `get_provider`,
  `create_provider`, `update_provider`, `delete_provider`, `set_provider_enabled`,
  `update_provider_health`, `set_provider_generation`, `list_provider_directories`,
  `set_provider_directories`.
- Scan: `begin_scan`, `scan_local`, `scan_local_run`,
  `stage_parsed_entries`, `stage_parsed_entries_with_options`, `commit_scan`,
  `fail_scan`, `cancel_scan`, `get_scan_run`, `list_scan_runs`.
- Tracks: `list_tracks` / `query_tracks`, `query_tracks_scoped`, `count_tracks`,
  `get_track`, `get_source`, `sources_for_track`, `set_preferred_source`.
- Browse: `list_artists`, `list_albums`, `list_genres`, `tracks_by_artist`,
  `tracks_by_album`, `tracks_by_genre`, `tracks_in_folder`, `list_folders`,
  `browse_folder`, `recent_tracks`, `favorite_tracks`, `set_favorite`,
  `record_play`, `record_play_at`, `library_counts`.
- Lyrics/art: `get_lyrics`, `set_source_provider_lyrics`, `parse_lrc`,
  `track_artwork`, `artwork_bytes`, `artwork_path`.
- Playlists: `create_playlist`, `get_playlist` (`Result<Option<Playlist>>`),
  `list_playlists`, `update_playlist`, `delete_playlist`, `add_playlist_track`,
  `insert_playlist_track`, `remove_playlist_track`, `move_playlist_track`,
  `playlist_tracks`.
- Snapshot: `export_snapshot`, `export_snapshot_json`, `import_snapshot`,
  `import_snapshot_json`.

## Scan semantics

- Generations are allocated per provider as
  `max(committed_scan_gen, max(scan_run.generation)) + 1`. Only a successful
  `commit_scan` advances `committed_scan_gen`.
- Local Incremental/Folder scans skip lofty for files whose size and mtime
  match the existing source; those entries become `touch` staging rows. Full
  mode and `ScanRequest.reread_tags` always re-read tags. Remote staging uses
  the same conservative size + mtime/etag comparison unless `force_update`,
  Full mode, or `reread_tags` is set.
- Stale sources are deleted only inside the run's scope, on commit, when
  `last_seen_gen < generation`. Scope comparison uses the `foo` vs `foobar`
  path-separator boundary. Folder mode requires a folder in `begin_scan`.
- Any tag/listing/commit error marks the run failed and discards staging;
  cancellation discards staging. Neither deletes live sources.
- Opening a database marks any `running` scan `interrupted` and clears its
  staging rows. Interrupted runs cannot be committed.
- Provider paths/keys are normalized to forward-slash provider-relative form.
  `track_sources` is unique on `(provider_id, remote_key)`.

## Aggregation and metadata

- A new source attaches to an existing logical track when normalized title,
  normalized artist set, normalized album and duration tolerance all match.
  Tolerance is `clamp(2% of longer duration, 2.5s, 10s)`; unknown durations
  never attach.
- Preferred source ranking is online first, then higher provider priority,
  then technical quality. `set_preferred_source(track_id, Some(source_id))`
  remembers an override while that source is online; `None` clears it.
- Artists are split on null-separated ID3v2.4 multi-values, ` / `, ` & `,
  `、`, `;`/`；`, and ASCII feat/ft/featuring separators. Unspaced `AC/DC` is
  preserved.
- WAV fixtures use ID3v2.4 (including null-separated multi-artist TPE1,
  ReplayGain TXXX, APIC, USLT) generated at runtime by lofty. Embedded cover
  bytes are content-addressed with SHA-256; bytes always live in SQLite and
  are also written as `<sha256>.<ext>` when an artwork directory is configured.

## Known limitations

- Local scanning is synchronous and one running scan per provider is allowed.
- Cover files are an immutable cache; deleting artwork rows does not delete
  already-written hashed files.
- LRC `[offset:N]` follows the common convention of shifting positive offsets
  earlier; enhanced-LRC word timestamps are supported, but translation lines,
  karaoke timing, and ID3 synchronized-lyrics (SYLT) frames are not decoded.
- Audio codec labels for MP4/M4A are generic (`mp4`) because lofty's audio
  properties do not distinguish AAC from ALAC there.
- Snapshot import validates artwork hashes and skips playlist entries whose
  track is absent. Merge keeps local-only records, ORs favorites, takes max
  play counts/last-played, and preserves a newer local playlist revision.
