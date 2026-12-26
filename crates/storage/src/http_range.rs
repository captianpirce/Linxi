//! Random-access HTTP reader with bounded read-ahead and link refresh.
//!
//! The reader has no cache shared with the UI. It keeps at most one bounded
//! window in memory. A resolver is asked for a fresh signed link when the
//! current link expires or a range request is rejected with 401/403.

use crate::error::{StorageError, StorageResult};
use crate::transport::{client_error_code, io_error_code};
use reqwest::blocking::{Client, Response};
use reqwest::header::{
    HeaderMap, HeaderName, HeaderValue, CONTENT_LENGTH, CONTENT_RANGE, ETAG, LAST_MODIFIED, RANGE,
};
use reqwest::redirect::Policy;
use sonora_core::AudioSourceReader;
use std::fmt;
use std::io::{self, Read, Seek, SeekFrom};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use url::Url;

/// Why a resolver is being asked for a link.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefreshReason {
    /// First open of the reader.
    Initial,
    /// The link's optional local expiry timestamp has passed.
    Expired,
    /// The storage endpoint answered 401 or 403 for the current link.
    Rejected,
    /// A caller explicitly wants a fresh link before reopening.
    Reopen,
}

/// Produces signed links and all headers required to use them.
///
/// Implementations are responsible for their own bounded/login retry logic.
/// `RangeReader` invokes `resolve` at most `RangeOptions::max_link_refreshes`
/// times for a single read-ahead fetch.
pub trait LinkResolver: Send + Sync {
    fn resolve(&self, reason: RefreshReason) -> StorageResult<ResolvedLink>;
}

/// A signed download link. `Clone` is supported, but `Debug` redacts both the
/// URL and header values because either may contain a bearer credential.
#[derive(Clone)]
pub struct ResolvedLink {
    url: Url,
    headers: HeaderMap,
    expires_at_unix_ms: Option<i64>,
}

impl ResolvedLink {
    /// Validate caller-supplied headers while constructing the link.
    pub fn new(url: Url, headers: Vec<(String, String)>) -> StorageResult<Self> {
        let mut map = HeaderMap::new();
        for (name, value) in headers {
            let header_name = HeaderName::from_bytes(name.as_bytes()).map_err(|_| {
                StorageError::invalid_config(
                    "remote_link_header_invalid",
                    "a download header name is not valid",
                )
            })?;
            let header_value = HeaderValue::from_str(&value).map_err(|_| {
                StorageError::invalid_config(
                    "remote_link_header_invalid",
                    "a download header value is not valid",
                )
            })?;
            map.insert(header_name, header_value);
        }
        Ok(Self {
            url,
            headers: map,
            expires_at_unix_ms: None,
        })
    }

    pub fn from_url(url: Url) -> Self {
        Self {
            url,
            headers: HeaderMap::new(),
            expires_at_unix_ms: None,
        }
    }

    pub fn with_header(mut self, name: &str, value: &str) -> StorageResult<Self> {
        let header_name = HeaderName::from_bytes(name.as_bytes()).map_err(|_| {
            StorageError::invalid_config(
                "remote_link_header_invalid",
                "a download header name is not valid",
            )
        })?;
        let header_value = HeaderValue::from_str(value).map_err(|_| {
            StorageError::invalid_config(
                "remote_link_header_invalid",
                "a download header value is not valid",
            )
        })?;
        self.headers.insert(header_name, header_value);
        Ok(self)
    }

    /// Set an optional absolute expiry timestamp in Unix milliseconds.
    pub fn with_expiry_unix_ms(mut self, expires_at_unix_ms: Option<i64>) -> Self {
        self.expires_at_unix_ms = expires_at_unix_ms;
        self
    }

    pub fn url(&self) -> &Url {
        &self.url
    }

    pub fn headers(&self) -> &HeaderMap {
        &self.headers
    }

    pub fn expires_at_unix_ms(&self) -> Option<i64> {
        self.expires_at_unix_ms
    }
}

impl fmt::Debug for ResolvedLink {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ResolvedLink")
            .field("url", &"<redacted>")
            .field(
                "header_names",
                &self
                    .headers
                    .keys()
                    .map(|name| name.as_str())
                    .collect::<Vec<_>>(),
            )
            .field("header_values", &"<redacted>")
            .field("expires_at_unix_ms", &self.expires_at_unix_ms)
            .finish()
    }
}

