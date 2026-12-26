use super::*;
use crate::resampler::StereoResampler;
use flacenc::component::BitRepr;
use flacenc::error::Verify;
use opus_rs::{Application as OpusApplication, OpusEncoder};
use std::io::{Cursor, Read, Seek, SeekFrom};
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::{MediaSourceStream, MediaSourceStreamOptions};
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

struct MemoryReader { cursor: Cursor<Vec<u8>> }
impl Read for MemoryReader { fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> { self.cursor.read(b) } }
impl Seek for MemoryReader { fn seek(&mut self, p: SeekFrom) -> std::io::Result<u64> { self.cursor.seek(p) } }
impl AudioSourceReader for MemoryReader { fn byte_len(&self) -> u64 { self.cursor.get_ref().len() as u64 } }

struct FlakyReader { data: Vec<u8>, pos: usize, fail_after: usize }
impl Read for FlakyReader {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.pos >= self.fail_after { return Err(std::io::Error::new(std::io::ErrorKind::ConnectionReset, "fixture network dropped")); }
        if self.pos >= self.data.len() { return Ok(0); }
        let n = buf.len().min(self.fail_after - self.pos).min(self.data.len() - self.pos);
        buf[..n].copy_from_slice(&self.data[self.pos..self.pos + n]);
        self.pos += n;
        Ok(n)
    }
}
impl Seek for FlakyReader {
    fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
        let target = match pos { SeekFrom::Start(v) => v as i64, SeekFrom::End(v) => self.data.len() as i64 + v, SeekFrom::Current(v) => self.pos as i64 + v };
        if target < 0 { return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "negative seek")); }
        self.pos = target as usize;
        Ok(self.pos as u64)
    }
}
impl AudioSourceReader for FlakyReader { fn byte_len(&self) -> u64 { self.data.len() as u64 } }

fn wav(rate: u32, frames: usize, hz: f32) -> Vec<u8> {
    let data_len = (frames * 4) as u32;
    let mut out = Vec::with_capacity(44 + data_len as usize);
    out.extend_from_slice(b"RIFF"); out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt "); out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes()); out.extend_from_slice(&(rate * 4).to_le_bytes());
    out.extend_from_slice(&4u16.to_le_bytes()); out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data"); out.extend_from_slice(&data_len.to_le_bytes());
    for i in 0..frames {
        let v = ((i as f32 * hz * std::f32::consts::TAU / rate as f32).sin() * 18000.0) as i16;
        out.extend_from_slice(&v.to_le_bytes()); out.extend_from_slice(&v.to_le_bytes());
    }
    out
}

/// Encode a real FLAC stream in-process using the pure-Rust dev-dependency.
fn flac(rate: u32, frames: usize, hz: f32) -> Vec<u8> {
    let mut samples = Vec::with_capacity(frames * 2);
    for i in 0..frames {
        let v = ((i as f32 * hz * std::f32::consts::TAU / rate as f32).sin() * 12000.0) as i32;
        samples.push(v);
        samples.push(v);
    }
    let config = flacenc::config::Encoder::default().into_verified().expect("valid FLAC config");
    let source = flacenc::source::MemSource::from_samples(&samples, 2, 16, rate as usize);
    let stream = flacenc::encode_with_fixed_block_size(&config, source, config.block_size).expect("encode FLAC");
    let mut sink = flacenc::bitsink::ByteSink::new();
    stream.write(&mut sink).expect("serialize FLAC");
    sink.as_slice().to_vec()
}

fn ogg_crc(data: &[u8]) -> u32 {
    let mut table = [0u32; 256];
    for i in 0..256u32 {
        let mut r = i << 24;
        for _ in 0..8 {
            r = if r & 0x8000_0000 != 0 { (r << 1) ^ 0x04c1_1db7 } else { r << 1 };
        }
        table[i as usize] = r;
    }
    let mut crc = 0u32;
    for &b in data {
        crc = (crc << 8) ^ table[((crc >> 24) as u8 ^ b) as usize];
    }
    crc
}

fn ogg_page(serial: u32, seq: u32, granule: u64, header_type: u8, payload: &[u8]) -> Vec<u8> {
    let mut segments = Vec::new();
    let mut remaining = payload.len();
    loop {
        if remaining == 0 { segments.push(0); break; }
        if remaining < 255 { segments.push(remaining as u8); break; }
        segments.push(255);
        remaining -= 255;
    }
    let mut page = Vec::with_capacity(27 + segments.len() + payload.len());
    page.extend_from_slice(b"OggS");
    page.push(0);
    page.push(header_type);
    page.extend_from_slice(&granule.to_le_bytes());
    page.extend_from_slice(&serial.to_le_bytes());
    page.extend_from_slice(&seq.to_le_bytes());
    page.extend_from_slice(&[0, 0, 0, 0]);
    page.push(segments.len() as u8);
    page.extend_from_slice(&segments);
    page.extend_from_slice(payload);
    let crc = ogg_crc(&page);
    page[22..26].copy_from_slice(&crc.to_le_bytes());
    page
}

