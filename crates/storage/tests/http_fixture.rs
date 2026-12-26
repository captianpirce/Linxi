//! Offline end-to-end tests against a real blocking HTTP client and an
//! in-process loopback fixture server. No external network is used.

use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use sonora_core::{
    AudioSourceReader, OnlineState, ProviderCategory, ProviderConfig, ProviderSubtype,
};
use sonora_storage::{
    descriptor, descriptors, list_entries, open_reader, test_connection, CredentialVault,
    HttpTransport, LinkResolver, RangeOptions, RangeReader, RefreshReason, ReqwestTransport,
    ResolvedLink, StorageError, WebDavClient, WebDavOptions, WebDavPrecondition,
};
use std::collections::BTreeMap;
use std::io::{Read, Seek, SeekFrom, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;
use tempfile::tempdir;
use url::Url;

#[derive(Debug, Clone)]
struct FixtureRequest {
    method: String,
    target: String,
    headers: BTreeMap<String, String>,
    body: Vec<u8>,
}

impl FixtureRequest {
    fn path(&self) -> &str {
        self.target.split('?').next().unwrap_or(&self.target)
    }

    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .get(&name.to_ascii_lowercase())
            .map(String::as_str)
    }
}

struct FixtureResponse {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
    omit_content_length: bool,
}

impl FixtureResponse {
    fn empty(status: u16) -> Self {
        Self {
            status,
            headers: Vec::new(),
            body: Vec::new(),
            omit_content_length: false,
        }
    }

    fn bytes(status: u16, body: impl Into<Vec<u8>>) -> Self {
        Self {
            status,
            headers: Vec::new(),
            body: body.into(),
            omit_content_length: false,
        }
    }

    fn json(value: serde_json::Value) -> Self {
        Self {
            status: 200,
            headers: vec![("Content-Type".into(), "application/json".into())],
            body: serde_json::to_vec(&value).unwrap(),
            omit_content_length: false,
        }
    }

    fn with_header(mut self, name: &str, value: impl Into<String>) -> Self {
        self.headers.push((name.into(), value.into()));
        self
    }

    fn without_content_length(mut self) -> Self {
        self.omit_content_length = true;
        self
    }
}

type Handler = Arc<dyn Fn(&FixtureRequest) -> FixtureResponse + Send + Sync>;

struct FixtureServer {
    base: String,
    stop: Arc<AtomicBool>,
    join: Option<thread::JoinHandle<()>>,
}

impl FixtureServer {
    fn start<F>(handler: F) -> Self
    where
        F: Fn(&FixtureRequest) -> FixtureResponse + Send + Sync + 'static,
    {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let address = listener.local_addr().unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_thread = stop.clone();
        let handler: Handler = Arc::new(handler);
        let join = thread::spawn(move || {
            while !stop_thread.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let handler = handler.clone();
                        thread::spawn(move || handle_connection(stream, handler));
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(2));
                    }
                    Err(_) => break,
                }
            }
        });
        Self {
            base: format!("http://{address}"),
            stop,
            join: Some(join),
        }
    }
}

impl Drop for FixtureServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        // Wake the non-blocking accept loop so it observes the flag promptly.
        if let Some(address) = self.base.strip_prefix("http://") {
            let _ = TcpStream::connect(address);
        }
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

fn handle_connection(mut stream: TcpStream, handler: Handler) {
    // On Windows an accepted socket can inherit the listener's nonblocking
    // mode. Force blocking reads so request bytes may arrive after accept.
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let Some(request) = read_request(&mut stream) else {
        return;
    };
    let response = handler(&request);
    let reason = match response.status {
        200 => "OK",
        201 => "Created",
        204 => "No Content",
        206 => "Partial Content",
        207 => "Multi-Status",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        412 => "Precondition Failed",
        416 => "Range Not Satisfiable",
        _ => "Fixture",
    };
    let mut headers = response.headers.clone();
    if !response.omit_content_length
        && !headers
            .iter()
            .any(|(key, _)| key.eq_ignore_ascii_case("content-length"))
    {
        headers.push(("Content-Length".into(), response.body.len().to_string()));
    }
    headers.push(("Connection".into(), "close".into()));
    let mut head = format!("HTTP/1.1 {} {}\r\n", response.status, reason);
    for (name, value) in &headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head.push_str("\r\n");
    let _ = stream.write_all(head.as_bytes());
    if request.method != "HEAD" {
        let _ = stream.write_all(&response.body);
    }
    let _ = stream.flush();
}