/// Tuning for the reader's single bounded window and retry/refresh budgets.
#[derive(Debug, Clone)]
pub struct RangeOptions {
    pub preferred_chunk_size: u64,
    pub max_buffer_bytes: u64,
    pub max_network_retries: u32,
    pub max_link_refreshes: u32,
}

impl Default for RangeOptions {
    fn default() -> Self {
        Self {
            preferred_chunk_size: 1024 * 1024,
            max_buffer_bytes: 4 * 1024 * 1024,
            max_network_retries: 2,
            max_link_refreshes: 1,
        }
    }
}

impl RangeOptions {
    fn validate(&self) -> StorageResult<u64> {
        let window = self.preferred_chunk_size.min(self.max_buffer_bytes);
        if window == 0 {
            return Err(StorageError::invalid_config(
                "range_buffer_invalid",
                "read-ahead chunk and maximum buffer must both be non-zero",
            ));
        }
        if self.max_network_retries > 8 || self.max_link_refreshes > 4 {
            return Err(StorageError::invalid_config(
                "range_retry_invalid",
                "retry/refresh budgets exceed the supported bound",
            ));
        }
        #[cfg(target_pointer_width = "32")]
        if window > usize::MAX as u64 {
            return Err(StorageError::invalid_config(
                "range_buffer_invalid",
                "read-ahead window does not fit this platform's address space",
            ));
        }
        Ok(window)
    }
}

static RANGE_CLIENT: OnceLock<Result<Client, String>> = OnceLock::new();
static LAN_RANGE_CLIENT: OnceLock<Result<Client, String>> = OnceLock::new();

fn build_range_client(connect_timeout: Duration) -> Result<Client, String> {
    Client::builder()
        .redirect(Policy::limited(5))
        .connect_timeout(connect_timeout)
        .timeout(Duration::from_secs(300))
        // Reuse keep-alive TCP/TLS connections across sequential Range
        // fetches so lossless/Hi-Res playback does not pay a full TLS
        // handshake per chunk.
        .pool_max_idle_per_host(4)
        .pool_idle_timeout(Duration::from_secs(30))
        .build()
        .map_err(|_| "http_client_init_failed".to_string())
}

fn range_client() -> StorageResult<&'static Client> {
    let result = RANGE_CLIENT.get_or_init(|| build_range_client(Duration::from_secs(15)));
    result
        .as_ref()
        .map_err(|code| StorageError::network(code.clone(), "HTTP client could not be initialized"))
}

fn lan_range_client() -> StorageResult<&'static Client> {
    let result = LAN_RANGE_CLIENT.get_or_init(|| build_range_client(Duration::from_secs(3)));
    result
        .as_ref()
        .map_err(|code| StorageError::network(code.clone(), "HTTP client could not be initialized"))
}

fn is_private_lan_host(url: &Url) -> bool {
    match url.host() {
        Some(url::Host::Ipv4(ip)) => ip.is_private() || ip.is_loopback() || ip.is_link_local(),
        Some(url::Host::Ipv6(ip)) => {
            let seg0 = ip.segments()[0];
            ip.is_loopback() || (seg0 & 0xfe00) == 0xfc00 || (seg0 & 0xffc0) == 0xfe80
        }
        Some(url::Host::Domain(domain)) => {
            let d = domain.to_ascii_lowercase();
            d == "localhost"
                || d.ends_with(".local")
                || d.ends_with(".lan")
                || d.ends_with(".home.arpa")
        }
        None => false,
    }
}

/// `Read + Seek + Send` reader over one HTTP resource.
///
/// Correct servers receive `Range` requests and are checked for a contiguous
/// 206 response and a stable total length. A server that ignores `Range` and
/// answers 200 is handled by discarding bytes into a fixed-size scratch buffer
/// and retaining only the bounded window; this keeps memory bounded but can
/// re-transfer data after long seeks.
pub struct RangeReader {
    resolver: Option<Arc<dyn LinkResolver>>,
    link: ResolvedLink,
    client: &'static Client,
    window_limit: usize,
    max_network_retries: u32,
    max_link_refreshes: u32,
    len: Option<u64>,
    expected_len: Option<u64>,
    version: Option<String>,
    position: u64,
    buffer_start: u64,
    buffer: Vec<u8>,
}