/// Encode real Opus packets with the pure-Rust `opus-rs` encoder and mux them
/// into a standards-compliant Ogg Opus stream (OpusHead/OpusTags pages).
fn opus_ogg(rate: u32, frames: usize, hz: f32) -> Vec<u8> {
    const SERIAL: u32 = 0x536f_6e6f;
    const FRAME_SIZE: usize = 960; // 20 ms at 48 kHz
    assert_eq!(rate, 48_000);
    assert_eq!(frames % FRAME_SIZE, 0);
    let mut enc = OpusEncoder::new(48_000, 2, OpusApplication::Audio).unwrap();
    enc.bitrate_bps = 128_000;
    let mut out = vec![0u8; 1500];
    let mut packets = Vec::new();
    for chunk in 0..(frames / FRAME_SIZE) {
        let mut pcm = Vec::with_capacity(FRAME_SIZE * 2);
        for i in 0..FRAME_SIZE {
            let n = chunk * FRAME_SIZE + i;
            let v = (n as f32 * hz * std::f32::consts::TAU / 48_000.0).sin() * 0.4;
            pcm.push(v);
            pcm.push(v);
        }
        let n = enc.encode(&pcm, FRAME_SIZE, &mut out).expect("encode Opus frame");
        packets.push(out[..n].to_vec());
    }
    let mut head = Vec::new();
    head.extend_from_slice(b"OpusHead");
    head.push(1);
    head.push(2);
    head.extend_from_slice(&0u16.to_le_bytes()); // pre-skip
    head.extend_from_slice(&48_000u32.to_le_bytes());
    head.extend_from_slice(&0u16.to_le_bytes()); // output gain
    head.push(0); // stereo family 0
    let mut tags = Vec::new();
    tags.extend_from_slice(b"OpusTags");
    tags.extend_from_slice(&6u32.to_le_bytes());
    tags.extend_from_slice(b"sonora");
    tags.extend_from_slice(&0u32.to_le_bytes());
    let mut ogg = ogg_page(SERIAL, 0, 0, 0x02, &head);
    ogg.extend_from_slice(&ogg_page(SERIAL, 1, 0, 0x00, &tags));
    let mut granule = 0u64;
    for (i, packet) in packets.iter().enumerate() {
        granule += FRAME_SIZE as u64;
        let header_type = if i + 1 == packets.len() { 0x04 } else { 0x00 };
        ogg.extend_from_slice(&ogg_page(SERIAL, (2 + i) as u32, granule, header_type, packet));
    }
    ogg
}

fn tone_pcm(rate: u32, frames: usize, hz: f32, amplitude: f32) -> Vec<f32> {
    let mut pcm = Vec::with_capacity(frames * 2);
    for i in 0..frames {
        let v = (i as f32 * hz * std::f32::consts::TAU / rate as f32).sin() * amplitude;
        pcm.push(v);
        pcm.push(v);
    }
    pcm
}

/// Encode a real ADTS AAC-LC stream with the pure-Rust rusty_aac encoder.
fn aac_adts(rate: u32, frames: usize, hz: f32) -> Vec<u8> {
    use rusty_aac::{write_adts_header, AacEncoder, AacEncoderConfig, AdtsHeader};
    let pcm = tone_pcm(rate, frames, hz, 0.35);
    let mut encoder = AacEncoder::new(AacEncoderConfig { bitrate_bps: 128_000, ..AacEncoderConfig::default() });
    encoder.push_pcm(&pcm, 2, rate).expect("push AAC PCM");
    encoder.finish();
    let mut adts = Vec::new();
    while let Ok(packet) = encoder.next_packet() {
        adts.extend(write_adts_header(&AdtsHeader {
            object_type: 2,
            sample_rate: rate,
            channels: 2,
            frame_length: 7 + packet.data.len(),
            header_len: 7,
        }));
        adts.extend(packet.data);
    }
    adts
}

/// Encode a real MPEG Layer III stream with the pure-Rust rusty_mp3 encoder.
fn mp3(rate: u32, frames: usize, hz: f32) -> Vec<u8> {
    use rusty_mp3::{Mp3Encoder, Mp3EncoderConfig};
    let pcm = tone_pcm(rate, frames, hz, 0.35);
    Mp3Encoder::new(Mp3EncoderConfig { bitrate_kbps: 128, vbr_quality: None })
        .encode_f32_parallel(&pcm, 2, rate, 1)
        .expect("encode MP3")
}

fn be16(out: &mut Vec<u8>, v: u16) { out.extend_from_slice(&v.to_be_bytes()); }
fn be32(out: &mut Vec<u8>, v: u32) { out.extend_from_slice(&v.to_be_bytes()); }
fn mp4_atom(kind: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(8 + payload.len());
    be32(&mut out, (8 + payload.len()) as u32);
    out.extend_from_slice(kind);
    out.extend_from_slice(payload);
    out
}
fn mp4_full(kind: &[u8; 4], version: u8, flags: u32, body: &[u8]) -> Vec<u8> {
    let mut payload = Vec::with_capacity(4 + body.len());
    payload.push(version);
    payload.extend_from_slice(&flags.to_be_bytes()[1..]);
    payload.extend_from_slice(body);
    mp4_atom(kind, &payload)
}