fn read_request(stream: &mut TcpStream) -> Option<FixtureRequest> {
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 4096];
    let header_end;
    loop {
        let read = stream.read(&mut chunk).ok()?;
        if read == 0 {
            return None;
        }
        buffer.extend_from_slice(&chunk[..read]);
        if let Some(position) = buffer.windows(4).position(|window| window == b"\r\n\r\n") {
            header_end = position + 4;
            break;
        }
        if buffer.len() > 1024 * 1024 {
            return None;
        }
    }
    let head = String::from_utf8_lossy(&buffer[..header_end]).into_owned();
    let mut lines = head.split("\r\n");
    let request_line = lines.next()?;
    let mut pieces = request_line.split_whitespace();
    let method = pieces.next()?.to_string();
    let target = pieces.next()?.to_string();
    let mut headers = BTreeMap::new();
    for line in lines {
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            headers.insert(name.trim().to_ascii_lowercase(), value.trim().to_string());
        }
    }
    let content_length = headers
        .get("content-length")
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(0);
    while buffer.len() < header_end + content_length {
        let read = stream.read(&mut chunk).ok()?;
        if read == 0 {
            break;
        }
        buffer.extend_from_slice(&chunk[..read]);
    }
    let body = buffer[header_end..(header_end + content_length).min(buffer.len())].to_vec();
    Some(FixtureRequest {
        method,
        target,
        headers,
        body,
    })
}

fn data(length: usize) -> Vec<u8> {
    (0..length)
        .map(|index| ((index * 31 + 7) % 251) as u8)
        .collect()
}

fn parse_range_header(value: &str) -> Option<(usize, usize)> {
    let spans = value.strip_prefix("bytes=")?;
    let (start, end) = spans.split_once('-')?;
    let start: usize = start.parse().ok()?;
    let end: usize = end.parse().ok()?;
    (end >= start).then_some((start, end))
}

fn partial_response(body: &[u8], request: &FixtureRequest, etag: &str) -> FixtureResponse {
    let Some((start, end)) = request.header("range").and_then(parse_range_header) else {
        return FixtureResponse::bytes(400, b"missing Range".to_vec());
    };
    if start >= body.len() {
        return FixtureResponse::empty(416);
    }
    let end = end.min(body.len() - 1);
    FixtureResponse::bytes(206, body[start..=end].to_vec())
        .with_header(
            "Content-Range",
            format!("bytes {start}-{end}/{}", body.len()),
        )
        .with_header("ETag", etag)
        .with_header("Accept-Ranges", "bytes")
}

struct FnResolver<F>(F);

impl<F> LinkResolver for FnResolver<F>
where
    F: Fn(RefreshReason) -> Result<ResolvedLink, StorageError> + Send + Sync,
{
    fn resolve(&self, reason: RefreshReason) -> Result<ResolvedLink, StorageError> {
        (self.0)(reason)
    }
}