impl fmt::Debug for RangeReader {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RangeReader")
            .field("len", &self.len)
            .field("position", &self.position)
            .field("buffered", &self.buffer.len())
            .field("has_resolver", &self.resolver.is_some())
            .finish_non_exhaustive()
    }
}

enum AttemptError {
    Network {
        code: &'static str,
        message: &'static str,
    },
    Transient {
        error: StorageError,
        retry_after_ms: Option<u64>,
    },
    Rejected(u16, Option<String>),
    Fatal(StorageError),
}

impl From<StorageError> for AttemptError {
    fn from(value: StorageError) -> Self {
        Self::Fatal(value)
    }
}

struct ParsedContentRange {
    start: u64,
    end: u64,
    total: u64,
}

fn now_unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0)
}

fn parse_content_range(value: &str) -> Option<ParsedContentRange> {
    let (unit, rest) = value.trim().split_once(char::is_whitespace)?;
    if !unit.eq_ignore_ascii_case("bytes") {
        return None;
    }
    let (span, total) = rest.trim().split_once('/')?;
    if total.trim() == "*" {
        return None;
    }
    let (start, end) = span.trim().split_once('-')?;
    let start: u64 = start.trim().parse().ok()?;
    let end: u64 = end.trim().parse().ok()?;
    let total: u64 = total.trim().parse().ok()?;
    if end < start || total == 0 || end >= total {
        return None;
    }
    Some(ParsedContentRange { start, end, total })
}

fn parse_unsatisfied_total(value: &str) -> Option<u64> {
    let (unit, rest) = value.trim().split_once(char::is_whitespace)?;
    if !unit.eq_ignore_ascii_case("bytes") {
        return None;
    }
    rest.trim().strip_prefix("*/")?.trim().parse().ok()
}

