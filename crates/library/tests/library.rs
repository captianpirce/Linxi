use lofty::config::WriteOptions;
use lofty::picture::{MimeType, Picture, PictureType};
use lofty::prelude::*;
use lofty::tag::{ItemKey, Tag, TagType};
use sonora_core::{
    MediaMetadata, OnlineState, ParsedScanEntry, ProviderCategory, ProviderSubtype, ProviderUpsert,
    ScanMode, ScanRequest, SecretInput, TrackFilter, TrackQuery, TrackSort,
};
use sonora_library::{
    parse_lrc, read_media_metadata, read_sidecar_lrc, split_artists, Library, TrackFilterScope,
};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use tempfile::TempDir;

const PNG_COVER: &[u8] = &[
    0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, b'I', b'H', b'D', b'R',
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
    0x89, 0x00, 0x00, 0x00, 0x0A, b'I', b'D', b'A', b'T', 0x78, 0x9C, 0x63, 0x00, 0x01, 0x00, 0x00,
    0x05, 0x00, 0x01, 0x0D, 0x0A, 0x2D, 0xB4, 0x00, 0x00, 0x00, 0x00, b'I', b'E', b'N', b'D', 0xAE,
    0x42, 0x60, 0x82,
];

fn wav_bytes(duration_ms: u32) -> Vec<u8> {
    let sample_rate: u32 = 8_000;
    let channels: u16 = 1;
    let bits: u16 = 16;
    let data_len = sample_rate * u32::from(channels) * u32::from(bits) / 8 * duration_ms / 1000;
    let mut out = Vec::with_capacity(44 + data_len as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&(sample_rate * u32::from(channels) * u32::from(bits) / 8).to_le_bytes());
    out.extend_from_slice(&(channels * bits / 8).to_le_bytes());
    out.extend_from_slice(&bits.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    out.resize(44 + data_len as usize, 0);
    out
}

fn write_wav(path: &Path, duration_ms: u32) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, wav_bytes(duration_ms)).unwrap();
}

struct FixtureTag<'a> {
    title: &'a str,
    artist: &'a str,
    extra_artist: Option<&'a str>,
    album: &'a str,
    album_artist: Option<&'a str>,
    genre: &'a str,
    year: u32,
    track_no: u32,
    disc_no: u32,
    lyrics: Option<&'a str>,
    replay_gain: bool,
    cover: bool,
}

impl<'a> FixtureTag<'a> {
    fn basic(title: &'a str, artist: &'a str, album: &'a str, genre: &'a str) -> Self {
        Self {
            title,
            artist,
            extra_artist: None,
            album,
            album_artist: Some("合集艺人"),
            genre,
            year: 2024,
            track_no: 3,
            disc_no: 1,
            lyrics: None,
            replay_gain: false,
            cover: false,
        }
    }
}

fn write_tagged_wav(path: &Path, duration_ms: u32, fixture: &FixtureTag<'_>) {
    write_wav(path, duration_ms);
    let mut tag = Tag::new(TagType::Id3v2);
    tag.set_title(fixture.title.to_string());
    let artist_value = match fixture.extra_artist {
        Some(extra) => format!("{}\0{}", fixture.artist, extra),
        None => fixture.artist.to_string(),
    };
    tag.insert_text(ItemKey::TrackArtist, artist_value);
    tag.set_album(fixture.album.to_string());
    if let Some(album_artist) = fixture.album_artist {
        tag.insert_text(ItemKey::AlbumArtist, album_artist.to_string());
    }
    tag.set_genre(fixture.genre.to_string());
    tag.set_year(fixture.year);
    tag.set_track(fixture.track_no);
    tag.set_disk(fixture.disc_no);
    if let Some(lyrics) = fixture.lyrics {
        tag.insert_text(ItemKey::Lyrics, lyrics.to_string());
    }
    if fixture.replay_gain {
        tag.insert_text(ItemKey::ReplayGainTrackGain, "-6.50 dB".to_string());
        tag.insert_text(ItemKey::ReplayGainTrackPeak, "0.980000".to_string());
        tag.insert_text(ItemKey::ReplayGainAlbumGain, "-7.25 dB".to_string());
        tag.insert_text(ItemKey::ReplayGainAlbumPeak, "1.010000".to_string());
    }
    if fixture.cover {
        tag.push_picture(Picture::new_unchecked(
            PictureType::CoverFront,
            Some(MimeType::Png),
            Some("cover".to_string()),
            PNG_COVER.to_vec(),
        ));
    }
    tag.save_to_path(path, WriteOptions::default())
        .expect("write WAV ID3v2 tag");
}

fn local_provider(lib: &Library, root: &Path) -> sonora_core::ProviderConfig {
    let mut config = BTreeMap::new();
    config.insert(
        "root_path".to_string(),
        serde_json::json!(root.to_string_lossy()),
    );
    lib.create_provider(&ProviderUpsert {
        id: Some("local".to_string()),
        category: ProviderCategory::Local,
        subtype: ProviderSubtype::Local,
        display_name: "本地音乐".to_string(),
        config,
        enabled: true,
        priority: 10,
        secrets: None,
    })
    .unwrap()
}

fn remote_provider(lib: &Library, id: &str, priority: i32) -> sonora_core::ProviderConfig {
    lib.create_provider(&ProviderUpsert {
        id: Some(id.to_string()),
        category: ProviderCategory::Cloud,
        subtype: ProviderSubtype::WebdavCloud,
        display_name: format!("远端 {id}"),
        config: BTreeMap::new(),
        enabled: true,
        priority,
        secrets: None,
    })
    .unwrap()
}

fn request(provider_id: &str, mode: ScanMode, folder: Option<&str>) -> ScanRequest {
    ScanRequest {
        provider_id: provider_id.to_string(),
        mode,
        folder: folder.map(str::to_string),
        reread_tags: false,
    }
}

fn scan(
    lib: &Library,
    provider_id: &str,
    mode: ScanMode,
    folder: Option<&str>,
) -> sonora_library::ScanOutcome {
    lib.scan_local(
        &request(provider_id, mode, folder),
        &AtomicBool::new(false),
        None,
    )
    .unwrap()
}

fn find_track(lib: &Library, title: &str) -> sonora_core::Track {
    lib.query_tracks(&TrackQuery {
        search: Some(title.to_string()),
        ..TrackQuery::default()
    })
    .unwrap()
    .into_iter()
    .find(|track| track.title == title)
    .unwrap_or_else(|| panic!("track not found: {title}"))
}

#[allow(clippy::too_many_arguments)]
fn remote_entry(
    key: &str,
    path: &str,
    title: &str,
    artists: &[&str],
    album: &str,
    duration_ms: i64,
    codec: &str,
    sample_rate: u32,
    bit_depth: u32,
    bitrate: u32,
    file_size: i64,
    mtime_ms: i64,
    etag: &str,
) -> ParsedScanEntry {
    ParsedScanEntry {
        remote_key: key.to_string(),
        remote_path: path.to_string(),
        file_size,
        mtime_ms: Some(mtime_ms),
        etag: Some(etag.to_string()),
        metadata: MediaMetadata {
            title: title.to_string(),
            artists: artists.iter().map(|s| s.to_string()).collect(),
            album: Some(album.to_string()),
            duration_ms,
            codec: Some(codec.to_string()),
            sample_rate: Some(sample_rate),
            bit_depth: Some(bit_depth),
            bitrate: Some(bitrate),
            channels: Some(2),
            ..MediaMetadata::default()
        },
        sidecar_lrc: None,
    }
}

#[test]
fn embedded_tags_artist_split_cover_lyrics_replaygain_and_sidecar() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("林墨 - 夜航.wav");
    let lrc = "[00:01.00]第一句\n[00:02.50]第二句\n";
    let fixture = FixtureTag {
        title: "夜航",
        artist: "林墨 / 苏晚",
        extra_artist: Some("AC/DC"),
        album: "夜航专辑",
        album_artist: Some("合集艺人"),
        genre: "流行",
        year: 2024,
        track_no: 3,
        disc_no: 1,
        lyrics: Some(lrc),
        replay_gain: true,
        cover: true,
    };
    write_tagged_wav(&path, 1000, &fixture);
    fs::write(
        dir.path().join("林墨 - 夜航.LRC"),
        "[00:00.50]Sidecar line\n",
    )
    .unwrap();

    let meta = read_media_metadata(&path).expect("read embedded metadata");
    assert_eq!(meta.title, "夜航");
    assert_eq!(meta.artists, vec!["林墨", "苏晚", "AC/DC"]);
    assert_eq!(meta.album.as_deref(), Some("夜航专辑"));
    assert_eq!(meta.album_artist.as_deref(), Some("合集艺人"));
    assert_eq!(meta.genre.as_deref(), Some("流行"));
    assert_eq!(meta.year, Some(2024));
    assert_eq!(meta.track_no, Some(3));
    assert_eq!(meta.disc_no, Some(1));
    assert_eq!(meta.duration_ms, 1000);
    assert_eq!(meta.codec.as_deref(), Some("pcm_wav"));
    assert_eq!(meta.container.as_deref(), Some("wav"));
    assert_eq!(meta.sample_rate, Some(8000));
    assert_eq!(meta.bit_depth, Some(16));
    assert_eq!(meta.channels, Some(1));
    assert!(meta.bitrate.is_some());
    assert_eq!(meta.replay_gain_track_db, Some(-6.5));
    assert_eq!(meta.replay_gain_track_peak, Some(0.98));
    assert_eq!(meta.replay_gain_album_db, Some(-7.25));
    assert_eq!(meta.replay_gain_album_peak, Some(1.01));
    assert!(meta.has_embedded_cover);
    assert_eq!(meta.cover_mime.as_deref(), Some("image/png"));
    assert_eq!(meta.cover_bytes.as_deref(), Some(PNG_COVER));
    assert!(meta.has_embedded_lrc);
    assert_eq!(meta.lyrics.as_deref().map(str::trim), Some(lrc.trim()));
    assert!(read_sidecar_lrc(&path).unwrap().contains("Sidecar line"));

    assert_eq!(
        split_artists(&["林墨 / 苏晚".to_string(), "AC/DC".to_string()]),
        vec!["林墨", "苏晚", "AC/DC"]
    );
    assert_eq!(split_artists(&["AC/DC".to_string()]), vec!["AC/DC"]);

    let parsed = parse_lrc(lrc, "t", "embedded");
    assert!(parsed.synced);
    assert_eq!(parsed.lines.len(), 2);
    assert_eq!(parsed.lines[1].time_ms, 2500);
}