fn build_alac_m4a(cookie: &[u8], rate: u32, frame_size: u32, samples_per_channel: u32, packet_sizes: &[u32], packets: &[u8], chunk_offset: u32) -> Vec<u8> {
    // Minimal ISO BMFF audio-only M4A with a single ALAC sample entry.
    let ftyp = mp4_atom(b"ftyp", b"M4A \0\0\0\0M4A isommp42");
    let mut mvhd_body = Vec::new();
    be32(&mut mvhd_body, 0); be32(&mut mvhd_body, 0);
    be32(&mut mvhd_body, rate); be32(&mut mvhd_body, samples_per_channel);
    be32(&mut mvhd_body, 0x0001_0000); be16(&mut mvhd_body, 0x0100);
    be16(&mut mvhd_body, 0); be32(&mut mvhd_body, 0); be32(&mut mvhd_body, 0);
    for m in [0x0001_0000u32, 0, 0, 0, 0x0001_0000, 0, 0, 0, 0x4000_0000] { be32(&mut mvhd_body, m); }
    for _ in 0..6 { be32(&mut mvhd_body, 0); }
    be32(&mut mvhd_body, 2);
    let mvhd = mp4_full(b"mvhd", 0, 0, &mvhd_body);

    let mut tkhd_body = Vec::new();
    be32(&mut tkhd_body, 0); be32(&mut tkhd_body, 0);
    be32(&mut tkhd_body, 1); be32(&mut tkhd_body, 0);
    be32(&mut tkhd_body, samples_per_channel);
    be32(&mut tkhd_body, 0); be32(&mut tkhd_body, 0);
    be16(&mut tkhd_body, 0); be16(&mut tkhd_body, 0); be16(&mut tkhd_body, 0x0100); be16(&mut tkhd_body, 0);
    for m in [0x0001_0000u32, 0, 0, 0, 0x0001_0000, 0, 0, 0, 0x4000_0000] { be32(&mut tkhd_body, m); }
    be32(&mut tkhd_body, 0); be32(&mut tkhd_body, 0);
    let tkhd = mp4_full(b"tkhd", 0, 0x0000_0007, &tkhd_body);

    let mut mdhd_body = Vec::new();
    be32(&mut mdhd_body, 0); be32(&mut mdhd_body, 0);
    be32(&mut mdhd_body, rate); be32(&mut mdhd_body, samples_per_channel);
    be16(&mut mdhd_body, 0x55c4); be16(&mut mdhd_body, 0);
    let mdhd = mp4_full(b"mdhd", 0, 0, &mdhd_body);
    let mut hdlr_body = Vec::new();
    be32(&mut hdlr_body, 0); hdlr_body.extend_from_slice(b"soun");
    for _ in 0..3 { be32(&mut hdlr_body, 0); }
    hdlr_body.extend_from_slice(b"Sound\0");
    let hdlr = mp4_full(b"hdlr", 0, 0, &hdlr_body);
    let smhd = mp4_full(b"smhd", 0, 0, &[0, 0, 0, 0]);
    let url = mp4_full(b"url ", 0, 1, &[]);
    let mut dref_body = Vec::new(); be32(&mut dref_body, 1); dref_body.extend_from_slice(&url);
    let dinf = mp4_atom(b"dinf", &mp4_full(b"dref", 0, 0, &dref_body));

    let mut audio = Vec::new();
    audio.extend_from_slice(&[0u8; 6]); be16(&mut audio, 1);
    be16(&mut audio, 0); be16(&mut audio, 0); be32(&mut audio, 0);
    be16(&mut audio, 2); be16(&mut audio, 16); be16(&mut audio, 0); be16(&mut audio, 0);
    be32(&mut audio, rate << 16);
    let mut cookie_body = vec![0u8; 4]; cookie_body.extend_from_slice(cookie);
    audio.extend_from_slice(&mp4_atom(b"alac", &cookie_body));
    let sample_entry = mp4_atom(b"alac", &audio);
    let mut stsd_body = Vec::new(); be32(&mut stsd_body, 1); stsd_body.extend_from_slice(&sample_entry);
    let stsd = mp4_full(b"stsd", 0, 0, &stsd_body);

    let count = packet_sizes.len() as u32;
    let mut stts_body = Vec::new(); be32(&mut stts_body, 1); be32(&mut stts_body, count); be32(&mut stts_body, frame_size);
    let stts = mp4_full(b"stts", 0, 0, &stts_body);
    let mut stsc_body = Vec::new(); be32(&mut stsc_body, 1); be32(&mut stsc_body, 1); be32(&mut stsc_body, count); be32(&mut stsc_body, 1);
    let stsc = mp4_full(b"stsc", 0, 0, &stsc_body);
    let mut stsz_body = Vec::new(); be32(&mut stsz_body, 0); be32(&mut stsz_body, count);
    for s in packet_sizes { be32(&mut stsz_body, *s); }
    let stsz = mp4_full(b"stsz", 0, 0, &stsz_body);
    let mut stco_body = Vec::new(); be32(&mut stco_body, 1); be32(&mut stco_body, chunk_offset);
    let stco = mp4_full(b"stco", 0, 0, &stco_body);
    let mut stbl_payload = Vec::new();
    for a in [stsd, stts, stsc, stsz, stco] { stbl_payload.extend_from_slice(&a); }
    let stbl = mp4_atom(b"stbl", &stbl_payload);
    let mut minf_payload = Vec::new();
    minf_payload.extend_from_slice(&smhd); minf_payload.extend_from_slice(&dinf); minf_payload.extend_from_slice(&stbl);
    let minf = mp4_atom(b"minf", &minf_payload);
    let mut mdia_payload = Vec::new();
    mdia_payload.extend_from_slice(&mdhd); mdia_payload.extend_from_slice(&hdlr); mdia_payload.extend_from_slice(&minf);
    let mdia = mp4_atom(b"mdia", &mdia_payload);
    let mut trak_payload = Vec::new(); trak_payload.extend_from_slice(&tkhd); trak_payload.extend_from_slice(&mdia);
    let trak = mp4_atom(b"trak", &trak_payload);
    let mut moov_payload = Vec::new(); moov_payload.extend_from_slice(&mvhd); moov_payload.extend_from_slice(&trak);
    let moov = mp4_atom(b"moov", &moov_payload);
    let mut out = Vec::new();
    out.extend_from_slice(&ftyp); out.extend_from_slice(&moov);
    out.extend_from_slice(&mp4_atom(b"mdat", packets));
    out
}