fn make_provider(
    subtype: ProviderSubtype,
    settings: &[(&str, serde_json::Value)],
) -> ProviderConfig {
    let mut config = BTreeMap::new();
    for (key, value) in settings {
        config.insert((*key).to_string(), value.clone());
    }
    ProviderConfig {
        id: "fixture-provider".into(),
        category: if subtype == ProviderSubtype::Local {
            ProviderCategory::Local
        } else if matches!(
            subtype,
            ProviderSubtype::Smb | ProviderSubtype::SmbMounted | ProviderSubtype::WebdavNas
        ) {
            ProviderCategory::Nas
        } else {
            ProviderCategory::Cloud
        },
        subtype,
        display_name: "Fixture".into(),
        config,
        enabled: true,
        online_state: OnlineState::Unknown,
        last_check_at: None,
        last_error_code: None,
        priority: 0,
        has_credentials: false,
        committed_scan_gen: 0,
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64
}

fn expect_open_error(
    provider: &ProviderConfig,
    secrets: &BTreeMap<String, String>,
    remote_key: &str,
    remote_path: &str,
    size_hint: Option<u64>,
) -> StorageError {
    match open_reader(provider, secrets, remote_key, remote_path, size_hint) {
        Ok(_) => panic!("open_reader unexpectedly succeeded"),
        Err(error) => error,
    }
}

#[test]
fn range_206_validates_headers_seeks_and_bounds_read_ahead() {
    let body = Arc::new(data(10_000));
    let logs: Arc<Mutex<Vec<FixtureRequest>>> = Arc::new(Mutex::new(Vec::new()));
    let logs_handler = logs.clone();
    let body_handler = body.clone();
    let server = FixtureServer::start(move |request| {
        logs_handler.lock().unwrap().push(request.clone());
        assert_eq!(request.method, "GET");
        assert_eq!(request.header("x-fixture-required"), Some("present"));
        assert_eq!(request.header("user-agent"), Some("SonoraFixture/1.0"));
        assert_eq!(
            request.header("referer"),
            Some("https://fixture.invalid/listen")
        );
        partial_response(&body_handler, request, "\"etag-v1\"")
    });
    let url = Url::parse(&format!("{}/audio.flac", server.base)).unwrap();
    let link = ResolvedLink::new(
        url,
        vec![
            ("X-Fixture-Required".into(), "present".into()),
            ("User-Agent".into(), "SonoraFixture/1.0".into()),
            ("Referer".into(), "https://fixture.invalid/listen".into()),
        ],
    )
    .unwrap();
    let resolver = Arc::new(FnResolver(move |_| Ok(link.clone())));
    let mut reader = RangeReader::open(
        resolver,
        Some(body.len() as u64),
        RangeOptions {
            preferred_chunk_size: 128,
            max_buffer_bytes: 128,
            max_network_retries: 0,
            max_link_refreshes: 0,
        },
    )
    .unwrap();
    assert_eq!(reader.byte_len(), 10_000);
    assert_eq!(reader.version(), Some("\"etag-v1\""));
    let mut head = [0u8; 32];
    reader.read_exact(&mut head).unwrap();
    assert_eq!(&head, &body[..32]);
    reader.seek(SeekFrom::Start(5_000)).unwrap();
    let mut middle = vec![0u8; 100];
    reader.read_exact(&mut middle).unwrap();
    assert_eq!(&middle, &body[5_000..5_100]);
    reader.seek(SeekFrom::Current(-50)).unwrap();
    let mut back = vec![0u8; 50];
    reader.read_exact(&mut back).unwrap();
    assert_eq!(&back, &body[5_050..5_100]);
    reader.seek(SeekFrom::End(-10)).unwrap();
    let mut tail = Vec::new();
    reader.read_to_end(&mut tail).unwrap();
    assert_eq!(&tail, &body[9_990..]);
    assert_eq!(reader.read(&mut [0u8; 4]).unwrap(), 0);
    reader.seek(SeekFrom::Start(20_000)).unwrap();
    assert_eq!(reader.read(&mut [0u8; 4]).unwrap(), 0);
    assert!(reader.seek(SeekFrom::Current(-25_000)).is_err());
    let logs = logs.lock().unwrap();
    assert!(logs.len() >= 3);
    for request in logs.iter() {
        let (start, end) = parse_range_header(request.header("range").unwrap()).unwrap();
        assert!(end - start < 128, "bounded read-ahead window");
    }
}

#[test]
fn servers_ignoring_range_use_bounded_sliding_200_fallback() {
    let body = Arc::new(data(5_000));
    let logs: Arc<Mutex<Vec<FixtureRequest>>> = Arc::new(Mutex::new(Vec::new()));
    let logs_handler = logs.clone();
    let body_handler = body.clone();
    let server = FixtureServer::start(move |request| {
        logs_handler.lock().unwrap().push(request.clone());
        assert!(
            request.header("range").is_some(),
            "reader still asks for a range first"
        );
        FixtureResponse::bytes(200, body_handler.as_ref().clone())
            .with_header("ETag", "\"full-v1\"")
            .with_header("Content-Length", body_handler.len().to_string())
    });
    let link = ResolvedLink::from_url(Url::parse(&format!("{}/whole", server.base)).unwrap());
    let mut reader = RangeReader::from_resolved(
        link,
        Some(5_000),
        RangeOptions {
            preferred_chunk_size: 64,
            max_buffer_bytes: 64,
            max_network_retries: 0,
            max_link_refreshes: 0,
        },
    )
    .unwrap();
    assert_eq!(reader.byte_len(), 5_000);
    let mut head = [0u8; 32];
    reader.read_exact(&mut head).unwrap();
    assert_eq!(&head, &body[..32]);
    reader.seek(SeekFrom::Start(3_000)).unwrap();
    let mut middle = vec![0u8; 100];
    reader.read_exact(&mut middle).unwrap();
    assert_eq!(&middle, &body[3_000..3_100]);
    reader.seek(SeekFrom::Start(4_990)).unwrap();
    let mut tail = Vec::new();
    reader.read_to_end(&mut tail).unwrap();
    assert_eq!(&tail, &body[4_990..]);
    assert!(logs.lock().unwrap().len() >= 3);
}

#[test]
fn expired_link_is_refreshed_before_network_and_403_refreshes_once() {
    let body = Arc::new(data(256));
    let expired_hits = Arc::new(AtomicUsize::new(0));
    let expired_hits_handler = expired_hits.clone();
    let body_handler = body.clone();
    let server = FixtureServer::start(move |request| {
        if request.path() == "/never" {
            expired_hits_handler.fetch_add(1, Ordering::SeqCst);
            return FixtureResponse::empty(401);
        }
        if request.path() == "/old" {
            return FixtureResponse::empty(403);
        }
        partial_response(&body_handler, request, "\"ok\"")
    });

    let expired_reasons = Arc::new(Mutex::new(Vec::new()));
    let reasons = expired_reasons.clone();
    let calls = Arc::new(AtomicUsize::new(0));
    let calls_resolver = calls.clone();
    let never = Url::parse(&format!("{}/never", server.base)).unwrap();
    let fresh = Url::parse(&format!("{}/fresh", server.base)).unwrap();
    let resolver = Arc::new(FnResolver(move |reason| {
        reasons.lock().unwrap().push(reason);
        let index = calls_resolver.fetch_add(1, Ordering::SeqCst);
        let link = ResolvedLink::from_url(if index == 0 {
            never.clone()
        } else {
            fresh.clone()
        });
        Ok(link.with_expiry_unix_ms(if index == 0 {
            Some(now_ms() - 1_000)
        } else {
            None
        }))
    }));
    let mut reader = RangeReader::open(
        resolver,
        Some(256),
        RangeOptions {
            preferred_chunk_size: 32,
            max_buffer_bytes: 32,
            max_network_retries: 0,
            max_link_refreshes: 1,
        },
    )
    .unwrap();
    assert_eq!(
        expired_hits.load(Ordering::SeqCst),
        0,
        "expired link is never requested"
    );
    assert_eq!(
        *expired_reasons.lock().unwrap(),
        vec![RefreshReason::Initial, RefreshReason::Expired]
    );
    let mut head = [0u8; 16];
    reader.read_exact(&mut head).unwrap();
    assert_eq!(&head, &body[..16]);

    let reject_reasons = Arc::new(Mutex::new(Vec::new()));
    let reasons = reject_reasons.clone();
    let calls = Arc::new(AtomicUsize::new(0));
    let calls_resolver = calls.clone();
    let old = Url::parse(&format!("{}/old", server.base)).unwrap();
    let new = Url::parse(&format!("{}/new", server.base)).unwrap();
    let resolver = Arc::new(FnResolver(move |reason| {
        reasons.lock().unwrap().push(reason);
        let index = calls_resolver.fetch_add(1, Ordering::SeqCst);
        Ok(ResolvedLink::from_url(if index == 0 {
            old.clone()
        } else {
            new.clone()
        }))
    }));
    let mut reader = RangeReader::open(
        resolver,
        Some(256),
        RangeOptions {
            preferred_chunk_size: 32,
            max_buffer_bytes: 32,
            max_network_retries: 0,
            max_link_refreshes: 1,
        },
    )
    .unwrap();
    let mut head = [0u8; 16];
    reader.read_exact(&mut head).unwrap();
    assert_eq!(&head, &body[..16]);
    assert_eq!(
        *reject_reasons.lock().unwrap(),
        vec![RefreshReason::Initial, RefreshReason::Rejected]
    );
}

#[test]
fn rejected_link_without_resolver_is_typed_auth_required() {
    let server = FixtureServer::start(|_| FixtureResponse::empty(401));
    let link = ResolvedLink::from_url(Url::parse(&format!("{}/protected", server.base)).unwrap());
    let error = RangeReader::from_resolved(link, Some(10), RangeOptions::default()).unwrap_err();
    assert!(error.auth_required());
    assert_eq!(error.code(), "remote_link_rejected");
}

#[test]
fn invalid_206_and_length_mismatches_fail_closed() {
    // Missing Content-Range on a 206.
    let server = FixtureServer::start(|_| FixtureResponse::bytes(206, vec![1u8; 64]));
    let link = ResolvedLink::from_url(Url::parse(&format!("{}/bad", server.base)).unwrap());
    let error = RangeReader::from_resolved(link, None, RangeOptions::default()).unwrap_err();
    assert_eq!(error.code(), "missing_content_range");
    drop(server);

    // Wrong start in Content-Range.
    let server = FixtureServer::start(|_| {
        FixtureResponse::bytes(206, vec![1u8; 64])
            .with_header("Content-Range", "bytes 5-68/100")
            .with_header("ETag", "\"x\"")
    });
    let link = ResolvedLink::from_url(Url::parse(&format!("{}/bad", server.base)).unwrap());
    let error = RangeReader::from_resolved(link, None, RangeOptions::default()).unwrap_err();
    assert_eq!(error.code(), "content_range_mismatch");
    drop(server);

    // Server total differs from scanner size hint.
    let body = Arc::new(data(100));
    let body_handler = body.clone();
    let server =
        FixtureServer::start(move |request| partial_response(&body_handler, request, "\"x\""));
    let link = ResolvedLink::from_url(Url::parse(&format!("{}/audio", server.base)).unwrap());
    let error = RangeReader::from_resolved(link, Some(99), RangeOptions::default()).unwrap_err();
    assert_eq!(error.code(), "resource_size_mismatch");
    drop(server);

    // Server total changes mid-stream.
    let body = Arc::new(data(100));
    let calls = Arc::new(AtomicUsize::new(0));
    let server = FixtureServer::start(move |request| {
        let call = calls.fetch_add(1, Ordering::SeqCst);
        let total = if call == 0 { 100 } else { 200 };
        let (start, end) = parse_range_header(request.header("range").unwrap()).unwrap();
        FixtureResponse::bytes(206, body[start..=end.min(99)].to_vec())
            .with_header("Content-Range", format!("bytes {start}-{end}/{total}"))
            .with_header("ETag", "\"x\"")
    });
    let link = ResolvedLink::from_url(Url::parse(&format!("{}/changing", server.base)).unwrap());
    let mut reader = RangeReader::from_resolved(
        link,
        Some(100),
        RangeOptions {
            preferred_chunk_size: 20,
            max_buffer_bytes: 20,
            max_network_retries: 0,
            max_link_refreshes: 0,
        },
    )
    .unwrap();
    let mut first = [0u8; 20];
    reader.read_exact(&mut first).unwrap();
    reader.seek(SeekFrom::Start(50)).unwrap();
    let error = reader.read_exact(&mut first).unwrap_err();
    let inner = error
        .into_inner()
        .expect("storage error is preserved as io source");
    let storage = inner
        .downcast_ref::<StorageError>()
        .expect("typed storage error");
    assert_eq!(storage.code(), "resource_length_changed");
    drop(server);

    // Server ignores Range and has no length information.
    let server = FixtureServer::start(|_| {
        FixtureResponse::bytes(200, vec![1u8; 10]).without_content_length()
    });
    let link = ResolvedLink::from_url(Url::parse(&format!("{}/unknown", server.base)).unwrap());
    let error = RangeReader::from_resolved(link, None, RangeOptions::default()).unwrap_err();
    assert_eq!(error.code(), "length_missing_for_200");
}

#[test]
fn zero_length_resource_via_416_is_supported() {
    let server = FixtureServer::start(|_| {
        FixtureResponse::empty(416).with_header("Content-Range", "bytes */0")
    });
    let link = ResolvedLink::from_url(Url::parse(&format!("{}/empty", server.base)).unwrap());
    let mut reader = RangeReader::from_resolved(link, Some(0), RangeOptions::default()).unwrap();
    assert_eq!(reader.byte_len(), 0);
    assert_eq!(reader.read(&mut [0u8; 8]).unwrap(), 0);
    assert_eq!(reader.seek(SeekFrom::End(0)).unwrap(), 0);
}

#[test]
fn webdav_propfind_head_get_put_etag_auth_and_range_playback() {
    const XML: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<d:multistatus xmlns:d="DAV:">
  <d:response><d:href>/dav/library/</d:href><d:propstat><d:prop><d:resourcetype><d:collection/></d:resourcetype></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>
  <d:response><d:href>/dav/library/Music/</d:href><d:propstat><d:prop><d:resourcetype><d:collection/></d:resourcetype><d:getlastmodified>Wed, 21 Oct 2015 07:28:00 GMT</d:getlastmodified></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>
  <d:response><d:href>/dav/library/Music/a%20b.flac</d:href><d:propstat><d:prop><d:resourcetype/><d:getcontentlength>1000</d:getcontentlength><d:getetag>"etag-1"</d:getetag><d:getcontenttype>audio/flac</d:getcontenttype><d:getlastmodified>Wed, 21 Oct 2015 07:28:00 GMT</d:getlastmodified></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>
  <d:response><d:href>https://outside.invalid/dav/library/escape.flac</d:href><d:propstat><d:prop><d:resourcetype/><d:getcontentlength>9</d:getcontentlength></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>
</d:multistatus>"#;
    let media = Arc::new(data(1_000));
    let requests: Arc<Mutex<Vec<FixtureRequest>>> = Arc::new(Mutex::new(Vec::new()));
    let media_handler = media.clone();
    let requests_handler = requests.clone();
    let expected_auth = format!("Basic {}", STANDARD.encode("alice:s3cret"));
    let expected_auth_handler = expected_auth.clone();
    let server = FixtureServer::start(move |request| {
        requests_handler.lock().unwrap().push(request.clone());
        if request.header("authorization") != Some(expected_auth_handler.as_str()) {
            return FixtureResponse::empty(401);
        }
        let path = request.path();
        match (request.method.as_str(), path) {
            ("PROPFIND", "/dav/library") | ("PROPFIND", "/dav/library/") => {
                assert_eq!(request.header("depth"), Some("1"));
                FixtureResponse::bytes(207, XML.as_bytes().to_vec())
                    .with_header("Content-Type", "application/xml; charset=utf-8")
            }
            ("HEAD", "/dav/library/Music/a%20b.flac") => FixtureResponse::empty(200)
                .with_header("Content-Length", "1000")
                .with_header("ETag", "\"etag-1\"")
                .with_header("Content-Type", "audio/flac")
                .with_header("Last-Modified", "Wed, 21 Oct 2015 07:28:00 GMT"),
            ("GET", "/dav/library/Music/a%20b.flac") => {
                if request.header("range").is_some() {
                    partial_response(&media_handler, request, "\"media-v1\"")
                } else {
                    FixtureResponse::bytes(200, media_handler.as_ref().clone())
                        .with_header("ETag", "\"etag-1\"")
                        .with_header("Content-Length", media_handler.len().to_string())
                }
            }
            ("PUT", "/dav/library/sync/state.json") => {
                if request.header("if-match") == Some("\"etag-1\"")
                    && request.header("content-type") == Some("application/json")
                    && request.body == b"new state"
                {
                    FixtureResponse::empty(204).with_header("ETag", "\"etag-2\"")
                } else {
                    FixtureResponse::empty(412)
                }
            }
            _ => FixtureResponse::empty(404),
        }
    });

    let transport = ReqwestTransport::new().unwrap();
    let options = WebDavOptions {
        base_url: format!("{}/dav", server.base),
        root_path: "/library".into(),
        username: Some("alice".into()),
    };
    let secrets = BTreeMap::from([("password".to_string(), "s3cret".to_string())]);
    let client = WebDavClient::new(transport.clone(), &options, &secrets).unwrap();

    let entries = client.list("").unwrap();
    assert_eq!(
        entries.len(),
        2,
        "self and href outside configured root are excluded"
    );
    assert!(entries[0].is_dir);
    assert_eq!(entries[0].remote_key, "Music");
    assert_eq!(entries[0].modified_ms, Some(1_445_412_480_000));
    assert!(!entries[1].is_dir);
    assert_eq!(entries[1].remote_key, "Music/a b.flac");
    assert_eq!(entries[1].remote_path, "/Music/a b.flac");
    assert_eq!(entries[1].size, Some(1_000));
    assert_eq!(entries[1].etag.as_deref(), Some("\"etag-1\""));
    assert_eq!(entries[1].content_type.as_deref(), Some("audio/flac"));

    let head = client.head("Music/a b.flac").unwrap();
    assert_eq!(head.content_length, Some(1_000));
    assert_eq!(head.etag.as_deref(), Some("\"etag-1\""));
    assert_eq!(head.content_type.as_deref(), Some("audio/flac"));
    assert_eq!(
        head.last_modified.as_deref(),
        Some("Wed, 21 Oct 2015 07:28:00 GMT")
    );
    assert_eq!(
        client.get("Music/a b.flac").unwrap(),
        media.as_ref().clone()
    );
    let etag = client
        .put(
            "sync/state.json",
            b"new state",
            "application/json",
            WebDavPrecondition::IfMatch("\"etag-1\""),
        )
        .unwrap();
    assert_eq!(etag.as_deref(), Some("\"etag-2\""));
    let error = client
        .put(
            "sync/state.json",
            b"stale",
            "application/json",
            WebDavPrecondition::IfMatch("\"stale\""),
        )
        .unwrap_err();
    assert_eq!(error.code(), "webdav_precondition_failed");

    // Top-level dispatch: listing, health and playback through RangeReader.
    let provider = make_provider(
        ProviderSubtype::WebdavNas,
        &[
            (
                "base_url",
                serde_json::json!(format!("{}/dav", server.base)),
            ),
            ("root_path", serde_json::json!("/library")),
            ("username", serde_json::json!("alice")),
        ],
    );
    let received = list_entries(&provider, &secrets, "").unwrap();
    assert_eq!(received.len(), 2);
    let report = test_connection(&provider, &secrets).unwrap();
    assert!(report.online);
    assert_eq!(report.subtype, ProviderSubtype::WebdavNas);
    let mut reader = open_reader(
        &provider,
        &secrets,
        "Music/a b.flac",
        "/Music/a b.flac",
        Some(1_000),
    )
    .unwrap();
    assert_eq!(reader.byte_len(), 1_000);
    let mut head = [0u8; 40];
    reader.read_exact(&mut head).unwrap();
    assert_eq!(&head, &media[..40]);
    reader.seek(SeekFrom::Start(900)).unwrap();
    let mut tail = vec![0u8; 60];
    reader.read_exact(&mut tail).unwrap();
    assert_eq!(&tail, &media[900..960]);
    let logs = requests.lock().unwrap();
    assert!(logs.iter().any(|request| request.method == "PUT"));
    assert!(logs
        .iter()
        .filter(|request| request.path().starts_with("/dav/library/Music/"))
        .all(|request| request.header("authorization") == Some(expected_auth.as_str())));
    drop(logs);

    // Wrong credentials are typed; RangeReader retries the rejected link once.
    let wrong = BTreeMap::from([("password".to_string(), "wrong".to_string())]);
    let error = list_entries(&provider, &wrong, "").unwrap_err();
    assert_eq!(error.code(), "webdav_unauthorized");
    let error = expect_open_error(
        &provider,
        &wrong,
        "Music/a b.flac",
        "/Music/a b.flac",
        Some(1_000),
    );
    assert_eq!(error.code(), "remote_link_rejected");
}

#[derive(Default)]
struct QuarkFixtureState {
    sorts: usize,
    downloads: usize,
    media_tokens: Vec<String>,
}

#[test]
fn top_level_quark_list_health_and_range_refresh_use_production_transport() {
    let media = Arc::new(data(2_048));
    let state = Arc::new(Mutex::new(QuarkFixtureState::default()));
    let base_slot = Arc::new(Mutex::new(String::new()));
    let state_handler = state.clone();
    let base_handler = base_slot.clone();
    let media_handler = media.clone();
    let server = FixtureServer::start(move |request| {
        if request.header("cookie") != Some("__puus=test") {
            return FixtureResponse::empty(401);
        }
        match (request.method.as_str(), request.path()) {
            ("GET", "/quark/file/sort") => {
                let mut state = state_handler.lock().unwrap();
                state.sorts += 1;
                FixtureResponse::json(serde_json::json!({
                    "status": 200, "code": 0,
                    "metadata": {"_total": 1},
                    "data": {"list": [{
                        "fid": "f1", "file_name": "track.flac", "file": true,
                        "size": media_handler.len(), "updated_at": 1_700_000_000_000u64
                    }]}
                }))
            }
            ("POST", "/quark/file/download") => {
                let mut state = state_handler.lock().unwrap();
                state.downloads += 1;
                let token = if state.downloads == 1 { "old" } else { "new" };
                let base = base_handler.lock().unwrap().clone();
                FixtureResponse::json(serde_json::json!({
                    "status": 200, "code": 0,
                    "data": [{"download_url": format!("{base}/media/f1?token={token}")}]
                }))
            }
            ("GET", "/media/f1") => {
                let token = request
                    .target
                    .split("token=")
                    .nth(1)
                    .unwrap_or("")
                    .to_string();
                state_handler
                    .lock()
                    .unwrap()
                    .media_tokens
                    .push(token.clone());
                assert_eq!(request.header("cookie"), Some("__puus=test"));
                assert_eq!(request.header("referer"), Some("https://pan.quark.cn"));
                assert!(request
                    .header("user-agent")
                    .unwrap_or("")
                    .contains("quark-cloud-drive"));
                if token == "old" {
                    FixtureResponse::empty(403)
                } else {
                    partial_response(&media_handler, request, "\"quark-v1\"")
                }
            }
            _ => FixtureResponse::empty(404),
        }
    });
    *base_slot.lock().unwrap() = server.base.clone();
    let provider = make_provider(
        ProviderSubtype::Quark,
        &[(
            "api_base",
            serde_json::json!(format!("{}/quark", server.base)),
        )],
    );
    let secrets = BTreeMap::from([("cookie".to_string(), "__puus=test".to_string())]);

    let entries = list_entries(&provider, &secrets, "").unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].remote_key, "f1");
    assert_eq!(entries[0].name, "track.flac");
    assert_eq!(entries[0].size, Some(2_048));
    let report = test_connection(&provider, &secrets).unwrap();
    assert!(report.online);
    assert_eq!(report.subtype, ProviderSubtype::Quark);

    let mut reader = open_reader(&provider, &secrets, "f1", "/track.flac", Some(2_048)).unwrap();
    assert_eq!(reader.byte_len(), 2_048);
    let mut head = [0u8; 32];
    reader.read_exact(&mut head).unwrap();
    assert_eq!(&head, &media[..32]);
    reader.seek(SeekFrom::Start(1_500)).unwrap();
    let mut tail = vec![0u8; 100];
    reader.read_exact(&mut tail).unwrap();
    assert_eq!(&tail, &media[1_500..1_600]);
    let state = state.lock().unwrap();
    assert_eq!(
        state.downloads, 2,
        "403 on the media URL forces exactly one fresh link"
    );
    assert_eq!(
        state.media_tokens,
        vec!["old".to_string(), "new".to_string()]
    );
    assert_eq!(state.sorts, 2, "one list call plus one health probe");
}