#[test]
fn schema_v1_tables_pragmas_and_user_version() {
    let dir = TempDir::new().unwrap();
    let lib = Library::open(dir.path().join("schema.db")).unwrap();
    let (tables, journal, foreign_keys, user_version): (Vec<String>, String, i64, u32) =
        sonora_library::__debug_inspect(&lib, |conn| {
            let mut stmt = conn
                .prepare("SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name")
                .unwrap();
            let tables = stmt
                .query_map([], |row| row.get::<_, String>(0))
                .unwrap()
                .map(Result::unwrap)
                .collect();
            let journal = conn
                .query_row("PRAGMA journal_mode", [], |row| row.get::<_, String>(0))
                .unwrap();
            let foreign_keys = conn
                .query_row("PRAGMA foreign_keys", [], |row| row.get::<_, i64>(0))
                .unwrap();
            let user_version = conn
                .query_row("PRAGMA user_version", [], |row| row.get::<_, u32>(0))
                .unwrap();
            (tables, journal, foreign_keys, user_version)
        });
    for required in [
        "providers",
        "scan_runs",
        "scan_entries",
        "provider_directories",
        "tracks",
        "artists",
        "track_artists",
        "track_sources",
        "source_lyrics",
        "playlists",
        "playlist_tracks",
        "artwork",
    ] {
        assert!(
            tables.iter().any(|name| name == required),
            "missing table {required}"
        );
    }
    assert_eq!(journal.to_ascii_lowercase(), "wal");
    assert_eq!(foreign_keys, 1);
    assert_eq!(user_version, 1);
    let index_count: i64 = sonora_library::__debug_inspect(&lib, |conn| {
        conn.query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'index' AND sql IS NOT NULL",
            [],
            |row| row.get(0),
        )
        .unwrap()
    });
    assert!(
        index_count >= 15,
        "expected explicit indexes, found {index_count}"
    );
}

#[test]
fn scan_incremental_touches_unchanged_and_full_rereads_and_cleans_stale() {
    let dir = TempDir::new().unwrap();
    let root = dir.path().join("music");
    let night = root.join("foo/album/night.wav");
    let dawn = root.join("foobar/dawn.wav");
    write_tagged_wav(
        &night,
        1000,
        &FixtureTag {
            lyrics: Some("[00:01.00]Night line"),
            replay_gain: true,
            cover: true,
            ..FixtureTag::basic("夜航", "林墨 / 苏晚", "第一张", "流行")
        },
    );
    write_tagged_wav(
        &dawn,
        1000,
        &FixtureTag::basic("Dawn", "AC/DC", "Back", "Rock"),
    );
    let artwork_dir = dir.path().join("artwork");
    let lib = Library::open_with_artwork(dir.path().join("library.db"), &artwork_dir).unwrap();
    let provider = local_provider(&lib, &root);

    let first = scan(&lib, &provider.id, ScanMode::Incremental, None);
    assert!(first.committed);
    assert_eq!(first.state, "committed");
    assert_eq!(first.generation, 1);
    assert_eq!(first.listed, 2);
    assert_eq!(first.added, 2);
    assert_eq!(first.updated, 0);
    assert_eq!(first.touched, 0);
    assert_eq!(first.changed, 2);
    assert_eq!(first.skipped, 0);
    assert_eq!(first.removed, 0);

    let night_track = find_track(&lib, "夜航");
    assert_eq!(night_track.artists, vec!["林墨", "苏晚"]);
    assert_eq!(night_track.source_count, 1);
    assert!(night_track.has_embedded_cover);
    assert!(night_track.has_embedded_lrc);
    assert!(!night_track.has_sidecar_lrc);
    assert!(night_track.hires);
    assert!(night_track.cover_key.is_some());

    let detail = lib.get_track(&night_track.id).unwrap().unwrap();
    let source = &detail.sources[0];
    assert!(source.is_preferred);
    assert!(source.preferred_reason.is_some());
    assert_eq!(source.remote_path, "foo/album/night.wav");
    assert_eq!(source.codec.as_deref(), Some("pcm_wav"));
    assert_eq!(source.sample_rate, Some(8000));
    assert_eq!(source.bit_depth, Some(16));
    assert_eq!(source.channels, Some(1));
    assert_eq!(source.replay_gain_track_db, Some(-6.5));
    assert_eq!(source.replay_gain_track_peak, Some(0.98));
    assert_eq!(source.replay_gain_album_db, Some(-7.25));
    assert_eq!(source.replay_gain_album_peak, Some(1.01));
    assert_eq!(lib.get_source(&source.id).unwrap().unwrap().id, source.id);

    let artwork = lib.track_artwork(&night_track.id).unwrap().unwrap();
    assert_eq!(artwork.bytes, PNG_COVER);
    assert_eq!(artwork.mime, "image/png");
    let artwork_path = artwork.path.clone().unwrap();
    assert!(artwork_path.is_file());
    assert!(artwork_path.starts_with(&artwork_dir));
    assert_eq!(
        lib.artwork_path(&artwork.cover_key),
        Some(artwork_path.clone())
    );
    assert_eq!(
        lib.artwork_bytes(&artwork.cover_key)
            .unwrap()
            .unwrap()
            .bytes,
        PNG_COVER
    );
    assert_eq!(
        fs::read_dir(&artwork_dir)
            .unwrap()
            .filter_map(Result::ok)
            .count(),
        1
    );
    let lyrics = lib.get_lyrics(&night_track.id).unwrap().unwrap();
    assert_eq!(lyrics.origin, "embedded");
    assert!(lyrics.synced);
    assert_eq!(lyrics.lines[0].time_ms, 1000);

    // Simulate an already-stored metadata value. Incremental must only touch,
    // not re-read the file and overwrite it with the real embedded title.
    let changed = sonora_library::__debug_inspect(&lib, |conn| {
        conn.execute(
            "UPDATE track_sources SET title = 'DB SENTINEL' WHERE provider_id = 'local' AND remote_key = 'foo/album/night.wav'",
            [],
        )
        .unwrap()
    });
    assert_eq!(changed, 1);
    let second = scan(&lib, &provider.id, ScanMode::Incremental, None);
    assert_eq!(second.generation, 2);
    assert_eq!(second.listed, 2);
    assert_eq!(second.changed, 0);
    assert_eq!(second.skipped, 2);
    assert_eq!(second.touched, 2);
    assert_eq!(second.added, 0);
    assert_eq!(second.updated, 0);
    assert_eq!(second.removed, 0);
    assert_eq!(find_track(&lib, "DB SENTINEL").id, night_track.id);
    assert_eq!(
        lib.sources_for_track(&night_track.id).unwrap()[0]
            .codec
            .as_deref(),
        Some("pcm_wav")
    );

    // Full always re-reads tags, restoring the file's real title.
    let third = scan(&lib, &provider.id, ScanMode::Full, None);
    assert_eq!(third.generation, 3);
    assert_eq!(third.listed, 2);
    assert_eq!(third.updated, 2);
    assert_eq!(third.touched, 0);
    assert_eq!(third.changed, 2);
    assert_eq!(third.removed, 0);
    assert_eq!(find_track(&lib, "夜航").id, night_track.id);

    fs::remove_file(&dawn).unwrap();
    let fourth = scan(&lib, &provider.id, ScanMode::Full, None);
    assert_eq!(fourth.generation, 4);
    assert_eq!(fourth.updated, 1);
    assert_eq!(fourth.touched, 0);
    assert_eq!(fourth.removed, 1);
    assert_eq!(fourth.added, 0);
    assert_eq!(lib.library_counts().unwrap().tracks, 1);
    assert_eq!(
        lib.get_provider(&provider.id).unwrap().committed_scan_gen,
        4
    );

    let fifth = scan(&lib, &provider.id, ScanMode::Incremental, None);
    assert_eq!(fifth.generation, 5);
    assert_eq!(fifth.touched, 1);
    assert_eq!(fifth.changed, 0);
    assert_eq!(fifth.removed, 0);

    // app-core reserves a run first, then executes it on a worker.
    let reserved = lib
        .begin_scan(&request(&provider.id, ScanMode::Incremental, None))
        .unwrap();
    assert_eq!(reserved.generation, 6);
    assert_eq!(
        lib.get_provider(&provider.id).unwrap().committed_scan_gen,
        5
    );
    let executed = lib
        .scan_local_run(
            &reserved.id,
            &request(&provider.id, ScanMode::Incremental, None),
            &AtomicBool::new(false),
            None,
        )
        .unwrap();
    assert_eq!(executed.generation, 6);
    assert_eq!(executed.touched, 1);
    assert!(executed.committed);
    assert_eq!(
        lib.get_provider(&provider.id).unwrap().committed_scan_gen,
        6
    );
}