/// Encode real Apple Lossless packets with pure-Rust alac-encoder and wrap
/// them in a minimal standards-shaped M4A container for Symphonia's demuxer.
fn alac_m4a(rate: u32, frames: usize, hz: f32) -> Vec<u8> {
    use alac_encoder::{AlacEncoder, FormatDescription};
    const FRAME_SIZE: u32 = 4096;
    assert_eq!(frames % FRAME_SIZE as usize, 0);
    let input_format = FormatDescription::pcm::<i16>(rate as f64, 2);
    let output_format = FormatDescription::alac(rate as f64, FRAME_SIZE, 2);
    let mut encoder = AlacEncoder::new(&output_format);
    let cookie = encoder.magic_cookie();
    let pcm = tone_pcm(rate, frames, hz, 0.35);
    let mut raw = Vec::with_capacity(pcm.len() * 2);
    for sample in pcm { let v = (sample.clamp(-1.0, 1.0) * 32767.0) as i16; raw.extend_from_slice(&v.to_le_bytes()); }
    let mut packet_buf = vec![0u8; output_format.max_packet_size()];
    let mut sizes = Vec::new();
    let mut packets = Vec::new();
    for chunk in raw.chunks(FRAME_SIZE as usize * 2 * 2) {
        let n = encoder.encode(&input_format, chunk, &mut packet_buf);
        assert!(n > 0, "ALAC encoder returned an empty packet");
        sizes.push(n as u32);
        packets.extend_from_slice(&packet_buf[..n]);
    }
    let ftyp = mp4_atom(b"ftyp", b"M4A \0\0\0\0M4A isommp42");
    let placeholder = build_alac_m4a(&cookie, rate, FRAME_SIZE, frames as u32, &sizes, &packets, 0);
    let moov_len = placeholder.len() - ftyp.len() - (8 + packets.len());
    let offset = (ftyp.len() + moov_len + 8) as u32;
    build_alac_m4a(&cookie, rate, FRAME_SIZE, frames as u32, &sizes, &packets, offset)
}

fn track(id: &str, bytes: Vec<u8>, frames: usize) -> EngineTrack {
    let info = PlayableTrack {
        track_id: id.into(), source_id: format!("src-{id}"), title: format!("tone {id}"), artists: vec!["Sonora".into()],
        duration_ms: (frames as i64 * 1000 / 16000), gain_db: None, gain_peak: None, source_label: "test".into(),
        source_category: sonora_core::ProviderCategory::Local, source_subtype: sonora_core::ProviderSubtype::Local,
        codec: Some("pcm_s16le".into()), sample_rate: Some(16000), bit_depth: Some(16), bitrate: None, channels: Some(2),
    };
    EngineTrack::new(info, Box::new(MemoryReader { cursor: Cursor::new(bytes) }))
}

#[test]
fn virtual_sink_renders_decoded_pcm_and_exposes_chain() {
    let engine = AudioEngine::new_virtual(16000, 2).unwrap();
    engine.play_queue(vec![track("a", wav(16000, 16000, 440.0), 16000)], 0).unwrap();
    let mut rendered = Vec::new();
    for _ in 0..20 {
        std::thread::sleep(Duration::from_millis(10));
        rendered.extend(engine.virtual_sink().unwrap().render_frames(512));
        if rendered.iter().any(|s| s.abs() > 0.05) { break; }
    }
    assert!(rendered.iter().any(|s| s.abs() > 0.05), "decoded tone should reach the sink");
    let state = engine.get_state();
    assert_eq!(state.track_id.as_deref(), Some("a"));
    assert!(state.chain.output_sample_rate.is_some());
    assert!(state.chain.decoder.contains("Symphonia + cpal"));
}

#[test]
fn pause_stops_consumption_and_replaygain_can_be_bypassed() {
    let engine = AudioEngine::new_virtual(16000, 2).unwrap();
    engine.play_queue(vec![track("a", wav(16000, 16000, 440.0), 16000)], 0).unwrap();
    std::thread::sleep(Duration::from_millis(40));
    let sink = engine.virtual_sink().unwrap();
    let _ = sink.render_frames(200);
    engine.pause().unwrap();
    let _ = sink.render_frames(200);
    let before = engine.get_state().position_ms;
    let silent = sink.render_frames(200);
    assert!(silent.iter().all(|s| *s == 0.0));
    assert_eq!(before, engine.get_state().position_ms);
    engine.set_replay_gain(false);
    assert!(!engine.get_state().chain.replay_gain_enabled);
    engine.resume().unwrap();
    let again = sink.render_frames(200);
    assert!(again.iter().any(|s| *s != 0.0));
}

#[test]
fn invalid_queue_index_is_rejected() {
    let engine = AudioEngine::new_virtual(16000, 2).unwrap();
    let result = engine.play_queue(vec![track("a", wav(16000, 100, 440.0), 100)], 3);
    assert!(matches!(result, Err(EngineError::InvalidQueueIndex(3))));
}

#[test]
fn decode_failure_parks_in_error_with_track_and_source_identity() {
    let engine = AudioEngine::new_virtual(16000, 2).unwrap();
    let broken = track("broken", b"this is not an audio container".to_vec(), 1000);
    engine.play_queue(vec![broken], 0).unwrap();
    let mut state = engine.get_state();
    for _ in 0..50 {
        std::thread::sleep(Duration::from_millis(5));
        state = engine.get_state();
        if state.status == PlaybackStatus::Error { break; }
    }
    assert_eq!(state.status, PlaybackStatus::Error);
    assert_eq!(state.track_id.as_deref(), Some("broken"));
    assert_eq!(state.source_id.as_deref(), Some("src-broken"));
    assert!(state.error.is_some());
    let silent = engine.virtual_sink().unwrap().render_frames(128);
    assert!(silent.iter().all(|sample| *sample == 0.0));
}