fn response_version(headers: &HeaderMap) -> Option<String> {
    headers
        .get(ETAG)
        .or_else(|| headers.get(LAST_MODIFIED))
        .and_then(|value| value.to_str().ok())
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

impl RangeReader {
    /// Open using a link resolver. The resolver is called once for the initial
    /// link and again for explicit refresh or expiry/rejection recovery.
    pub fn open(
        resolver: Arc<dyn LinkResolver>,
        size_hint: Option<u64>,
        options: RangeOptions,
    ) -> StorageResult<Self> {
        let link = resolver.resolve(RefreshReason::Initial)?;
        Self::construct(Some(resolver), link, size_hint, options)
    }

    /// Open with an already resolved link. Expiry or 401/403 cannot be
    /// refreshed unless a resolver is also supplied via [`Self::with_resolver`].
    pub fn from_resolved(
        link: ResolvedLink,
        size_hint: Option<u64>,
        options: RangeOptions,
    ) -> StorageResult<Self> {
        Self::construct(None, link, size_hint, options)
    }

    /// Attach a resolver to a directly opened reader.
    pub fn with_resolver(mut self, resolver: Arc<dyn LinkResolver>) -> Self {
        self.resolver = Some(resolver);
        self
    }

    fn construct(
        resolver: Option<Arc<dyn LinkResolver>>,
        link: ResolvedLink,
        size_hint: Option<u64>,
        options: RangeOptions,
    ) -> StorageResult<Self> {
        let window = options.validate()?;
        let window_limit = usize::try_from(window).map_err(|_| {
            StorageError::invalid_config("range_buffer_invalid", "read-ahead window is too large")
        })?;
        let client = if is_private_lan_host(&link.url) {
            lan_range_client()?
        } else {
            range_client()?
        };
        let mut reader = Self {
            resolver,
            link,
            client,
            window_limit,
            max_network_retries: options.max_network_retries,
            max_link_refreshes: options.max_link_refreshes,
            len: None,
            expected_len: size_hint,
            version: None,
            position: 0,
            buffer_start: 0,
            buffer: Vec::new(),
        };
        let data = reader.fetch_window(0, window)?;
        reader.buffer_start = 0;
        reader.buffer = data;
        Ok(reader)
    }

    fn refresh_link(&mut self, reason: RefreshReason) -> StorageResult<()> {
        let resolver = self.resolver.as_ref().ok_or_else(|| {
            if reason == RefreshReason::Expired {
                StorageError::LinkExpired
            } else {
                StorageError::auth(
                    "remote_link_rejected",
                    "the signed link was rejected and no resolver is available to refresh it",
                )
            }
        })?;
        self.link = resolver.resolve(reason)?;
        Ok(())
    }

    fn fetch_window(&mut self, start: u64, want: u64) -> StorageResult<Vec<u8>> {
        if want == 0 || self.len.is_some_and(|len| start >= len) {
            return Ok(Vec::new());
        }
        let mut transient_failures = 0u32;
        let mut refreshes = 0u32;
        loop {
            let expired = self
                .link
                .expires_at_unix_ms
                .is_some_and(|expires| now_unix_ms() >= expires);
            if expired {
                if refreshes >= self.max_link_refreshes {
                    return Err(StorageError::LinkExpired);
                }
                self.refresh_link(RefreshReason::Expired)?;
                refreshes += 1;
                if self
                    .link
                    .expires_at_unix_ms
                    .is_some_and(|expires| now_unix_ms() >= expires)
                {
                    return Err(StorageError::LinkExpired);
                }
                continue;
            }
            match self.request_window(start, want) {
                Ok(data) => return Ok(data),
                Err(AttemptError::Network { code, message }) => {
                    let lan_initial_unreachable = is_private_lan_host(&self.link.url)
                        && self.len.is_none()
                        && self.position == 0
                        && matches!(code, "http_connect_failed" | "http_timeout");
                    if !lan_initial_unreachable && transient_failures < self.max_network_retries {
                        let backoff_ms = (120u64 << transient_failures).min(2000);
                        std::thread::sleep(Duration::from_millis(backoff_ms));
                        transient_failures += 1;
                        continue;
                    }
                    return Err(StorageError::network(code, message));
                }
                Err(AttemptError::Transient { error, retry_after_ms }) => {
                    if transient_failures < self.max_network_retries {
                        let fallback_ms = (120u64 << transient_failures).min(2000);
                        let sleep_ms = retry_after_ms.unwrap_or(fallback_ms).clamp(50, 5000);
                        std::thread::sleep(Duration::from_millis(sleep_ms));
                        transient_failures += 1;
                        continue;
                    }
                    return Err(error);
                }
                Err(AttemptError::Rejected(status, detail)) => {
                    if refreshes >= self.max_link_refreshes || self.resolver.is_none() {
                        let msg = match detail {
                            Some(snippet) if !snippet.is_empty() => {
                                format!("the signed link was rejected with HTTP {status} ({snippet})")
                            }
                            _ => format!("the signed link was rejected with HTTP {status}"),
                        };
                        return Err(StorageError::auth("remote_link_rejected", msg));
                    }
                    self.refresh_link(RefreshReason::Rejected)?;
                    refreshes += 1;
                }
                Err(AttemptError::Fatal(error)) => return Err(error),
            }
        }
    }

    fn accept_version(&mut self, headers: &HeaderMap) -> StorageResult<()> {
        let Some(version) = response_version(headers) else {
            return Ok(());
        };
        if let Some(existing) = &self.version {
            if existing != &version {
                return Err(StorageError::protocol(
                    "remote_resource_changed",
                    "the remote resource version changed during random access",
                ));
            }
        } else {
            self.version = Some(version);
        }
        Ok(())
    }

    fn accept_total(&mut self, total: u64) -> StorageResult<()> {
        if let Some(existing) = self.len {
            if existing != total {
                return Err(StorageError::protocol(
                    "resource_length_changed",
                    "remote resource length changed during random access",
                ));
            }
        } else {
            if let Some(expected) = self.expected_len {
                if expected != total {
                    return Err(StorageError::protocol(
                        "resource_size_mismatch",
                        "remote resource length does not match the scanner's size hint",
                    ));
                }
            }
            self.len = Some(total);
        }
        Ok(())
    }

    fn request_window(&mut self, start: u64, want: u64) -> Result<Vec<u8>, AttemptError> {
        let end = start.checked_add(want - 1).ok_or(AttemptError::Fatal(
            StorageError::RangeNotSatisfiable {
                start,
                length: want,
                total: self.len,
            },
        ))?;
        let mut headers = self.link.headers.clone();
        let range = HeaderValue::from_str(&format!("bytes={start}-{end}")).map_err(|_| {
            AttemptError::Fatal(StorageError::invalid_config(
                "range_header_invalid",
                "requested range cannot be represented as an HTTP header",
            ))
        })?;
        headers.insert(RANGE, range);
        let response = self
            .client
            .get(self.link.url.clone())
            .headers(headers)
            .send()
            .map_err(|error| AttemptError::Network {
                code: client_error_code(&error),
                message: "HTTP range request failed before a response was received",
            })?;
        let status = response.status().as_u16();
        if status == 401 || status == 403 {
            let mut body = Vec::new();
            let _ = response.take(256).read_to_end(&mut body);
            let raw = String::from_utf8_lossy(&body);
            let cleaned = crate::error::truncate_message(&raw, 120);
            let lower = cleaned.to_ascii_lowercase();
            let safe_detail = if cleaned.is_empty()
                || lower.contains("http://")
                || lower.contains("https://")
                || lower.contains("cookie")
                || lower.contains("token")
                || lower.contains("bearer")
            {
                None
            } else {
                Some(cleaned)
            };
            return Err(AttemptError::Rejected(status, safe_detail));
        }
        match status {
            206 => self.handle_partial(response, start, end, want),
            200 => self.handle_full(response, start, want),
            416 => self.handle_unsatisfiable(response, start, want),
            404 => Err(AttemptError::Fatal(StorageError::NotFound {
                code: "remote_not_found".into(),
                message: "range endpoint reported that the resource was not found".into(),
            })),
            408 | 429 | 500 | 502 | 503 | 504 => {
                let retry_after_ms = response
                    .headers()
                    .get(reqwest::header::RETRY_AFTER)
                    .and_then(|v| v.to_str().ok())
                    .and_then(|s| s.trim().parse::<u64>().ok())
                    .map(|secs| secs.saturating_mul(1000).clamp(100, 5000));
                Err(AttemptError::Transient {
                    error: StorageError::Http {
                        status,
                        code: if status == 429 {
                            "rate_limited".into()
                        } else {
                            format!("http_status_{status}")
                        },
                        message: "range endpoint returned a retryable status".into(),
                    },
                    retry_after_ms,
                })
            }
            _ => Err(AttemptError::Fatal(StorageError::Http {
                status,
                code: format!("http_status_{status}"),
                message: "range endpoint returned an unexpected HTTP status".into(),
            })),
        }
    }

    fn handle_partial(
        &mut self,
        mut response: Response,
        requested_start: u64,
        requested_end: u64,
        _want: u64,
    ) -> Result<Vec<u8>, AttemptError> {
        let content_range = response
            .headers()
            .get(CONTENT_RANGE)
            .and_then(|value| value.to_str().ok())
            .ok_or_else(|| {
                AttemptError::Fatal(StorageError::protocol(
                    "missing_content_range",
                    "HTTP 206 response did not include Content-Range",
                ))
            })?;
        let parsed = parse_content_range(content_range).ok_or_else(|| {
            AttemptError::Fatal(StorageError::protocol(
                "invalid_content_range",
                "HTTP 206 response included an invalid or open-ended Content-Range",
            ))
        })?;
        if parsed.start != requested_start
            || parsed.end > requested_end
            || parsed.end < parsed.start
        {
            return Err(AttemptError::Fatal(StorageError::protocol(
                "content_range_mismatch",
                "HTTP 206 Content-Range did not match the requested byte interval",
            )));
        }
        self.accept_total(parsed.total)?;
        self.accept_version(response.headers())?;
        let expected = parsed.end - parsed.start + 1;
        let expected_usize = usize::try_from(expected).map_err(|_| {
            AttemptError::Fatal(StorageError::protocol(
                "range_too_large",
                "server returned more bytes than the bounded read-ahead window",
            ))
        })?;
        if expected_usize > self.window_limit {
            return Err(AttemptError::Fatal(StorageError::protocol(
                "range_too_large",
                "server returned more bytes than the bounded read-ahead window",
            )));
        }
        let mut data = Vec::with_capacity(expected_usize);
        response
            .by_ref()
            .take(expected + 1)
            .read_to_end(&mut data)
            .map_err(|error| AttemptError::Network {
                code: io_error_code(&error),
                message: "HTTP range response body could not be read",
            })?;
        if data.len() as u64 != expected {
            return Err(AttemptError::Fatal(StorageError::protocol(
                "range_body_length_mismatch",
                "HTTP 206 body length did not match its Content-Range span",
            )));
        }
        Ok(data)
    }

    fn handle_full(
        &mut self,
        mut response: Response,
        start: u64,
        want: u64,
    ) -> Result<Vec<u8>, AttemptError> {
        let content_length = match response.headers().get(CONTENT_LENGTH) {
            Some(value) => Some(
                value
                    .to_str()
                    .ok()
                    .and_then(|text| text.trim().parse::<u64>().ok())
                    .ok_or_else(|| {
                        AttemptError::Fatal(StorageError::protocol(
                            "invalid_content_length",
                            "HTTP 200 response included an invalid Content-Length",
                        ))
                    })?,
            ),
            None => None,
        };
        let total = match (self.len, content_length) {
            (Some(known), Some(header)) if known != header => {
                return Err(AttemptError::Fatal(StorageError::protocol(
                    "content_length_mismatch",
                    "HTTP 200 Content-Length disagreed with the known resource length",
                )));
            }
            (Some(known), _) => known,
            (None, Some(header)) => header,
            (None, None) => {
                return Err(AttemptError::Fatal(StorageError::protocol(
                    "length_missing_for_200",
                    "server ignored Range and omitted Content-Length, so the resource length is unknown",
                )));
            }
        };
        self.accept_total(total)?;
        self.accept_version(response.headers())?;
        if total == 0 || start >= total {
            return Ok(Vec::new());
        }
        // Sliding 200 fallback: discard up to `start` through an 8 KiB scratch
        // buffer. Only the requested bounded window is retained.
        let mut remaining = start;
        let mut scratch = [0u8; 8 * 1024];
        while remaining > 0 {
            let take = remaining.min(scratch.len() as u64) as usize;
            let read =
                response
                    .read(&mut scratch[..take])
                    .map_err(|error| AttemptError::Network {
                        code: io_error_code(&error),
                        message: "full response body could not be advanced to the requested offset",
                    })?;
            if read == 0 {
                return Err(AttemptError::Fatal(StorageError::protocol(
                    "unexpected_eof_while_sliding",
                    "HTTP 200 response ended before the requested seek offset",
                )));
            }
            remaining -= read as u64;
        }
        let count = want.min(total - start);
        let count_usize = usize::try_from(count).map_err(|_| {
            AttemptError::Fatal(StorageError::protocol(
                "range_too_large",
                "requested window does not fit this platform's address space",
            ))
        })?;
        let mut data = Vec::with_capacity(count_usize);
        response
            .by_ref()
            .take(count)
            .read_to_end(&mut data)
            .map_err(|error| AttemptError::Network {
                code: io_error_code(&error),
                message: "HTTP 200 response body could not be read",
            })?;
        if data.len() as u64 != count {
            return Err(AttemptError::Fatal(StorageError::protocol(
                "unexpected_eof",
                "HTTP 200 response body ended before the declared resource length",
            )));
        }
        Ok(data)
    }

    fn handle_unsatisfiable(
        &mut self,
        response: Response,
        start: u64,
        want: u64,
    ) -> Result<Vec<u8>, AttemptError> {
        let parsed_total = response
            .headers()
            .get(CONTENT_RANGE)
            .and_then(|value| value.to_str().ok())
            .and_then(parse_unsatisfied_total);
        if start == 0 && parsed_total == Some(0) {
            self.accept_total(0)?;
            self.accept_version(response.headers())?;
            return Ok(Vec::new());
        }
        Err(AttemptError::Fatal(StorageError::RangeNotSatisfiable {
            start,
            length: want,
            total: parsed_total.or(self.len),
        }))
    }

    fn fill_buffer(&mut self, start: u64) -> io::Result<()> {
        let total = self.len.unwrap_or(0);
        if start >= total {
            self.buffer_start = start;
            self.buffer.clear();
            return Ok(());
        }
        let want = (total - start).min(self.window_limit as u64);
        let data = self.fetch_window(start, want).map_err(io::Error::other)?;
        self.buffer_start = start;
        self.buffer = data;
        Ok(())
    }
}

impl Read for RangeReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() || self.position >= self.len.unwrap_or(0) {
            return Ok(0);
        }
        let in_buffer = self.position >= self.buffer_start
            && self
                .position
                .checked_sub(self.buffer_start)
                .is_some_and(|offset| offset < self.buffer.len() as u64);
        if !in_buffer {
            self.fill_buffer(self.position)?;
        }
        if self.buffer.is_empty() {
            return Ok(0);
        }
        let offset = (self.position - self.buffer_start) as usize;
        let available = self.buffer.len().saturating_sub(offset);
        let count = available.min(buf.len());
        if count == 0 {
            return Ok(0);
        }
        buf[..count].copy_from_slice(&self.buffer[offset..offset + count]);
        self.position += count as u64;
        Ok(count)
    }
}

