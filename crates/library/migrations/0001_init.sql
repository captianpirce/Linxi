-- Sonora library schema v1.
CREATE TABLE providers (
    id TEXT PRIMARY KEY,
    category TEXT NOT NULL,
    subtype TEXT NOT NULL,
    display_name TEXT NOT NULL,
    config_json TEXT NOT NULL DEFAULT '{}',
    enabled INTEGER NOT NULL DEFAULT 1,
    online_state TEXT NOT NULL DEFAULT 'unknown',
    last_check_at INTEGER,
    last_error_code TEXT,
    priority INTEGER NOT NULL DEFAULT 0,
    has_credentials INTEGER NOT NULL DEFAULT 0,
    committed_scan_gen INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE TABLE scan_runs (
    id TEXT PRIMARY KEY,
    provider_id TEXT NOT NULL REFERENCES providers(id) ON DELETE CASCADE,
    mode TEXT NOT NULL,
    folder TEXT,
    generation INTEGER NOT NULL,
    reread_tags INTEGER NOT NULL DEFAULT 0,
    state TEXT NOT NULL,
    listed INTEGER NOT NULL DEFAULT 0,
    changed INTEGER NOT NULL DEFAULT 0,
    skipped INTEGER NOT NULL DEFAULT 0,
    started_at INTEGER NOT NULL,
    finished_at INTEGER,
    error_code TEXT,
    error_message TEXT
);
CREATE INDEX idx_scan_runs_provider_started ON scan_runs(provider_id, started_at DESC);
CREATE INDEX idx_scan_runs_state ON scan_runs(state);

CREATE TABLE scan_entries (
    run_id TEXT NOT NULL REFERENCES scan_runs(id) ON DELETE CASCADE,
    remote_key TEXT NOT NULL,
    remote_path TEXT NOT NULL,
    file_size INTEGER NOT NULL,
    mtime_ms INTEGER,
    etag TEXT,
    metadata_json TEXT NOT NULL,
    sidecar_lrc TEXT,
    action TEXT NOT NULL CHECK (action IN ('upsert', 'touch')),
    content_fingerprint TEXT,
    PRIMARY KEY (run_id, remote_key)
);
CREATE INDEX idx_scan_entries_run_action ON scan_entries(run_id, action);

CREATE TABLE provider_directories (
    provider_id TEXT NOT NULL REFERENCES providers(id) ON DELETE CASCADE,
    remote_key TEXT NOT NULL,
    remote_path TEXT NOT NULL,
    parent_path TEXT NOT NULL DEFAULT '',
    name TEXT NOT NULL,
    last_seen_gen INTEGER NOT NULL DEFAULT 0,
    updated_at INTEGER NOT NULL,
    PRIMARY KEY (provider_id, remote_key)
);
CREATE INDEX idx_provider_directories_parent ON provider_directories(provider_id, parent_path);

CREATE TABLE artwork (
    cover_key TEXT PRIMARY KEY,
    mime TEXT NOT NULL,
    bytes BLOB NOT NULL,
    byte_size INTEGER NOT NULL,
    created_at INTEGER NOT NULL
);

CREATE TABLE tracks (
    id TEXT PRIMARY KEY,
    title TEXT NOT NULL,
    identity_title TEXT NOT NULL,
    identity_artists TEXT NOT NULL,
    identity_album TEXT NOT NULL DEFAULT '',
    artists_json TEXT NOT NULL,
    album TEXT,
    album_artist TEXT,
    genre TEXT,
    year INTEGER,
    disc_no INTEGER,
    track_no INTEGER,
    duration_ms INTEGER NOT NULL DEFAULT 0,
    has_embedded_cover INTEGER NOT NULL DEFAULT 0,
    has_embedded_lrc INTEGER NOT NULL DEFAULT 0,
    has_sidecar_lrc INTEGER NOT NULL DEFAULT 0,
    favorite INTEGER NOT NULL DEFAULT 0,
    last_played_at INTEGER,
    play_count INTEGER NOT NULL DEFAULT 0,
    preferred_source_id TEXT,
    preferred_source_override TEXT,
    source_count INTEGER NOT NULL DEFAULT 0,
    best_codec TEXT,
    best_sample_rate INTEGER,
    best_bit_depth INTEGER,
    best_bitrate INTEGER,
    multi_source INTEGER NOT NULL DEFAULT 0,
    hires INTEGER NOT NULL DEFAULT 0,
    cover_key TEXT REFERENCES artwork(cover_key) ON DELETE SET NULL,
    added_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);
CREATE INDEX idx_tracks_identity ON tracks(identity_title, identity_artists);
CREATE INDEX idx_tracks_title ON tracks(title COLLATE NOCASE);
CREATE INDEX idx_tracks_album ON tracks(album COLLATE NOCASE);
CREATE INDEX idx_tracks_genre ON tracks(genre COLLATE NOCASE);
CREATE INDEX idx_tracks_favorite ON tracks(favorite, updated_at DESC);
CREATE INDEX idx_tracks_recent ON tracks(last_played_at DESC);
CREATE INDEX idx_tracks_added ON tracks(added_at DESC);

CREATE TABLE artists (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    normalized_name TEXT NOT NULL UNIQUE,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE TABLE track_artists (
    track_id TEXT NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
    artist_id TEXT NOT NULL REFERENCES artists(id) ON DELETE CASCADE,
    position INTEGER NOT NULL,
    PRIMARY KEY (track_id, artist_id)
);
CREATE INDEX idx_track_artists_artist ON track_artists(artist_id, track_id);
CREATE INDEX idx_track_artists_track ON track_artists(track_id, position);

CREATE TABLE track_sources (
    id TEXT PRIMARY KEY,
    track_id TEXT NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
    provider_id TEXT NOT NULL REFERENCES providers(id) ON DELETE CASCADE,
    remote_key TEXT NOT NULL,
    remote_path TEXT NOT NULL,
    file_size INTEGER NOT NULL,
    mtime_ms INTEGER,
    etag TEXT,
    title TEXT NOT NULL,
    artists_json TEXT NOT NULL,
    album TEXT,
    album_artist TEXT,
    genre TEXT,
    year INTEGER,
    disc_no INTEGER,
    track_no INTEGER,
    container TEXT,
    codec TEXT,
    sample_rate INTEGER,
    bit_depth INTEGER,
    bitrate INTEGER,
    channels INTEGER,
    replay_gain_track_db REAL,
    replay_gain_track_peak REAL,
    replay_gain_album_db REAL,
    replay_gain_album_peak REAL,
    duration_ms INTEGER,
    has_embedded_cover INTEGER NOT NULL DEFAULT 0,
    has_embedded_lrc INTEGER NOT NULL DEFAULT 0,
    cover_key TEXT REFERENCES artwork(cover_key) ON DELETE SET NULL,
    online INTEGER NOT NULL DEFAULT 1,
    last_seen_gen INTEGER NOT NULL DEFAULT 0,
    fingerprint TEXT NOT NULL DEFAULT '',
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    UNIQUE (provider_id, remote_key)
);
CREATE INDEX idx_track_sources_track ON track_sources(track_id);
CREATE INDEX idx_track_sources_provider_gen ON track_sources(provider_id, last_seen_gen);
CREATE INDEX idx_track_sources_provider_path ON track_sources(provider_id, remote_path);

CREATE TABLE source_lyrics (
    source_id TEXT PRIMARY KEY REFERENCES track_sources(id) ON DELETE CASCADE,
    embedded_lyrics TEXT,
    sidecar_lyrics TEXT,
    provider_lyrics TEXT,
    updated_at INTEGER NOT NULL
);

CREATE TABLE playlists (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    description TEXT,
    revision INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE TABLE playlist_tracks (
    playlist_id TEXT NOT NULL REFERENCES playlists(id) ON DELETE CASCADE,
    track_id TEXT NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
    position INTEGER NOT NULL,
    added_at INTEGER NOT NULL,
    PRIMARY KEY (playlist_id, track_id)
);
CREATE INDEX idx_playlist_tracks_order ON playlist_tracks(playlist_id, position);
CREATE INDEX idx_playlist_tracks_track ON playlist_tracks(track_id);

CREATE TABLE schema_migrations (
    version INTEGER PRIMARY KEY,
    applied_at INTEGER NOT NULL
);