#[test]
fn flac_codec_decodes_real_pure_rust_stream_to_virtual_sink() {
    // Use whole encoder blocks; flacenc emits one independent frame per block.
    let bytes = flac(44100, 8192, 660.0);
    assert!(bytes.starts_with(b"fLaC"), "fixture must be a real FLAC container");
    assert!(bytes.len() > 1000, "fixture unexpectedly tiny: {}", bytes.len());
    let probe_mss = MediaSourceStream::new(Box::new(Cursor::new(bytes.clone())), MediaSourceStreamOptions::default());
    let direct_probe = symphonia::default::get_probe().format(&Hint::new(), probe_mss, &FormatOptions::default(), &MetadataOptions::default());
    assert!(direct_probe.is_ok(), "Symphonia direct FLAC probe failed: {:?}", direct_probe.err());
    let info = PlayableTrack {
        track_id: "flac-a".into(), source_id: "src-flac".into(), title: "FLAC tone".into(),
        artists: vec!["Sonora".into()], duration_ms: 186, gain_db: None, gain_peak: None,
        source_label: "test".into(), source_category: sonora_core::ProviderCategory::Local,
        source_subtype: sonora_core::ProviderSubtype::Local, codec: Some("flac".into()),
        sample_rate: Some(44100), bit_depth: Some(16), bitrate: None, channels: Some(2),
    };
    let engine = AudioEngine::new_virtual(44100, 2).unwrap();
    engine.play_queue(vec![EngineTrack::new(info, Box::new(MemoryReader { cursor: Cursor::new(bytes) }))], 0).unwrap();
    let mut pcm = Vec::new();
    for _ in 0..40 {
        std::thread::sleep(Duration::from_millis(5));
        pcm.extend(engine.virtual_sink().unwrap().render_frames(1024));
        if pcm.iter().any(|s| s.abs() > 0.05) { break; }
    }
    let state = engine.get_state();
    let peak = pcm.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    assert!(peak > 0.15, "FLAC decoded output should reach sink, peak={peak}, status={:?}, error={:?}, events={:?}", state.status, state.error, engine.drain_events());
    assert_eq!(state.track_id.as_deref(), Some("flac-a"));
    assert_eq!(state.chain.active_codec.as_deref(), Some("flac"));
    assert_eq!(state.chain.active_sample_rate, Some(44100));
}

#[test]
fn midstream_reader_failure_parks_error_with_position_for_failover() {
    let bytes = wav(16000, 32_000, 440.0);
    let mut bad = track("flaky", Vec::new(), 32_000);
    bad.reader = Box::new(FlakyReader { data: bytes, pos: 0, fail_after: 4096 });
    let engine = AudioEngine::new_virtual(16000, 2).unwrap();
    engine.play_queue(vec![bad], 0).unwrap();
    let sink = engine.virtual_sink().unwrap();
    let mut state = engine.get_state();
    for _ in 0..80 {
        std::thread::sleep(Duration::from_millis(3));
        let _ = sink.render_frames(256);
        state = engine.get_state();
        if state.status == PlaybackStatus::Error { break; }
    }
    assert_eq!(state.status, PlaybackStatus::Error, "mid-stream I/O reset must surface as Error");
    assert_eq!(state.track_id.as_deref(), Some("flaky"));
    assert_eq!(state.source_id.as_deref(), Some("src-flaky"));
    assert!(state.error.as_deref().unwrap_or_default().contains("stream error"), "error was {:?}", state.error);
    assert!(state.position_ms >= 0);
}

#[test]
fn opus_codec_decodes_real_ogg_opus_stream_via_pure_rust_backend() {
    let bytes = opus_ogg(48_000, 48_000, 440.0); // one second, 50 packets
    assert!(bytes.starts_with(b"OggS"));
    assert!(bytes.windows(8).any(|w| w == b"OpusHead"), "fixture must contain Opus identification header");
    assert!(bytes.windows(8).any(|w| w == b"OpusTags"));
    let info = PlayableTrack {
        track_id: "opus-a".into(), source_id: "src-opus".into(), title: "Opus tone".into(),
        artists: vec!["Sonora".into()], duration_ms: 1000, gain_db: None, gain_peak: None,
        source_label: "test".into(), source_category: sonora_core::ProviderCategory::Local,
        source_subtype: sonora_core::ProviderSubtype::Local, codec: Some("opus".into()),
        sample_rate: Some(48000), bit_depth: None, bitrate: Some(128000), channels: Some(2),
    };
    let engine = AudioEngine::new_virtual(48_000, 2).unwrap();
    engine.play_queue(vec![EngineTrack::new(info, Box::new(MemoryReader { cursor: Cursor::new(bytes) }))], 0).unwrap();
    let mut pcm = Vec::new();
    for _ in 0..60 {
        std::thread::sleep(Duration::from_millis(5));
        pcm.extend(engine.virtual_sink().unwrap().render_frames(2048));
        if pcm.iter().any(|s| s.abs() > 0.12) { break; }
    }
    let peak = pcm.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    let state = engine.get_state();
    assert!(peak > 0.15, "Opus decoded PCM should reach sink, peak={peak}, status={:?}, error={:?}", state.status, state.error);
    assert!(pcm.iter().all(|v| v.is_finite()));
    assert_eq!(state.track_id.as_deref(), Some("opus-a"));
    assert_eq!(state.chain.active_codec.as_deref(), Some("opus"));
    assert_eq!(state.chain.active_sample_rate, Some(48000));
}