impl Seek for RangeReader {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        let target: i128 = match pos {
            SeekFrom::Start(offset) => offset as i128,
            SeekFrom::Current(delta) => self.position as i128 + delta as i128,
            SeekFrom::End(delta) => self.len.unwrap_or(0) as i128 + delta as i128,
        };
        if target < 0 || target > u64::MAX as i128 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "seek would move before the start or beyond the representable range",
            ));
        }
        self.position = target as u64;
        Ok(self.position)
    }
}

impl AudioSourceReader for RangeReader {
    fn byte_len(&self) -> u64 {
        self.len.unwrap_or(0)
    }

    fn version(&self) -> Option<&str> {
        self.version.as_deref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_only_complete_content_ranges() {
        let parsed = parse_content_range("bytes 10-19/100").unwrap();
        assert_eq!((parsed.start, parsed.end, parsed.total), (10, 19, 100));
        let mixed = parse_content_range("Bytes 10-19/100").unwrap();
        assert_eq!((mixed.start, mixed.end, mixed.total), (10, 19, 100));
        let upper = parse_content_range("BYTES 0-0/1").unwrap();
        assert_eq!((upper.start, upper.end, upper.total), (0, 0, 1));
        assert!(parse_content_range("bytes 10-19/*").is_none());
        assert!(parse_content_range("bytes 20-10/100").is_none());
        assert!(parse_content_range("bytes 10-100/100").is_none());
        assert!(parse_content_range("items 10-19/100").is_none());
        assert_eq!(parse_unsatisfied_total("bytes */0"), Some(0));
        assert_eq!(parse_unsatisfied_total("Bytes */0"), Some(0));
        assert_eq!(parse_unsatisfied_total("items */0"), None);
    }

    #[test]
    fn is_private_lan_host_classifies_rfc1918_and_public_hosts() {
        for lan in [
            "http://192.168.1.112:5005/a.flac",
            "http://10.0.0.5:8080/a.flac",
            "http://172.16.3.4/a.flac",
            "http://127.0.0.1:5005/a.flac",
            "http://[::1]:5005/a.flac",
            "http://[fe80::1]:5005/a.flac",
            "http://[fd00::1]:5005/a.flac",
            "http://localhost:5005/a.flac",
            "http://nas.local/a.flac",
            "http://ugreen.lan/a.flac",
            "http://box.home.arpa/a.flac",
        ] {
            assert!(is_private_lan_host(&Url::parse(lan).unwrap()), "expected LAN: {lan}");
        }
        for public in [
            "https://cdnfhnfile.115cdn.net/song.flac",
            "https://proapi.115.com/open/ufile/files",
            "http://8.8.8.8/test.flac",
            "https://172.32.0.1/test.flac",
        ] {
            assert!(!is_private_lan_host(&Url::parse(public).unwrap()), "expected public: {public}");
        }
    }
}