#[test]
fn failed_and_cancelled_scans_never_delete_live_sources() {
    let dir = TempDir::new().unwrap();
    let root = dir.path().join("music");
    let a = root.join("a.wav");
    let b = root.join("b.wav");
    write_tagged_wav(
        &a,
        1000,
        &FixtureTag::basic("Alpha", "Artist A", "Album A", "Pop"),
    );
    write_tagged_wav(
        &b,
        1000,
        &FixtureTag::basic("Beta", "Artist B", "Album B", "Rock"),
    );
    let lib = Library::open_in_memory().unwrap();
    let provider = local_provider(&lib, &root);
    let first = scan(&lib, &provider.id, ScanMode::Incremental, None);
    assert_eq!(first.added, 2);

    let cancelled = AtomicBool::new(true);
    let outcome = lib
        .scan_local(
            &request(&provider.id, ScanMode::Incremental, None),
            &cancelled,
            None,
        )
        .unwrap();
    assert_eq!(outcome.state, "cancelled");
    assert!(!outcome.committed);
    assert_eq!(outcome.generation, 2);
    assert_eq!(lib.library_counts().unwrap().tracks, 2);
    assert_eq!(
        lib.get_provider(&provider.id).unwrap().committed_scan_gen,
        1
    );
    let run = lib.get_scan_run(&outcome.run_id).unwrap().unwrap();
    assert_eq!(run.state, "cancelled");
    assert!(run.finished_at.is_some());

    // A changed/corrupt file causes the run to fail before commit. Missing
    // files must not be deleted by that failed run.
    fs::remove_file(&b).unwrap();
    fs::write(&a, b"this is not an audio file").unwrap();
    let err = lib
        .scan_local(
            &request(&provider.id, ScanMode::Incremental, None),
            &AtomicBool::new(false),
            None,
        )
        .unwrap_err();
    assert!(matches!(err, sonora_library::LibraryError::Tag(_)));
    assert_eq!(lib.library_counts().unwrap().tracks, 2);
    assert_eq!(
        lib.get_provider(&provider.id).unwrap().committed_scan_gen,
        1
    );
    let runs = lib.list_scan_runs(Some(&provider.id)).unwrap();
    assert_eq!(runs.len(), 3);
    assert_eq!(runs[0].state, "failed");
    assert_eq!(runs[0].generation, 3);
    assert!(runs[0].error_message.is_some());
    assert_eq!(
        lib.sources_for_track(&find_track(&lib, "Alpha").id)
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        lib.sources_for_track(&find_track(&lib, "Beta").id)
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn crashed_running_scan_is_interrupted_on_reopen_and_cannot_commit() {
    let dir = TempDir::new().unwrap();
    let root = dir.path().join("music");
    write_tagged_wav(
        &root.join("a.wav"),
        1000,
        &FixtureTag::basic("Alpha", "Artist A", "Album A", "Pop"),
    );
    let db = dir.path().join("library.db");
    let (provider_id, run_id) = {
        let lib = Library::open(&db).unwrap();
        let provider = local_provider(&lib, &root);
        let first = scan(&lib, &provider.id, ScanMode::Incremental, None);
        assert_eq!(first.added, 1);
        let run = lib
            .begin_scan(&request(&provider.id, ScanMode::Incremental, None))
            .unwrap();
        assert_eq!(run.generation, 2);
        assert_eq!(run.state, "running");
        (provider.id, run.id)
    };
    let reopened = Library::open(&db).unwrap();
    let run = reopened.get_scan_run(&run_id).unwrap().unwrap();
    assert_eq!(run.state, "interrupted");
    assert_eq!(run.error_code.as_deref(), Some("interrupted"));
    assert!(run.finished_at.is_some());
    assert_eq!(
        reopened
            .get_provider(&provider_id)
            .unwrap()
            .committed_scan_gen,
        1
    );
    assert_eq!(reopened.library_counts().unwrap().tracks, 1);
    assert!(reopened.commit_scan(&run_id).is_err());
    assert_eq!(reopened.library_counts().unwrap().tracks, 1);
    let next = reopened
        .begin_scan(&request(&provider_id, ScanMode::Incremental, None))
        .unwrap();
    assert_eq!(next.generation, 3);
    reopened.cancel_scan(&next.id).unwrap();
}

#[test]
fn folder_scan_cleanup_uses_foo_vs_foobar_boundary() {
    let dir = TempDir::new().unwrap();
    let root = dir.path().join("music");
    let foo_a = root.join("foo/a.wav");
    let foo_c = root.join("foo/sub/c.wav");
    let foobar_b = root.join("foobar/b.wav");
    write_tagged_wav(
        &foo_a,
        1000,
        &FixtureTag::basic("A", "Artist", "Album", "Pop"),
    );
    write_tagged_wav(
        &foo_c,
        1000,
        &FixtureTag::basic("C", "Artist", "Album", "Pop"),
    );
    write_tagged_wav(
        &foobar_b,
        1000,
        &FixtureTag::basic("B", "Artist", "Album", "Pop"),
    );
    let lib = Library::open_in_memory().unwrap();
    let provider = local_provider(&lib, &root);
    let first = scan(&lib, &provider.id, ScanMode::Full, None);
    assert_eq!(first.added, 3);
    assert_eq!(lib.library_counts().unwrap().tracks, 3);

    fs::remove_file(&foo_a).unwrap();
    fs::remove_file(&foobar_b).unwrap();
    let folder = scan(&lib, &provider.id, ScanMode::Folder, Some("foo"));
    assert_eq!(folder.generation, 2);
    assert_eq!(folder.listed, 1);
    assert_eq!(folder.touched, 1);
    assert_eq!(folder.changed, 0);
    assert_eq!(folder.removed, 1);
    assert_eq!(lib.library_counts().unwrap().tracks, 2);
    assert!(lib
        .query_tracks(&TrackQuery {
            search: Some("C".to_string()),
            ..TrackQuery::default()
        })
        .unwrap()
        .iter()
        .any(|t| t.title == "C"));
    assert!(lib
        .query_tracks(&TrackQuery {
            search: Some("B".to_string()),
            ..TrackQuery::default()
        })
        .unwrap()
        .iter()
        .any(|t| t.title == "B"));
    let remaining: Vec<String> = lib
        .list_tracks(&TrackQuery::default())
        .unwrap()
        .into_iter()
        .map(|t| t.title)
        .collect();
    assert_eq!(remaining.len(), 2);
    assert!(remaining.contains(&"B".to_string()));
    assert!(remaining.contains(&"C".to_string()));
    assert!(!remaining.contains(&"A".to_string()));
    let sources_b = lib.sources_for_track(&find_track(&lib, "B").id).unwrap();
    assert_eq!(sources_b[0].remote_path, "foobar/b.wav");
    assert_eq!(
        lib.get_provider(&provider.id).unwrap().committed_scan_gen,
        2
    );

    // Folder mode without a scope is rejected rather than becoming a global
    // cleanup.
    let err = lib
        .scan_local(
            &request(&provider.id, ScanMode::Folder, None),
            &AtomicBool::new(false),
            None,
        )
        .unwrap_err();
    assert!(matches!(err, sonora_library::LibraryError::InvalidInput(_)));
    assert_eq!(lib.library_counts().unwrap().tracks, 2);
}

#[test]
fn remote_staging_touches_existing_maps_raw_paths_and_attaches_multi_source() {
    let lib = Library::open_in_memory().unwrap();
    let r1 = remote_provider(&lib, "remote-1", 20);
    let r2 = remote_provider(&lib, "remote-2", 10);

    let run1 = lib
        .begin_scan(&request(&r1.id, ScanMode::Incremental, None))
        .unwrap();
    assert_eq!(run1.generation, 1);
    let mut entry1 = remote_entry(
        "id:1",
        "/Music//Artist/./Song.flac",
        "Shared Song",
        &["Artist"],
        "Album",
        180_000,
        "flac",
        96_000,
        24,
        2_300,
        12_345,
        1_000,
        "etag-1",
    );
    entry1.metadata.has_embedded_cover = true;
    entry1.metadata.cover_mime = Some("image/png".to_string());
    entry1.metadata.cover_bytes = Some(PNG_COVER.to_vec());
    entry1.metadata.replay_gain_track_db = Some(-5.0);
    entry1.metadata.replay_gain_track_peak = Some(0.95);
    entry1.metadata.lyrics = Some("[00:01.00]Remote lyric".to_string());
    entry1.metadata.has_embedded_lrc = true;
    let staged1 = lib.stage_parsed_entries(&run1.id, &[entry1]).unwrap();
    assert_eq!(
        (staged1.staged, staged1.upserts, staged1.touches),
        (1, 1, 0)
    );
    let out1 = lib.commit_scan(&run1.id).unwrap();
    assert_eq!(out1.added, 1);
    assert_eq!(out1.changed, 1);
    assert!(out1.committed);
    let track = find_track(&lib, "Shared Song");
    assert_eq!(track.source_count, 1);
    assert!(track.hires);
    assert!(!track.multi_source);
    let sources1 = lib.sources_for_track(&track.id).unwrap();
    assert_eq!(sources1.len(), 1);
    let s1 = &sources1[0];
    assert_eq!(s1.remote_key, "id:1");
    assert_eq!(s1.remote_path, "Music/Artist/Song.flac");
    assert_eq!(s1.provider_name, "远端 remote-1");
    assert_eq!(s1.category, ProviderCategory::Cloud);
    assert_eq!(s1.subtype, ProviderSubtype::WebdavCloud);
    assert!(s1.is_preferred);
    assert!(s1.online);
    assert_eq!(s1.replay_gain_track_db, Some(-5.0));
    assert_eq!(s1.replay_gain_track_peak, Some(0.95));
    assert_eq!(
        lib.get_lyrics(&track.id).unwrap().unwrap().origin,
        "embedded"
    );

    // Same key/fingerprint, raw path variants and changed metadata: stage as
    // touch, so commit must not overwrite stored metadata or re-read tags.
    let run2 = lib
        .begin_scan(&request(&r1.id, ScanMode::Incremental, None))
        .unwrap();
    assert_eq!(run2.generation, 2);
    let mut touch_entry = remote_entry(
        "id:1",
        "Music\\Artist\\..\\Artist\\Song.flac",
        "SHOULD NOT OVERWRITE",
        &["Other Artist"],
        "Other Album",
        190_000,
        "mp3",
        44_100,
        16,
        320,
        12_345,
        1_000,
        "etag-1",
    );
    touch_entry.metadata.bit_depth = Some(16);
    let staged2 = lib.stage_parsed_entries(&run2.id, &[touch_entry]).unwrap();
    assert_eq!(
        (staged2.staged, staged2.upserts, staged2.touches),
        (1, 0, 1)
    );
    let out2 = lib.commit_scan(&run2.id).unwrap();
    assert_eq!(out2.touched, 1);
    assert_eq!(out2.updated, 0);
    assert_eq!(out2.changed, 0);
    assert_eq!(out2.skipped, 1);
    assert_eq!(out2.removed, 0);
    let after_touch = lib.get_track(&track.id).unwrap().unwrap();
    assert_eq!(after_touch.track.title, "Shared Song");
    assert_eq!(after_touch.sources.len(), 1);
    assert_eq!(after_touch.sources[0].remote_path, "Music/Artist/Song.flac");
    assert_eq!(after_touch.sources[0].codec.as_deref(), Some("flac"));
    assert_eq!(after_touch.sources[0].duration_ms, Some(180_000));
    let last_seen: i64 = sonora_library::__debug_inspect(&lib, |conn| {
        conn.query_row(
            "SELECT last_seen_gen FROM track_sources WHERE provider_id = 'remote-1' AND remote_key = 'id:1'",
            [],
            |row| row.get(0),
        )
        .unwrap()
    });
    assert_eq!(last_seen, 2);
    assert_eq!(lib.get_provider(&r1.id).unwrap().committed_scan_gen, 2);

    // A second provider with matching normalized title/artists/album and a
    // duration inside tolerance attaches to the same logical track.
    let run3 = lib
        .begin_scan(&request(&r2.id, ScanMode::Incremental, None))
        .unwrap();
    let entry2 = remote_entry(
        "remote-key-2",
        "Library/Song.mp3",
        " shared   song ",
        &["Artist"],
        "album",
        181_000,
        "mp3",
        44_100,
        16,
        320,
        5_000,
        2_000,
        "etag-2",
    );
    let staged3 = lib.stage_parsed_entries(&run3.id, &[entry2]).unwrap();
    assert_eq!((staged3.upserts, staged3.touches), (1, 0));
    let out3 = lib.commit_scan(&run3.id).unwrap();
    assert_eq!(out3.added, 1);
    assert_eq!(out3.updated, 0);
    assert_eq!(lib.library_counts().unwrap().tracks, 1);
    let attached = lib.get_track(&track.id).unwrap().unwrap();
    assert_eq!(attached.sources.len(), 2);
    assert!(attached.track.multi_source);
    assert_eq!(attached.track.source_count, 2);
    let r2_source = attached
        .sources
        .iter()
        .find(|s| s.provider_id == r2.id)
        .unwrap()
        .clone();
    assert!(!r2_source.is_preferred);
    let r1_source_id = attached
        .sources
        .iter()
        .find(|s| s.provider_id == r1.id)
        .unwrap()
        .id
        .clone();
    assert_eq!(
        attached.track.preferred_source_id.as_deref(),
        Some(r1_source_id.as_str())
    );
    assert!(
        !lib.get_source(&r2_source.id).unwrap().unwrap().is_preferred
    );

    // Provider health changes offline flags and recomputes the preferred
    // source without deleting anything.
    lib.update_provider_health(&r1.id, OnlineState::Offline, Some("E_NET"))
        .unwrap();
    let offline = lib.get_track(&track.id).unwrap().unwrap();
    assert_eq!(
        offline.track.preferred_source_id.as_deref(),
        Some(r2_source.id.as_str())
    );
    assert_eq!(offline.track.source_count, 2);
    let r1_offline = offline
        .sources
        .iter()
        .find(|s| s.provider_id == r1.id)
        .unwrap();
    assert!(!r1_offline.online);
    assert!(!r1_offline.is_preferred);
    let r2_online = offline
        .sources
        .iter()
        .find(|s| s.provider_id == r2.id)
        .unwrap();
    assert!(r2_online.online);
    assert!(r2_online.is_preferred);
    lib.update_provider_health(&r1.id, OnlineState::Online, None)
        .unwrap();
    let online = lib.get_track(&track.id).unwrap().unwrap();
    assert_eq!(
        online.track.preferred_source_id.as_deref(),
        Some(r1_source_id.as_str())
    );

    // A remembered user choice overrides provider priority while the chosen
    // source is online, and reverts when it goes offline.
    lib.set_preferred_source(&track.id, Some(&r2_source.id))
        .unwrap();
    let user_choice = lib.get_track(&track.id).unwrap().unwrap();
    assert_eq!(
        user_choice.track.preferred_source_id.as_deref(),
        Some(r2_source.id.as_str())
    );
    let chosen_r2 = user_choice
        .sources
        .iter()
        .find(|s| s.id == r2_source.id)
        .unwrap();
    assert!(chosen_r2.is_preferred);
    assert_eq!(
        chosen_r2.preferred_reason.as_deref(),
        Some("用户选择的默认音源")
    );
    lib.update_provider_health(&r2.id, OnlineState::Offline, None)
        .unwrap();
    assert_eq!(
        lib.get_track(&track.id)
            .unwrap()
            .unwrap()
            .track
            .preferred_source_id
            .as_deref(),
        Some(r1_source_id.as_str())
    );
    lib.update_provider_health(&r2.id, OnlineState::Online, None)
        .unwrap();
    assert_eq!(
        lib.get_track(&track.id)
            .unwrap()
            .unwrap()
            .track
            .preferred_source_id
            .as_deref(),
        Some(r2_source.id.as_str())
    );
    lib.set_preferred_source(&track.id, Some(&r1_source_id))
        .unwrap();
    assert_eq!(
        lib.get_track(&track.id)
            .unwrap()
            .unwrap()
            .track
            .preferred_source_id
            .as_deref(),
        Some(r1_source_id.as_str())
    );
    assert!(lib
        .set_preferred_source(&track.id, Some("not-a-source"))
        .is_err());
    lib.set_preferred_source(&track.id, None).unwrap();

    // Full mode forces an upsert even with an unchanged fingerprint.
    let run4 = lib
        .begin_scan(&request(&r1.id, ScanMode::Full, None))
        .unwrap();
    let changed = remote_entry(
        "id:1",
        "Music/Artist/Song.flac",
        "Changed Title",
        &["Artist"],
        "Album",
        180_000,
        "flac",
        96_000,
        24,
        2_300,
        12_345,
        1_000,
        "etag-1",
    );
    let staged4 = lib.stage_parsed_entries(&run4.id, &[changed]).unwrap();
    assert_eq!((staged4.upserts, staged4.touches), (1, 0));
    let out4 = lib.commit_scan(&run4.id).unwrap();
    assert_eq!(out4.updated, 1);
    assert_eq!(out4.added, 0);
    assert_eq!(
        lib.get_track(&track.id).unwrap().unwrap().track.title,
        "Changed Title"
    );
    assert_eq!(lib.get_provider(&r1.id).unwrap().committed_scan_gen, 3);
}

#[test]
fn queries_summaries_favorites_recent_lyrics_artwork_and_playlists() {
    let dir = TempDir::new().unwrap();
    let root = dir.path().join("music");
    let night = root.join("foo/album/night.wav");
    let midnight = root.join("foo/extra/midnight.wav");
    let dawn = root.join("foobar/dawn.wav");
    write_tagged_wav(
        &night,
        1000,
        &FixtureTag {
            lyrics: Some("[00:01.00]Night line\n[00:02.50]Second line"),
            replay_gain: true,
            cover: true,
            ..FixtureTag::basic("夜航", "林墨 / 苏晚", "第一张", "流行")
        },
    );
    write_tagged_wav(
        &midnight,
        1000,
        &FixtureTag::basic("Midnight", "苏晚", "第一张", "流行"),
    );
    write_tagged_wav(
        &dawn,
        1000,
        &FixtureTag {
            album_artist: Some("AC/DC"),
            ..FixtureTag::basic("Dawn", "AC/DC", "Back", "Rock")
        },
    );
    fs::write(root.join("foobar/Dawn.LRC"), "[00:01.00]Dawn sidecar\n").unwrap();

    let lib = Library::open_in_memory().unwrap();
    let provider = local_provider(&lib, &root);
    let first = scan(&lib, &provider.id, ScanMode::Incremental, None);
    assert_eq!(first.added, 3);

    let night_track = find_track(&lib, "夜航");
    let midnight_track = find_track(&lib, "Midnight");
    let dawn_track = find_track(&lib, "Dawn");
    assert_eq!(night_track.artists, vec!["林墨", "苏晚"]);
    assert!(dawn_track.has_sidecar_lrc);
    assert_eq!(
        lib.get_lyrics(&dawn_track.id).unwrap().unwrap().origin,
        "sidecar"
    );
    let night_lyrics = lib.get_lyrics(&night_track.id).unwrap().unwrap();
    assert_eq!(night_lyrics.origin, "embedded");
    assert_eq!(night_lyrics.lines.len(), 2);

    // Add a remote FLAC source to the first logical track.
    let remote = remote_provider(&lib, "remote-query", 5);
    let run = lib
        .begin_scan(&request(&remote.id, ScanMode::Incremental, None))
        .unwrap();
    let entry = remote_entry(
        "night-flac",
        "cloud/night.flac",
        "夜航",
        &["林墨", "苏晚"],
        "第一张",
        1000,
        "flac",
        96_000,
        24,
        2_300,
        4_000,
        500,
        "etag-night",
    );
    lib.stage_parsed_entries(&run.id, &[entry]).unwrap();
    lib.commit_scan(&run.id).unwrap();
    let night_detail = lib.get_track(&night_track.id).unwrap().unwrap();
    assert_eq!(night_detail.sources.len(), 2);
    assert!(night_detail.track.multi_source);
    assert_eq!(
        night_detail.track.preferred_source_id.as_deref(),
        night_detail
            .sources
            .iter()
            .find(|s| s.is_preferred)
            .map(|s| s.id.as_str())
    );
    assert_eq!(night_detail.track.best_codec.as_deref(), Some("flac"));
    assert_eq!(night_detail.track.best_sample_rate, Some(96_000));
    assert_eq!(night_detail.track.best_bit_depth, Some(24));

    let all = lib.list_tracks(&TrackQuery::default()).unwrap();
    assert_eq!(all.len(), 3);
    assert_eq!(lib.count_tracks(&TrackQuery::default(), None).unwrap(), 3);

    // Search across title/artists/album/genre/format (including source codec).
    let search = |term: &str| {
        lib.query_tracks(&TrackQuery {
            search: Some(term.to_string()),
            ..TrackQuery::default()
        })
        .unwrap()
    };
    assert_eq!(search("夜航").len(), 1);
    assert_eq!(search("夜航")[0].id, night_track.id);
    assert_eq!(search("第一张").len(), 2);
    assert_eq!(search("林墨").len(), 1);
    assert_eq!(search("AC/DC").len(), 1);
    assert_eq!(search("Rock").len(), 1);
    assert_eq!(search("pcm_wav").len(), 3);
    assert_eq!(search("flac").len(), 1);
    assert_eq!(search("flac")[0].id, night_track.id);
    assert_eq!(search("night.flac").len(), 1);
    assert!(search("nothing-matches-this").is_empty());

    // Filters.
    let filter = |f: TrackFilter| {
        lib.query_tracks(&TrackQuery {
            filter: f,
            ..TrackQuery::default()
        })
        .unwrap()
    };
    assert_eq!(filter(TrackFilter::All).len(), 3);
    assert_eq!(filter(TrackFilter::HiRes).len(), 3);
    assert_eq!(filter(TrackFilter::MultiSource).len(), 1);
    assert_eq!(filter(TrackFilter::MultiSource)[0].id, night_track.id);
    assert!(filter(TrackFilter::Favorites).is_empty());
    assert!(filter(TrackFilter::Recent).is_empty());

    // Scoped filters.
    let scoped = |scope: TrackFilterScope| {
        lib.query_tracks_scoped(&TrackQuery::default(), Some(&scope))
            .unwrap()
    };
    assert_eq!(
        scoped(TrackFilterScope::Artist("林墨".to_string())).len(),
        1
    );
    assert_eq!(
        scoped(TrackFilterScope::Artist("苏晚".to_string())).len(),
        2
    );
    assert_eq!(
        scoped(TrackFilterScope::Artist("AC/DC".to_string())).len(),
        1
    );
    assert_eq!(
        scoped(TrackFilterScope::Album("第一张".to_string())).len(),
        2
    );
    assert_eq!(scoped(TrackFilterScope::Album("Back".to_string())).len(), 1);
    assert_eq!(scoped(TrackFilterScope::Genre("Rock".to_string())).len(), 1);
    assert_eq!(scoped(TrackFilterScope::Genre("流行".to_string())).len(), 2);
    assert_eq!(scoped(TrackFilterScope::Folder("foo".to_string())).len(), 2);
    assert_eq!(
        scoped(TrackFilterScope::Folder("foobar".to_string())).len(),
        1
    );
    assert!(scoped(TrackFilterScope::Folder("fo".to_string())).is_empty());
    assert_eq!(lib.tracks_by_artist("苏晚").unwrap().len(), 2);
    assert_eq!(lib.tracks_by_album("第一张").unwrap().len(), 2);
    assert_eq!(lib.tracks_by_genre("Rock").unwrap().len(), 1);
    assert_eq!(lib.tracks_in_folder("foo").unwrap().len(), 2);
    assert_eq!(lib.tracks_in_folder("foobar").unwrap().len(), 1);
    assert!(lib.tracks_in_folder("fo").unwrap().is_empty());
    let count_query = TrackQuery {
        search: Some("第一张".to_string()),
        ..TrackQuery::default()
    };
    assert_eq!(lib.count_tracks(&count_query, None).unwrap(), 2);

    // Sorting and paging. Limit 0 means unlimited.
    let asc = lib
        .query_tracks(&TrackQuery {
            sort: TrackSort::Title,
            descending: false,
            limit: 2,
            offset: 0,
            ..TrackQuery::default()
        })
        .unwrap();
    assert_eq!(
        asc.iter().map(|t| t.title.as_str()).collect::<Vec<_>>(),
        vec!["Dawn", "Midnight"]
    );
    let desc = lib
        .query_tracks(&TrackQuery {
            sort: TrackSort::Title,
            descending: true,
            limit: 1,
            offset: 1,
            ..TrackQuery::default()
        })
        .unwrap();
    assert_eq!(desc.len(), 1);
    assert_eq!(desc[0].title, "Midnight");
    let page = lib
        .query_tracks(&TrackQuery {
            sort: TrackSort::Title,
            limit: 1,
            offset: 2,
            ..TrackQuery::default()
        })
        .unwrap();
    assert_eq!(page.len(), 1);
    assert_eq!(page[0].title, "夜航");

    // Summaries.
    let artists = lib.list_artists(&Default::default()).unwrap();
    let find_artist = |name: &str| artists.iter().find(|a| a.name == name).unwrap();
    assert_eq!(find_artist("林墨").track_count, 1);
    assert_eq!(find_artist("林墨").album_count, 1);
    assert_eq!(find_artist("苏晚").track_count, 2);
    assert_eq!(find_artist("苏晚").album_count, 1);
    assert_eq!(find_artist("AC/DC").track_count, 1);
    assert_eq!(find_artist("AC/DC").album_count, 1);
    let artist_search = lib
        .list_artists(&sonora_core::BrowseQuery {
            search: Some("苏".to_string()),
            limit: 10,
            offset: 0,
        })
        .unwrap();
    assert_eq!(artist_search.len(), 1);
    assert_eq!(artist_search[0].name, "苏晚");

    let albums = lib.list_albums(&Default::default()).unwrap();
    assert_eq!(albums.len(), 2);
    let first_album = albums.iter().find(|a| a.album == "第一张").unwrap();
    assert_eq!(first_album.track_count, 2);
    assert_eq!(first_album.year, Some(2024));
    assert_eq!(first_album.album_artist.as_deref(), Some("合集艺人"));
    assert_eq!(
        first_album.cover_track_id.as_deref(),
        Some(night_track.id.as_str())
    );
    assert!(first_album.key.contains('|'));
    let back = albums.iter().find(|a| a.album == "Back").unwrap();
    assert_eq!(back.track_count, 1);
    assert_eq!(back.album_artist.as_deref(), Some("AC/DC"));
    assert!(back.cover_track_id.is_none());
    let album_search = lib
        .list_albums(&sonora_core::BrowseQuery {
            search: Some("Back".to_string()),
            limit: 10,
            offset: 0,
        })
        .unwrap();
    assert_eq!(album_search.len(), 1);

    let genres = lib.list_genres(&Default::default()).unwrap();
    assert_eq!(genres.len(), 2);
    assert_eq!(
        genres
            .iter()
            .find(|g| g.genre == "流行")
            .unwrap()
            .track_count,
        2
    );
    assert_eq!(
        genres
            .iter()
            .find(|g| g.genre == "Rock")
            .unwrap()
            .track_count,
        1
    );

    // Folders and direct folder browsing.
    let root_folders = lib.list_folders(None, None).unwrap();
    assert_eq!(root_folders.len(), 3);
    assert!(root_folders.iter().all(|entry| entry.is_dir));
    let foo = root_folders
        .iter()
        .find(|entry| entry.path == "foo")
        .unwrap();
    assert_eq!(foo.name, "foo");
    assert_eq!(foo.track_count, 2);
    let foobar = root_folders
        .iter()
        .find(|entry| entry.path == "foobar")
        .unwrap();
    assert_eq!(foobar.track_count, 1);
    let cloud = root_folders
        .iter()
        .find(|entry| entry.path == "cloud")
        .unwrap();
    assert_eq!(cloud.track_count, 1);
    let local_root_folders = lib.list_folders(Some(&provider.id), None).unwrap();
    assert_eq!(local_root_folders.len(), 2);
    let foo_folders = lib.list_folders(Some(&provider.id), Some("foo")).unwrap();
    assert_eq!(
        foo_folders
            .iter()
            .map(|entry| entry.path.as_str())
            .collect::<Vec<_>>(),
        vec!["foo/album", "foo/extra"]
    );
    let browsing = lib
        .browse_folder(Some(&provider.id), Some("foo/album"))
        .unwrap();
    assert_eq!(browsing.len(), 1);
    assert!(!browsing[0].is_dir);
    assert_eq!(browsing[0].name, "night.wav");
    assert_eq!(browsing[0].path, "foo/album/night.wav");
    assert_eq!(browsing[0].track_count, 1);

    // Favorites and play history.
    lib.set_favorite(&night_track.id, true).unwrap();
    assert_eq!(filter(TrackFilter::Favorites).len(), 1);
    assert_eq!(lib.favorite_tracks(10, 0).unwrap()[0].id, night_track.id);
    lib.set_favorite(&night_track.id, false).unwrap();
    assert!(filter(TrackFilter::Favorites).is_empty());
    assert!(lib.set_favorite("missing-track", true).is_err());

    lib.record_play_at(&dawn_track.id, 5_000).unwrap();
    lib.record_play_at(&night_track.id, 6_000).unwrap();
    let recent = lib.recent_tracks(10).unwrap();
    assert_eq!(
        recent.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(),
        vec![night_track.id.as_str(), dawn_track.id.as_str()]
    );
    assert_eq!(recent[0].play_count, 1);
    lib.record_play(&dawn_track.id).unwrap();
    let recent2 = lib.recent_tracks(10).unwrap();
    assert_eq!(recent2[0].id, dawn_track.id);
    assert_eq!(recent2[0].play_count, 2);
    let by_plays = lib
        .query_tracks(&TrackQuery {
            sort: TrackSort::PlayCount,
            descending: true,
            ..TrackQuery::default()
        })
        .unwrap();
    assert_eq!(by_plays[0].id, dawn_track.id);
    let recent_filtered = filter(TrackFilter::Recent);
    assert_eq!(recent_filtered.len(), 2);

    // Provider-supplied lyrics are the fallback for a source without embedded
    // or sidecar lyrics.
    let midnight_source = lib.sources_for_track(&midnight_track.id).unwrap()[0].clone();
    assert!(lib.get_lyrics(&midnight_track.id).unwrap().is_none());
    lib.set_source_provider_lyrics(&midnight_source.id, Some("[00:03.00]Provider line\n"))
        .unwrap();
    let provider_lyrics = lib.get_lyrics(&midnight_track.id).unwrap().unwrap();
    assert_eq!(provider_lyrics.origin, "provider");
    assert_eq!(provider_lyrics.lines[0].time_ms, 3000);
    assert_eq!(provider_lyrics.lines[0].text, "Provider line");
    lib.set_source_provider_lyrics(&midnight_source.id, None)
        .unwrap();
    assert!(lib.get_lyrics(&midnight_track.id).unwrap().is_none());

    // Artwork is content-addressed and readable from DB and file.
    let art = lib.track_artwork(&night_track.id).unwrap().unwrap();
    assert_eq!(art.bytes, PNG_COVER);
    assert_eq!(
        lib.artwork_bytes(&art.cover_key).unwrap().unwrap().bytes,
        PNG_COVER
    );

    // Playlists: CRUD, ordered insert/move/remove, revision bumps, idempotent
    // duplicate add.
    let playlist = lib.create_playlist("Mix", Some("desc")).unwrap();
    assert_eq!(playlist.revision, 0);
    assert_eq!(playlist.track_count, 0);
    let p = lib
        .add_playlist_track(&playlist.id, &night_track.id)
        .unwrap();
    assert_eq!((p.revision, p.track_count), (1, 1));
    let p = lib
        .add_playlist_track(&playlist.id, &dawn_track.id)
        .unwrap();
    assert_eq!((p.revision, p.track_count), (2, 2));
    let p = lib
        .add_playlist_track(&playlist.id, &night_track.id)
        .unwrap();
    assert_eq!((p.revision, p.track_count), (2, 2));
    let p = lib
        .insert_playlist_track(&playlist.id, &midnight_track.id, 0)
        .unwrap();
    assert_eq!((p.revision, p.track_count), (3, 3));
    let order = |lib: &Library| {
        lib.playlist_tracks(&playlist.id)
            .unwrap()
            .into_iter()
            .map(|t| t.id)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        order(&lib),
        vec![
            midnight_track.id.clone(),
            night_track.id.clone(),
            dawn_track.id.clone()
        ]
    );
    let p = lib.move_playlist_track(&playlist.id, 0, 2).unwrap();
    assert_eq!((p.revision, p.track_count), (4, 3));
    assert_eq!(
        order(&lib),
        vec![
            night_track.id.clone(),
            dawn_track.id.clone(),
            midnight_track.id.clone()
        ]
    );
    assert!(lib.move_playlist_track(&playlist.id, 0, 99).is_err());
    let p = lib
        .remove_playlist_track(&playlist.id, &dawn_track.id)
        .unwrap();
    assert_eq!((p.revision, p.track_count), (5, 2));
    assert_eq!(
        order(&lib),
        vec![night_track.id.clone(), midnight_track.id.clone()]
    );
    let p = lib.update_playlist(&playlist.id, "Mix 2", None).unwrap();
    assert_eq!(
        (p.revision, p.name.as_str(), p.description.as_deref()),
        (6, "Mix 2", None)
    );
    assert_eq!(
        lib.get_playlist(&playlist.id).unwrap().unwrap().name,
        "Mix 2"
    );
    assert_eq!(lib.list_playlists().unwrap().len(), 1);

    // Removing a provider that owns one source preserves the logical track
    // and its playlist membership through the surviving local source.
    let keep = lib.create_playlist("Keep", None).unwrap();
    lib.add_playlist_track(&keep.id, &night_track.id).unwrap();
    lib.delete_provider(&remote.id).unwrap();
    assert_eq!(
        lib.get_track(&night_track.id)
            .unwrap()
            .unwrap()
            .sources
            .len(),
        1
    );
    assert_eq!(lib.playlist_tracks(&keep.id).unwrap()[0].id, night_track.id);
    assert_eq!(lib.library_counts().unwrap().tracks, 3);
    lib.delete_playlist(&playlist.id).unwrap();
    assert!(lib.get_playlist(&playlist.id).unwrap().is_none());
    assert_eq!(lib.list_playlists().unwrap().len(), 1);
    let counts = lib.library_counts().unwrap();
    assert_eq!(
        (
            counts.tracks,
            counts.albums,
            counts.artists,
            counts.playlists
        ),
        (3, 2, 3, 1)
    );
}

#[test]
fn provider_crud_health_and_generation_contracts() {
    let lib = Library::open_in_memory().unwrap();
    let mut secrets = BTreeMap::new();
    secrets.insert("token".to_string(), "TOP-SECRET-TOKEN".to_string());
    let created = lib
        .create_provider(&ProviderUpsert {
            id: None,
            category: ProviderCategory::Cloud,
            subtype: ProviderSubtype::Pan115,
            display_name: "  115 云盘  ".to_string(),
            config: BTreeMap::from([("root".to_string(), serde_json::json!("/music"))]),
            enabled: true,
            priority: 7,
            secrets: Some(SecretInput {
                credential_ref: Some("vault:115".to_string()),
                values: secrets,
            }),
        })
        .unwrap();
    assert!(!created.id.is_empty());
    assert_eq!(created.display_name, "115 云盘");
    assert_eq!(created.subtype, ProviderSubtype::Pan115);
    assert_eq!(created.category, ProviderCategory::Cloud);
    assert_eq!(created.online_state, OnlineState::Unknown);
    assert!(created.has_credentials);
    assert_eq!(created.priority, 7);
    assert_eq!(created.committed_scan_gen, 0);
    assert_eq!(lib.list_providers().unwrap().len(), 1);
    assert_eq!(lib.list_enabled_providers().unwrap().len(), 1);
    assert_eq!(lib.get_provider(&created.id).unwrap().id, created.id);

    // Updating without secrets preserves has_credentials; secrets never enter
    // the public config map.
    let updated = lib
        .update_provider(
            &created.id,
            &ProviderUpsert {
                id: Some(created.id.clone()),
                category: ProviderCategory::Cloud,
                subtype: ProviderSubtype::Pan115,
                display_name: "115 主账号".to_string(),
                config: BTreeMap::from([("root".to_string(), serde_json::json!("/new"))]),
                enabled: true,
                priority: 9,
                secrets: None,
            },
        )
        .unwrap();
    assert_eq!(updated.display_name, "115 主账号");
    assert_eq!(updated.priority, 9);
    assert!(updated.has_credentials);
    assert_eq!(updated.config.get("root"), Some(&serde_json::json!("/new")));
    assert!(!updated.config.contains_key("token"));
    let mismatch = lib.update_provider(
        &created.id,
        &ProviderUpsert {
            id: Some("other-id".to_string()),
            category: ProviderCategory::Cloud,
            subtype: ProviderSubtype::Pan115,
            display_name: "x".to_string(),
            config: BTreeMap::new(),
            enabled: true,
            priority: 0,
            secrets: None,
        },
    );
    assert!(mismatch.is_err());

    let disabled = lib.set_provider_enabled(&created.id, false).unwrap();
    assert!(!disabled.enabled);
    assert_eq!(disabled.online_state, OnlineState::Disabled);
    assert!(lib.list_enabled_providers().unwrap().is_empty());
    let still_disabled = lib
        .update_provider_health(&created.id, OnlineState::Online, None)
        .unwrap();
    assert_eq!(still_disabled.online_state, OnlineState::Disabled);
    let enabled = lib.set_provider_enabled(&created.id, true).unwrap();
    assert!(enabled.enabled);
    assert_eq!(enabled.online_state, OnlineState::Unknown);
    let offline = lib
        .update_provider_health(&created.id, OnlineState::Offline, Some("E_NET"))
        .unwrap();
    assert_eq!(offline.online_state, OnlineState::Offline);
    assert_eq!(offline.last_error_code.as_deref(), Some("E_NET"));
    assert!(offline.last_check_at.is_some());
    let online = lib
        .update_provider_health(&created.id, OnlineState::Online, Some("ignored"))
        .unwrap();
    assert_eq!(online.online_state, OnlineState::Online);
    assert!(online.last_error_code.is_none());

    let gen5 = lib.set_provider_generation(&created.id, 5).unwrap();
    assert_eq!(gen5.committed_scan_gen, 5);
    assert_eq!(
        lib.set_provider_generation(&created.id, 5)
            .unwrap()
            .committed_scan_gen,
        5
    );
    assert!(lib.set_provider_generation(&created.id, 4).is_err());
    assert_eq!(lib.get_provider(&created.id).unwrap().committed_scan_gen, 5);
    let dirs = vec![sonora_library::ProviderDirectoryInput {
        remote_key: "folder-1".to_string(),
        remote_path: "/Music/Albums/".to_string(),
        parent_path: "/Music".to_string(),
        name: "Albums".to_string(),
    }];
    lib.set_provider_directories(&created.id, &dirs).unwrap();
    let stored_dirs = lib.list_provider_directories(&created.id).unwrap();
    assert_eq!(stored_dirs.len(), 1);
    assert_eq!(stored_dirs[0].remote_path, "Music/Albums");
    assert_eq!(stored_dirs[0].last_seen_gen, 5);

    lib.delete_provider(&created.id).unwrap();
    assert!(lib.list_providers().unwrap().is_empty());
    assert!(lib.get_provider(&created.id).is_err());
    assert!(lib.delete_provider(&created.id).is_err());
}

#[test]
fn snapshot_json_roundtrip_artwork_lyrics_playlists_and_merge() {
    let dir = TempDir::new().unwrap();
    let root = dir.path().join("music");
    let night = root.join("foo/night.wav");
    write_tagged_wav(
        &night,
        1000,
        &FixtureTag {
            lyrics: Some("[00:01.00]Snapshot lyric"),
            replay_gain: true,
            cover: true,
            ..FixtureTag::basic("夜航", "林墨 / 苏晚", "第一张", "流行")
        },
    );
    let source_lib = Library::open_in_memory().unwrap();
    let local = local_provider(&source_lib, &root);
    scan(&source_lib, &local.id, ScanMode::Incremental, None);
    let track = find_track(&source_lib, "夜航");

    // A second provider contributes a multi-source link and a secret that
    // must never appear in the exported snapshot.
    let mut secrets = BTreeMap::new();
    secrets.insert(
        "password".to_string(),
        "NEVER-EXPORT-THIS-PASSWORD".to_string(),
    );
    let remote = source_lib
        .create_provider(&ProviderUpsert {
            id: Some("remote-snapshot".to_string()),
            category: ProviderCategory::Cloud,
            subtype: ProviderSubtype::WebdavCloud,
            display_name: "Snapshot remote".to_string(),
            config: BTreeMap::from([("root".to_string(), serde_json::json!("/music"))]),
            enabled: true,
            priority: 5,
            secrets: Some(SecretInput {
                credential_ref: None,
                values: secrets,
            }),
        })
        .unwrap();
    let run = source_lib
        .begin_scan(&request(&remote.id, ScanMode::Incremental, None))
        .unwrap();
    let entry = remote_entry(
        "snap-remote-1",
        "cloud/night.flac",
        "夜航",
        &["林墨", "苏晚"],
        "第一张",
        1000,
        "flac",
        96_000,
        24,
        2_300,
        4_000,
        500,
        "etag-snap",
    );
    source_lib.stage_parsed_entries(&run.id, &[entry]).unwrap();
    source_lib.commit_scan(&run.id).unwrap();
    source_lib.set_favorite(&track.id, true).unwrap();
    source_lib.record_play_at(&track.id, 1_234_567).unwrap();
    let playlist = source_lib
        .create_playlist("Snapshot Mix", Some("portable"))
        .unwrap();
    source_lib
        .add_playlist_track(&playlist.id, &track.id)
        .unwrap();

    let snapshot = source_lib.export_snapshot().unwrap();
    assert_eq!(
        snapshot.schema_version,
        sonora_library::SNAPSHOT_SCHEMA_VERSION
    );
    assert_eq!(snapshot.providers.len(), 2);
    assert_eq!(snapshot.tracks.len(), 1);
    assert_eq!(snapshot.tracks[0].sources.len(), 2);
    assert_eq!(snapshot.playlists.len(), 1);
    assert_eq!(snapshot.artworks.len(), 1);
    assert!(snapshot.tracks[0].track.favorite);
    assert_eq!(snapshot.tracks[0].track.play_count, 1);
    let json = source_lib.export_snapshot_json().unwrap();
    assert!(!json.contains("NEVER-EXPORT-THIS-PASSWORD"));
    assert!(json.contains("\"schema_version\": 1"));

    let artwork_dir = dir.path().join("imported-art");
    let imported = Library::open_in_memory().unwrap();
    imported.set_artwork_dir(Some(artwork_dir.clone()));
    let summary = imported.import_snapshot_json(&json, false).unwrap();
    assert_eq!(summary.providers, 2);
    assert_eq!(summary.tracks, 1);
    assert_eq!(summary.sources, 2);
    assert_eq!(summary.playlists, 1);
    assert_eq!(summary.playlist_entries, 1);
    assert_eq!(summary.artworks, 1);
    let imported_counts = imported.library_counts().unwrap();
    assert_eq!(
        (
            imported_counts.tracks,
            imported_counts.albums,
            imported_counts.artists,
            imported_counts.playlists
        ),
        (1, 1, 2, 1)
    );
    let imported_track = imported.get_track(&track.id).unwrap().unwrap();
    assert_eq!(imported_track.track.title, "夜航");
    assert_eq!(imported_track.track.artists, vec!["林墨", "苏晚"]);
    assert!(imported_track.track.favorite);
    assert_eq!(imported_track.track.play_count, 1);
    assert_eq!(imported_track.track.last_played_at, Some(1_234_567));
    assert!(imported_track.track.multi_source);
    assert_eq!(imported_track.sources.len(), 2);
    let local_src = imported_track
        .sources
        .iter()
        .find(|s| s.provider_id == local.id)
        .unwrap();
    assert_eq!(local_src.replay_gain_track_db, Some(-6.5));
    assert_eq!(local_src.replay_gain_album_peak, Some(1.01));
    let imported_art = imported.track_artwork(&track.id).unwrap().unwrap();
    assert_eq!(imported_art.bytes, PNG_COVER);
    let imported_art_path = imported_art.path.clone().unwrap();
    assert!(imported_art_path.starts_with(&artwork_dir));
    assert!(imported_art_path.is_file());
    let imported_lyrics = imported.get_lyrics(&track.id).unwrap().unwrap();
    assert_eq!(imported_lyrics.origin, "embedded");
    assert_eq!(imported_lyrics.lines[0].text, "Snapshot lyric");
    let imported_playlist = imported.get_playlist(&playlist.id).unwrap().unwrap();
    assert_eq!(imported_playlist.name, "Snapshot Mix");
    assert_eq!(imported_playlist.track_count, 1);
    assert_eq!(imported_playlist.revision, 1);
    assert_eq!(
        imported.playlist_tracks(&playlist.id).unwrap()[0].id,
        track.id
    );
    let imported_remote = imported.get_provider(&remote.id).unwrap();
    assert!(imported_remote.has_credentials);
    assert_eq!(
        imported_remote.config.get("root"),
        Some(&serde_json::json!("/music"))
    );
    assert!(!imported_remote.config.contains_key("password"));

    // Re-importing in merge mode does not duplicate records. Merge keeps
    // max(play_count), OR(favorite), and a newer local playlist revision.
    imported.record_play_at(&track.id, 2_000_000).unwrap();
    assert_eq!(
        imported
            .get_track(&track.id)
            .unwrap()
            .unwrap()
            .track
            .play_count,
        2
    );
    let merged = imported.import_snapshot_json(&json, true).unwrap();
    assert_eq!(merged.tracks, 1);
    assert_eq!(merged.sources, 2);
    assert_eq!(imported.library_counts().unwrap().tracks, 1);
    let after_merge = imported.get_track(&track.id).unwrap().unwrap();
    assert_eq!(after_merge.sources.len(), 2);
    assert!(after_merge.track.favorite);
    assert_eq!(after_merge.track.play_count, 2);
    assert_eq!(after_merge.track.last_played_at, Some(2_000_000));
    let newer = imported
        .update_playlist(&playlist.id, "Local Newer", Some("kept"))
        .unwrap();
    assert_eq!(newer.revision, 2);
    imported.import_snapshot_json(&json, true).unwrap();
    let kept = imported.get_playlist(&playlist.id).unwrap().unwrap();
    assert_eq!(kept.name, "Local Newer");
    assert_eq!(kept.revision, 2);
    assert_eq!(
        imported.playlist_tracks(&playlist.id).unwrap()[0].id,
        track.id
    );
}

#[test]
fn scraped_lyrics_override_existing_takes_precedence_while_missing_only_defers_to_embedded() {
    let dir = TempDir::new().unwrap();
    let root = dir.path().join("music");
    fs::create_dir_all(&root).unwrap();
    let file = root.join("override.wav");
    let mut tag = FixtureTag::basic("Override Song", "Tester", "Test Album", "Pop");
    tag.lyrics = Some("[00:01.00]Embedded old line");
    write_tagged_wav(&file, 1000, &tag);

    let lib = Library::open_in_memory().unwrap();
    let provider = local_provider(&lib, &root);
    let outcome = scan(&lib, &provider.id, ScanMode::Incremental, None);
    assert_eq!(outcome.added, 1);
    let track = find_track(&lib, "Override Song");

    // 1. Default embedded lyrics are returned first.
    let initial = lib.get_lyrics(&track.id).unwrap().unwrap();
    assert_eq!(initial.origin, "embedded");
    assert_eq!(initial.lines[0].text, "Embedded old line");

    // 2. Writing scraped lyrics with overwrite_lyrics=false must defer to embedded lyrics.
    lib.apply_scraped_metadata_with_options(
        &track.id,
        None,
        None,
        None,
        None,
        Some("[00:01.00]Fallback scraped line"),
        None,
        false,
    )
    .unwrap();
    let still_embedded = lib.get_lyrics(&track.id).unwrap().unwrap();
    assert_eq!(still_embedded.origin, "embedded");
    assert_eq!(still_embedded.lines[0].text, "Embedded old line");

    // 3. Writing scraped lyrics with overwrite_lyrics=true takes precedence.
    lib.apply_scraped_metadata_with_options(
        &track.id,
        None,
        None,
        None,
        None,
        Some("[00:01.00]New QQ bilingual line\n[00:01.00]新的双语歌词"),
        None,
        true,
    )
    .unwrap();
    let overridden = lib.get_lyrics(&track.id).unwrap().unwrap();
    assert_eq!(overridden.origin, "scraped");
    assert!(overridden.lines[0].text.contains("New QQ bilingual line"));
    assert_eq!(overridden.lines[0].translation.as_deref(), Some("新的双语歌词"));
}

#[test]
fn apply_scraped_metadata_updates_identity_album_and_survives_refresh_track() {
    let dir = TempDir::new().unwrap();
    let root = dir.path().join("music");
    fs::create_dir_all(&root).unwrap();
    let file = root.join("bare.wav");
    let tag = FixtureTag::basic("Bare Song", "周杰伦", "", "Pop");
    write_tagged_wav(&file, 1000, &tag);

    let lib = Library::open_in_memory().unwrap();
    let provider = local_provider(&lib, &root);
    let outcome = scan(&lib, &provider.id, ScanMode::Incremental, None);
    assert_eq!(outcome.added, 1);
    let track = find_track(&lib, "Bare Song");
    assert!(track.album.is_none());
    let source_id = lib.sources_for_track(&track.id).unwrap()[0].id.clone();

    let fake_jpg = [0xFFu8, 0xD8, 0xFF, 0xE0, 0, 16, b'J', b'F', b'I', b'F', 0, 1, 1, 0, 0, 1, 0, 1, 0, 0, 0xFF, 0xD9];
    lib.apply_scraped_metadata_with_options(
        &track.id,
        Some("叶惠美"),
        Some("周杰伦"),
        None,
        Some(2003),
        None,
        Some(("image/jpeg", &fake_jpg)),
        false,
    )
    .unwrap();

    let albums = lib.list_albums(&sonora_core::BrowseQuery { search: Some("叶惠美".into()), limit: 10, offset: 0 }).unwrap();
    assert_eq!(albums.len(), 1);
    assert!(!albums[0].key.starts_with('|'), "identity_album must be populated: {}", albums[0].key);
    let by_album = lib.tracks_by_album("叶惠美").unwrap();
    assert_eq!(by_album.len(), 1);
    assert_eq!(by_album[0].id, track.id);
    let scraped_key = lib.get_track(&track.id).unwrap().unwrap().track.cover_key.unwrap();
    assert!(scraped_key.starts_with("scraped:"));
    assert_eq!(lib.artwork_bytes(&scraped_key).unwrap().unwrap().bytes, fake_jpg);

    // Trigger refresh_track via preferred source update and verify scraped cover survives.
    lib.set_preferred_source(&track.id, Some(&source_id)).unwrap();
    let after_refresh = lib.get_track(&track.id).unwrap().unwrap().track;
    assert_eq!(after_refresh.cover_key.as_deref(), Some(scraped_key.as_str()));
    assert_eq!(lib.artwork_bytes(&scraped_key).unwrap().unwrap().bytes, fake_jpg);
}

#[test]
fn update_track_metadata_overwrites_all_fields_updates_artists_and_survives_refresh() {
    let dir = TempDir::new().unwrap();
    let root = dir.path().join("music");
    fs::create_dir_all(&root).unwrap();
    let file = root.join("old.wav");
    let mut tag = FixtureTag::basic("Old Title", "Old Solo Artist", "Old Album", "Jazz");
    tag.year = 1998;
    tag.lyrics = Some("[00:01.00]Old embedded lyric");
    write_tagged_wav(&file, 1000, &tag);

    let lib = Library::open_in_memory().unwrap();
    let provider = local_provider(&lib, &root);
    let outcome = scan(&lib, &provider.id, ScanMode::Incremental, None);
    assert_eq!(outcome.added, 1);
    let track = find_track(&lib, "Old Title");
    let source_id = lib.sources_for_track(&track.id).unwrap()[0].id.clone();

    let new_png = [0x89u8, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10];
    let applied = lib
        .update_track_metadata(
            &track.id,
            &sonora_library::TrackTagUpdate {
                title: Some("New Overwritten Title".into()),
                artists: Some(vec!["Artist Alpha / Artist Beta".into()]),
                album: Some("New Album".into()),
                album_artist: Some("Artist Alpha".into()),
                genre: Some("Synthwave".into()),
                year: Some(2025),
                disc_no: Some(2),
                track_no: Some(9),
                lyrics: Some("[00:01.00]New overridden lyric".into()),
                cover: Some(("image/png".into(), new_png.to_vec())),
                overwrite_lyrics: true,
                allow_clear: true,
            },
        )
        .unwrap();
    for expected in ["title", "artist", "album", "album_artist", "genre", "year", "disc_no", "track_no", "lyrics", "cover"] {
        assert!(applied.contains(&expected.to_string()), "missing applied field {expected}");
    }

    // Artist table must reflect new artists and prune orphaned old artist.
    let artists = lib.list_artists(&sonora_core::BrowseQuery { search: None, limit: 50, offset: 0 }).unwrap();
    let names: Vec<String> = artists.into_iter().map(|a| a.name).collect();
    assert!(!names.contains(&"Old Solo Artist".to_string()), "old orphan artist should be pruned: {names:?}");
    assert!(names.contains(&"Artist Alpha".to_string()));
    assert!(names.contains(&"Artist Beta".to_string()));

    // Overwritten lyrics must win over embedded lyrics.
    let lrc = lib.get_lyrics(&track.id).unwrap().unwrap();
    assert_eq!(lrc.origin, "scraped");
    assert_eq!(lrc.lines[0].text, "New overridden lyric");

    // refresh_track via set_preferred_source must NOT revert title/artists/album/genre/year/cover!
    lib.set_preferred_source(&track.id, Some(&source_id)).unwrap();
    let after = lib.get_track(&track.id).unwrap().unwrap().track;
    assert_eq!(after.title, "New Overwritten Title");
    assert_eq!(after.artists, vec!["Artist Alpha".to_string(), "Artist Beta".to_string()]);
    assert_eq!(after.album.as_deref(), Some("New Album"));
    assert_eq!(after.album_artist.as_deref(), Some("Artist Alpha"));
    assert_eq!(after.genre.as_deref(), Some("Synthwave"));
    assert_eq!(after.year, Some(2025));
    let cover_key = after.cover_key.unwrap();
    assert!(cover_key.starts_with("scraped:"));
    assert_eq!(lib.artwork_bytes(&cover_key).unwrap().unwrap().bytes, new_png);
}

#[test]
fn delete_provider_refreshes_surviving_multi_source_tracks() {
    let lib = Library::open_in_memory().unwrap();
    let nas = lib
        .create_provider(&ProviderUpsert {
            id: None,
            category: ProviderCategory::Nas,
            subtype: ProviderSubtype::WebdavNas,
            display_name: "NAS".into(),
            config: Default::default(),
            enabled: true,
            priority: 20,
            secrets: None,
        })
        .unwrap();
    let pan115 = lib
        .create_provider(&ProviderUpsert {
            id: None,
            category: ProviderCategory::Cloud,
            subtype: ProviderSubtype::Pan115,
            display_name: "115".into(),
            config: Default::default(),
            enabled: true,
            priority: 10,
            secrets: None,
        })
        .unwrap();

    let cover = vec![0xFFu8, 0xD8, 0xFF, 0xE0, 1, 2, 3, 4, 5, 6];
    for (prov, key, path, with_cover) in [
        (&nas, "/nas/song.flac", "/nas/song.flac", true),
        (&pan115, "pick-song", "/115/song.flac", true),
    ] {
        let run = lib
            .begin_scan(&ScanRequest {
                provider_id: prov.id.clone(),
                mode: ScanMode::Incremental,
                folder: None,
                reread_tags: false,
            })
            .unwrap();
        lib.stage_parsed_entries(
            &run.id,
            &[ParsedScanEntry {
                remote_key: key.into(),
                remote_path: path.into(),
                file_size: 20_000_000,
                mtime_ms: Some(1_000),
                etag: None,
                metadata: sonora_core::MediaMetadata {
                    title: "Surviving Song".into(),
                    artists: vec!["Tester".into()],
                    album: Some("Album X".into()),
                    duration_ms: 180_000,
                    codec: Some("flac".into()),
                    sample_rate: Some(48_000),
                    bit_depth: Some(24),
                    channels: Some(2),
                    has_embedded_cover: with_cover,
                    cover_bytes: if with_cover { Some(cover.clone()) } else { None },
                    cover_mime: Some("image/jpeg".into()),
                    has_embedded_lrc: true,
                    lyrics: Some("[00:01.00]Still here".into()),
                    ..Default::default()
                },
                sidecar_lrc: None,
            }],
        )
        .unwrap();
        lib.commit_scan(&run.id).unwrap();
    }

    let before = lib.list_tracks(&TrackQuery::default()).unwrap();
    assert_eq!(before.len(), 1);
    assert_eq!(before[0].source_count, 2);
    assert!(before[0].multi_source);

    lib.delete_provider(&nas.id).unwrap();

    let after = lib.list_tracks(&TrackQuery::default()).unwrap();
    assert_eq!(after.len(), 1);
    assert_eq!(after[0].source_count, 1);
    assert!(!after[0].multi_source);
    assert!(after[0].cover_key.is_some());
    let detail = lib.get_track(&after[0].id).unwrap().unwrap();
    assert_eq!(detail.sources.len(), 1);
    assert_eq!(detail.sources[0].provider_id, pan115.id);
    assert_eq!(detail.track.preferred_source_id.as_deref(), Some(detail.sources[0].id.as_str()));
}