#[test]
fn top_level_local_mounted_and_typed_unsupported_paths() {
    let dir = tempdir().unwrap();
    let file_bytes = data(512);
    std::fs::write(dir.path().join("one.bin"), &file_bytes).unwrap();
    std::fs::create_dir(dir.path().join("sub")).unwrap();
    let provider = make_provider(
        ProviderSubtype::SmbMounted,
        &[(
            "mount_path",
            serde_json::json!(dir.path().to_string_lossy()),
        )],
    );
    let secrets = BTreeMap::new();
    let entries = list_entries(&provider, &secrets, "").unwrap();
    assert_eq!(entries.len(), 2);
    assert!(entries[0].is_dir, "directories sort before files");
    assert_eq!(entries[1].remote_key, "one.bin");
    let report = test_connection(&provider, &secrets).unwrap();
    assert!(report.online);
    let mut reader = open_reader(&provider, &secrets, "one.bin", "/one.bin", Some(512)).unwrap();
    assert_eq!(reader.byte_len(), 512);
    let mut buf = vec![0u8; 64];
    reader.read_exact(&mut buf).unwrap();
    assert_eq!(&buf, &file_bytes[..64]);
    reader.seek(SeekFrom::Start(500)).unwrap();
    reader.read_exact(&mut buf[..12]).unwrap();
    assert_eq!(&buf[..12], &file_bytes[500..]);

    assert_eq!(descriptors().len(), 11);
    assert_eq!(
        descriptor(ProviderSubtype::Smb).subtype,
        ProviderSubtype::Smb
    );
    fn assert_transport<T: HttpTransport>() {}
    assert_transport::<ReqwestTransport>();

    let smb = make_provider(
        ProviderSubtype::Smb,
        &[("host", serde_json::json!("nas.invalid"))],
    );
    let error = expect_open_error(&smb, &secrets, "a/b", "/a/b", None);
    assert!(error.unsupported());
    assert_eq!(error.code(), "smb_native_not_implemented");
    assert_eq!(
        list_entries(&smb, &secrets, "").unwrap_err().code(),
        "smb_native_not_implemented"
    );
    assert_eq!(
        test_connection(&smb, &secrets).unwrap_err().code(),
        "smb_native_not_implemented"
    );

    for (subtype, secret_key, missing_code, incomplete_code) in [
        (
            ProviderSubtype::Tianyi,
            "access_token",
            "tianyi_credentials_missing",
            "tianyi_protocol_incomplete",
        ),
        (
            ProviderSubtype::MobileCloud,
            "authorization",
            "mobile_cloud_credentials_missing",
            "mobile_cloud_protocol_incomplete",
        ),
    ] {
        let provider = make_provider(subtype, &[]);
        let error = list_entries(&provider, &secrets, "").unwrap_err();
        assert!(error.auth_required());
        assert_eq!(error.code(), missing_code);
        let supplied = BTreeMap::from([(secret_key.to_string(), "fixture-token".to_string())]);
        let error = expect_open_error(&provider, &supplied, "id", "/a", None);
        assert!(error.unsupported());
        assert_eq!(error.code(), incomplete_code);
        assert!(!format!("{error:?}").contains("fixture-token"));
        assert_eq!(
            test_connection(&provider, &supplied).unwrap_err().code(),
            incomplete_code
        );
    }
}