#[test]
fn vorbis_codec_decodes_public_domain_48khz_stereo_ogg() {
    let bytes = include_bytes!("../testdata/vorbis-public-domain.ogg").to_vec();
    assert!(bytes.starts_with(b"OggS"));
    assert!(bytes.windows(7).any(|w| w == b"\x01vorbis"), "asset must be an Ogg Vorbis stream");
    let info = PlayableTrack {
        track_id: "vorbis-a".into(), source_id: "src-vorbis".into(), title: "Vorbis public-domain fixture".into(),
        artists: vec!["Public Domain".into()], duration_ms: 0, gain_db: None, gain_peak: None,
        source_label: "testdata".into(), source_category: sonora_core::ProviderCategory::Local,
        source_subtype: sonora_core::ProviderSubtype::Local, codec: Some("vorbis".into()),
        sample_rate: Some(48000), bit_depth: None, bitrate: None, channels: Some(2),
    };
    let engine = AudioEngine::new_virtual(48_000, 2).unwrap();
    engine.play_queue(vec![EngineTrack::new(info, Box::new(MemoryReader { cursor: Cursor::new(bytes) }))], 0).unwrap();
    let sink = engine.virtual_sink().unwrap();
    let mut peak = 0.0f32;
    let mut finite = true;
    for _ in 0..120 {
        std::thread::sleep(Duration::from_millis(2));
        let pcm = sink.render_frames(2048);
        for v in pcm { finite &= v.is_finite(); peak = peak.max(v.abs()); }
        if peak > 0.15 { break; }
    }
    let state = engine.get_state();
    assert!(finite, "Vorbis decode output must be finite");
    assert!(peak > 0.15, "real Ogg Vorbis PCM should reach sink, peak={peak}, status={:?}, error={:?}", state.status, state.error);
    assert_eq!(state.track_id.as_deref(), Some("vorbis-a"));
    assert_eq!(state.chain.active_codec.as_deref(), Some("vorbis"));
    assert_eq!(state.chain.active_sample_rate, Some(48000));
}

fn decode_encoded_tone_to_sink(codec: &str, bytes: Vec<u8>, rate: u32, duration_ms: i64, bit_depth: Option<u32>) -> (f32, PlaybackState) {
    let info = PlayableTrack {
        track_id: format!("{codec}-synthetic"), source_id: format!("src-{codec}"), title: format!("{codec} tone"),
        artists: vec!["Sonora".into()], duration_ms, gain_db: None, gain_peak: None,
        source_label: "test".into(), source_category: sonora_core::ProviderCategory::Local,
        source_subtype: sonora_core::ProviderSubtype::Local, codec: Some(codec.into()),
        sample_rate: Some(rate), bit_depth, bitrate: None, channels: Some(2),
    };
    let engine = AudioEngine::new_virtual(rate, 2).unwrap();
    engine.play_queue(vec![EngineTrack::new(info, Box::new(MemoryReader { cursor: Cursor::new(bytes) }))], 0).unwrap();
    let sink = engine.virtual_sink().unwrap();
    let mut peak = 0.0f32;
    for _ in 0..160 {
        std::thread::sleep(Duration::from_millis(2));
        for v in sink.render_frames(2048) {
            assert!(v.is_finite(), "{codec} decoder emitted non-finite sample");
            peak = peak.max(v.abs());
        }
        if peak > 0.15 { break; }
    }
    let state = engine.get_state();
    assert!(peak > 0.15, "{codec} decoded PCM should reach sink, peak={peak}, status={:?}, error={:?}", state.status, state.error);
    assert_eq!(state.chain.active_codec.as_deref(), Some(codec));
    assert_eq!(state.chain.active_sample_rate, Some(rate));
    (peak, state)
}

#[test]
fn aac_lc_codec_decodes_real_adts_stream_to_virtual_sink() {
    let bytes = aac_adts(44_100, 44_100, 523.25);
    assert!(bytes.len() > 5000, "AAC fixture unexpectedly small: {}", bytes.len());
    assert_eq!(&bytes[..2], &[0xff, 0xf1], "ADTS sync word / MPEG-4 layer should be present");
    let (_peak, _state) = decode_encoded_tone_to_sink("aac", bytes, 44_100, 1000, None);
}

#[test]
fn mp3_codec_decodes_real_mpeg1_layer3_stream_to_virtual_sink() {
    let bytes = mp3(44_100, 44_100, 659.25);
    assert!(bytes.len() > 5000, "MP3 fixture unexpectedly small: {}", bytes.len());
    let has_frame_sync = bytes.windows(2).any(|w| w[0] == 0xff && (w[1] & 0xe0) == 0xe0);
    assert!(has_frame_sync, "MP3 fixture should contain MPEG frame sync");
    let (_peak, _state) = decode_encoded_tone_to_sink("mp3", bytes, 44_100, 1000, None);
}

#[test]
fn alac_codec_decodes_real_m4a_lossless_stream_to_virtual_sink() {
    // 10 full 4096-frame ALAC packets at 44.1 kHz.
    let bytes = alac_m4a(44_100, 40_960, 587.33);
    assert_eq!(&bytes[4..8], b"ftyp");
    assert!(bytes.windows(4).any(|w| w == b"alac"));
    assert!(bytes.windows(4).any(|w| w == b"mdat"));
    let (_peak, _state) = decode_encoded_tone_to_sink("alac", bytes, 44_100, 929, Some(16));
}

#[test]
fn gapless_queue_keeps_pcm_continuous_across_track_boundary() {
    let engine = AudioEngine::new_virtual(16000, 2).unwrap();
    let a = track("a", wav(16000, 16000, 440.0), 16000);
    let b = track("b", wav(16000, 8000, 880.0), 8000);
    engine.play_queue(vec![a, b], 0).unwrap();
    let sink = engine.virtual_sink().unwrap();
    let mut pcm = Vec::new();
    for _ in 0..100 {
        std::thread::sleep(Duration::from_millis(4));
        pcm.extend(sink.render_frames(512));
        if pcm.len() >= 40_000 { break; }
    }
    // A 1s track at 16 kHz yields 16k stereo frames before the second track.
    let boundary = 16_000 * 2;
    assert!(pcm.len() > boundary + 2048, "second gapless track should render in the same stream");
    let around = &pcm[boundary - 160..boundary + 160];
    assert!(around.iter().any(|s| s.abs() > 0.02), "no silence gap at the boundary");
    let events = engine.drain_events();
    assert!(events.iter().any(|e| matches!(e, EngineEvent::TrackStarted { track_id } if track_id == "b")));
    let _ = engine.drain_events();
    // Rendering has reached the second track. The working engine still accepts
    // pause/resume and reports the active logical queue index.
    engine.pause().unwrap();
    assert_eq!(engine.get_state().status, PlaybackStatus::Paused);
    engine.resume().unwrap();
}

#[test]
fn seek_into_buffered_stream_moves_to_requested_position() {
    let engine = AudioEngine::new_virtual(16000, 2).unwrap();
    engine.play_queue(vec![track("seek", wav(16000, 32_000, 440.0), 32_000)], 0).unwrap();
    std::thread::sleep(Duration::from_millis(80));
    let sink = engine.virtual_sink().unwrap();
    let _ = sink.render_frames(800);
    let landed = engine.seek_ms(1000).unwrap();
    assert_eq!(landed, 1000);
    std::thread::sleep(Duration::from_millis(80));
    let rendered = sink.render_frames(1024);
    assert!(rendered.iter().any(|s| s.abs() > 0.05), "decoder must deliver audio after seek");
    let pos = engine.get_state().position_ms;
    assert!((1000..1200).contains(&pos), "position after seek was {pos}");
}

#[test]
fn replaygain_attenuates_and_peak_caps_positive_gain() {
    let rate = 16000u32;
    let frames = 4000usize;
    let original = wav(rate, frames, 440.0);
    let mut quiet_track = track("rg", original.clone(), frames);
    quiet_track.info.gain_db = Some(-6.0206);
    let engine = AudioEngine::new_virtual(rate, 2).unwrap();
    engine.set_volume(1.0);
    engine.set_replay_gain(true);
    engine.play_queue(vec![quiet_track], 0).unwrap();
    std::thread::sleep(Duration::from_millis(40));
    let sink = engine.virtual_sink().unwrap();
    let gained = sink.render_frames(800);
    let gained_peak = gained.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    engine.stop();
    let mut loud_track = track("rg2", original, frames);
    loud_track.info.gain_db = Some(6.0206);
    loud_track.info.gain_peak = Some(1.0);
    let engine2 = AudioEngine::new_virtual(rate, 2).unwrap();
    engine2.set_volume(1.0);
    engine2.set_replay_gain(true);
    engine2.play_queue(vec![loud_track], 0).unwrap();
    std::thread::sleep(Duration::from_millis(40));
    let raw = engine2.virtual_sink().unwrap().render_frames(800);
    let raw_peak = raw.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    // -6 dB must be measurably quieter; +6 dB with peak 1.0 must be capped to unity.
    assert!(gained_peak > 0.1 && gained_peak < raw_peak * 0.7, "gained={gained_peak}, raw={raw_peak}");
    assert!(raw_peak <= 0.62, "peak-limited output should stay bounded: {raw_peak}");
    let chain = engine2.get_state().chain;
    assert!(chain.replay_gain_enabled);
    assert!(chain.replay_gain_applied_db.unwrap_or(99.0) <= 0.01);
}

#[test]
fn catmull_rom_resampler_preserves_continuity_and_length() {
    let mut rs = StereoResampler::new(44_100, 2, 48_000, 2);
    let in_frames = 4410usize;
    for i in 0..in_frames {
        let phase = 2.0 * std::f32::consts::PI * 440.0 * (i as f32 / 44_100.0);
        let s = phase.sin() * 0.6;
        rs.push_frame(&[s, -s]);
    }
    rs.flush();
    let out_frames = rs.pending.len() / 2;
    assert!((4790..=4815).contains(&out_frames), "expected ~4800 output frames, got {out_frames}");
    let out: Vec<f32> = rs.pending.into_iter().collect();
    let mut max_step = 0.0f32;
    for w in out.chunks_exact(2).collect::<Vec<_>>().windows(2) {
        assert!(w[0][0].is_finite() && w[1][0].is_finite());
        max_step = max_step.max((w[1][0] - w[0][0]).abs());
    }
    // 440 Hz sine at 48 kHz changes by at most ~0.035 per sample; Catmull-Rom stays smooth.
    assert!(max_step < 0.08, "unexpected discontinuity in resampled sine: {max_step}");
}

#[test]
fn gapless_advance_resets_position_for_second_track() {
    let rate = 16000u32;
    let frames = 4000usize; // 250 ms each
    let engine = AudioEngine::new_virtual(rate, 2).unwrap();
    engine.play_queue(vec![
        track("g1", wav(rate, frames, 440.0), frames),
        track("g2", wav(rate, frames, 660.0), frames),
    ], 0).unwrap();
    let sink = engine.virtual_sink().unwrap();
    std::thread::sleep(Duration::from_millis(60));
    // Consume all of Track 1 plus a small slice of Track 2.
    let _ = sink.render_frames(frames + 320);
    std::thread::sleep(Duration::from_millis(40));
    let st = engine.get_state();
    assert_eq!(st.track_id.as_deref(), Some("g2"));
    assert!(st.position_ms < 120, "second track position should reset near 0, got {} ms", st.position_ms);
}