#[test]
fn public_vault_api_round_trip_with_injected_key() {
    let dir = tempdir().unwrap();
    let source_path = dir.path().join("vault.json");
    let target_path = dir.path().join("vault-imported.json");
    let source = CredentialVault::open_with_key(&source_path, [5u8; 32]).unwrap();
    let secrets = BTreeMap::from([("cookie".to_string(), "integration-secret".to_string())]);
    assert_eq!(
        source
            .put("provider-1", "provider_secrets", &secrets)
            .unwrap(),
        1
    );
    let loaded: BTreeMap<String, String> = source
        .get("provider-1", "provider_secrets")
        .unwrap()
        .unwrap();
    assert_eq!(loaded, secrets);
    let export = source
        .export_encrypted("integration sync passphrase")
        .unwrap();
    assert!(!String::from_utf8_lossy(&export).contains("integration-secret"));
    let target = CredentialVault::open_with_key(&target_path, [6u8; 32]).unwrap();
    let report = target
        .import_with_passphrase(&export, "integration sync passphrase")
        .unwrap();
    assert_eq!(report.inserted, 1);
    let imported: BTreeMap<String, String> = target
        .get("provider-1", "provider_secrets")
        .unwrap()
        .unwrap();
    assert_eq!(imported, secrets);
    assert!(target.delete("provider-1", "provider_secrets").unwrap());
}