#[test]
fn volume_and_resume_ramp_smoothly() {
    let rate = 16000u32;
    let frames = 4000usize;
    let engine = AudioEngine::new_virtual(rate, 2).unwrap();
    engine.set_volume(1.0);
    engine.play_queue(vec![track("ramp", wav(rate, frames, 440.0), frames)], 0).unwrap();
    std::thread::sleep(Duration::from_millis(40));
    let sink = engine.virtual_sink().unwrap();
    let _ = sink.render_frames(100);

    // Pause resets smoothed gain to 0 so resume ramps up smoothly rather than jumping.
    engine.pause().unwrap();
    let silent = sink.render_frames(64);
    assert!(silent.iter().all(|v| *v == 0.0), "paused output must be silent");

    engine.resume().unwrap();
    let resumed = sink.render_frames(200); // ~12.5 ms at 16 kHz stereo (5 ms ramp = 160 samples)
    let early_peak = resumed[..16].iter().fold(0.0f32, |m, v| m.max(v.abs()));
    let late_peak = resumed[200..].iter().fold(0.0f32, |m, v| m.max(v.abs()));
    assert!(early_peak < late_peak * 0.4, "resume should ramp up gently: early={early_peak}, late={late_peak}");
    assert!(late_peak > 0.25, "resume should reach full level after ramp: late={late_peak}");

    // Muting mid-stream ramps down smoothly instead of cutting abruptly.
    engine.set_muted(true);
    let muting = sink.render_frames(200);
    let start_peak = muting[..32].iter().fold(0.0f32, |m, v| m.max(v.abs()));
    let end_peak = muting[muting.len() - 32..].iter().fold(0.0f32, |m, v| m.max(v.abs()));
    assert!(start_peak > 0.1, "mute ramp should start near previous amplitude: start={start_peak}");
    assert!(end_peak < 1e-4, "mute ramp should settle at silence: end={end_peak}");
}

#[test]
fn seek_discard_frames_trims_keyframe_delta_and_only_preskips_at_zero() {
    use symphonia::core::formats::SeekedTo;
    use symphonia::core::units::TimeBase;

    let seeked_zero = SeekedTo {
        track_id: 1,
        required_ts: 0,
        actual_ts: 0,
    };
    assert_eq!(
        worker::compute_seek_discard_frames(0, 312, &seeked_zero, Some(TimeBase::new(1, 48_000)), 48_000),
        312
    );

    let seeked_opus = SeekedTo {
        track_id: 1,
        required_ts: 50_000,
        actual_ts: 48_500,
    };
    assert_eq!(
        worker::compute_seek_discard_frames(1000, 312, &seeked_opus, Some(TimeBase::new(1, 48_000)), 48_000),
        1_500
    );

    let seeked_ms = SeekedTo {
        track_id: 1,
        required_ts: 1_100,
        actual_ts: 1_000,
    };
    assert_eq!(
        worker::compute_seek_discard_frames(1_100, 0, &seeked_ms, Some(TimeBase::new(1, 1_000)), 44_100),
        4_410
    );

    let seeked_huge = SeekedTo {
        track_id: 1,
        required_ts: 10_000_000,
        actual_ts: 0,
    };
    assert_eq!(
        worker::compute_seek_discard_frames(5_000, 0, &seeked_huge, Some(TimeBase::new(1, 48_000)), 48_000),
        48_000 * 15
    );
}

#[test]
fn opus_playback_uses_48khz_decoder_rate_even_if_metadata_says_44100() {
    let bytes = opus_ogg(48_000, 48_000, 440.0);
    let info = PlayableTrack {
        track_id: "opus-44k".into(),
        source_id: "src-opus-44k".into(),
        title: "Opus 44.1k meta".into(),
        artists: vec!["Linxi".into()],
        duration_ms: 1000,
        gain_db: None,
        gain_peak: None,
        source_label: "test".into(),
        source_category: sonora_core::ProviderCategory::Local,
        source_subtype: sonora_core::ProviderSubtype::Local,
        codec: Some("opus".into()),
        sample_rate: Some(44_100),
        bit_depth: None,
        bitrate: Some(128),
        channels: Some(2),
    };
    let engine = AudioEngine::new_virtual(48_000, 2).unwrap();
    engine.set_volume(1.0);
    engine
        .play_queue(
            vec![EngineTrack::new(info, Box::new(MemoryReader { cursor: Cursor::new(bytes) }))],
            0,
        )
        .unwrap();
    let sink = engine.virtual_sink().unwrap();
    let mut rendered = Vec::with_capacity(48_000 * 2);
    for _ in 0..48 {
        let mut chunk = sink.render_frames(1_000);
        if chunk.iter().all(|s| s.abs() < 1e-4) {
            std::thread::sleep(Duration::from_millis(10));
            chunk = sink.render_frames(1_000);
        }
        rendered.extend(chunk);
    }
    // At 48 kHz (NOT resampled from 44.1 kHz -> 48 kHz which would speed up by 8.8%),
    // the final 2000 frames (~940-980 ms) should still carry live sine energy.
    let tail = &rendered[rendered.len().saturating_sub(4_000)..];
    let tail_peak = tail.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    assert!(
        tail_peak > 0.05,
        "expected live Opus audio near 1.0s at 48 kHz without speedup truncation, got tail_peak={tail_peak}"
    );
    let pos_ms = engine.get_state().position_ms;
    assert!(
        (900..=1_050).contains(&pos_ms),
        "expected ~1000 ms elapsed after rendering 48k frames, got {pos_ms} ms"
    );
}

#[test]
fn seek_ms_immediately_reports_target_position_before_worker_completes() {
    let engine = AudioEngine::new_virtual(16_000, 2).unwrap();
    engine
        .play_queue(vec![track("seek-imm", wav(16_000, 48_000, 440.0), 48_000)], 0)
        .unwrap();
    let sink = engine.virtual_sink().unwrap();
    for _ in 0..40 {
        let _ = sink.render_frames(256);
        if engine.get_state().status == PlaybackStatus::Playing {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(engine.get_state().status, PlaybackStatus::Playing);
    engine.seek_ms(1_500).unwrap();
    let immediate = engine.get_state();
    assert!(
        immediate.position_ms >= 1_450,
        "expected immediate position_ms near 1500 after seek_ms, got {}",
        immediate.position_ms
    );
}
