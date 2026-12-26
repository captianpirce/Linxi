//! A small synchronous HTTP seam used by cloud drivers.
//!
//! Production code uses `ReqwestTransport` (rustls, no native OpenSSL).
//! Provider unit tests implement `HttpTransport` with an in-memory script,
//! which keeps the protocol tests deterministic and completely offline.

use crate::error::{StorageError, StorageResult};
use reqwest::blocking::Client;
use reqwest::redirect::Policy;
use std::fmt;
use std::io::Read;
use std::sync::OnceLock;
use std::time::Duration;
use url::Url;

/// Fully prepared HTTP request. Values are redacted by `Debug`.
#[derive(Clone)]
pub struct HttpRequest {
    pub(crate) method: String,
    pub(crate) url: Url,
    pub(crate) headers: Vec<(String, String)>,
    pub(crate) body: Option<Vec<u8>>,
    pub(crate) follow_redirects: bool,
}

impl HttpRequest {
    pub fn new(method: &str, url: Url) -> Self {
        Self {
            method: method.into(),
            url,
            headers: Vec::new(),
            body: None,
            follow_redirects: false,
        }
    }

    pub fn header(mut self, name: &str, value: impl Into<String>) -> Self {
        self.headers.push((name.into(), value.into()));
        self
    }

    pub fn body(mut self, body: impl Into<Vec<u8>>) -> Self {
        self.body = Some(body.into());
        self
    }

    pub fn follow_redirects(mut self, follow: bool) -> Self {
        self.follow_redirects = follow;
        self
    }

    pub fn method(&self) -> &str {
        &self.method
    }

    pub fn url(&self) -> &Url {
        &self.url
    }

    pub fn headers(&self) -> &[(String, String)] {
        &self.headers
    }

    pub fn body_bytes(&self) -> Option<&[u8]> {
        self.body.as_deref()
    }

    pub fn follows_redirects(&self) -> bool {
        self.follow_redirects
    }
}

impl fmt::Debug for HttpRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HttpRequest")
            .field("method", &self.method)
            .field("url", &"<redacted>")
            .field(
                "header_names",
                &self.headers.iter().map(|(k, _)| k).collect::<Vec<_>>(),
            )
            .field("body_bytes", &self.body.as_ref().map(Vec::len))
            .field("follow_redirects", &self.follow_redirects)
            .finish()
    }
}

/// Raw HTTP response. Header names are preserved as received; multiple
/// `Set-Cookie` headers remain separate entries.
pub struct HttpResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl HttpResponse {
    /// First value for a header, matched case-insensitively.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    /// Every value for a header, matched case-insensitively.
    pub fn headers_all(&self, name: &str) -> Vec<&str> {
        self.headers
            .iter()
            .filter(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
            .collect()
    }

    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
}

impl fmt::Debug for HttpResponse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HttpResponse")
            .field("status", &self.status)
            .field(
                "header_names",
                &self.headers.iter().map(|(k, _)| k).collect::<Vec<_>>(),
            )
            .field("body_bytes", &self.body.len())
            .finish()
    }
}

/// Blocking request/response transport. Implementations must not put request
/// headers or bodies into panics or error strings.
pub trait HttpTransport: Send + Sync {
    fn execute(&self, request: HttpRequest) -> StorageResult<HttpResponse>;
}

impl<T: HttpTransport + ?Sized> HttpTransport for std::sync::Arc<T> {
    fn execute(&self, request: HttpRequest) -> StorageResult<HttpResponse> {
        (**self).execute(request)
    }
}

/// Production transport backed by reqwest + rustls.
#[derive(Clone)]
pub struct ReqwestTransport {
    no_redirect: Client,
    follow_redirect: Client,
}

fn build_client(follow: bool) -> Result<Client, String> {
    let policy = if follow {
        Policy::limited(5)
    } else {
        Policy::none()
    };
    Client::builder()
        .redirect(policy)
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(120))
        .build()
        .map_err(|_| "http_client_init_failed".to_string())
}

pub(crate) fn client_error_code(error: &reqwest::Error) -> &'static str {
    if error.is_timeout() {
        "http_timeout"
    } else if error.is_connect() {
        "http_connect_failed"
    } else if error.is_body() {
        "http_body_failed"
    } else if error.is_decode() {
        "http_decode_failed"
    } else if error.is_redirect() {
        "http_redirect_failed"
    } else {
        "http_request_failed"
    }
}

pub(crate) fn io_error_code(error: &std::io::Error) -> &'static str {
    use std::io::ErrorKind;
    match error.kind() {
        ErrorKind::TimedOut => "http_timeout",
        ErrorKind::ConnectionReset | ErrorKind::ConnectionAborted | ErrorKind::UnexpectedEof => {
            "http_body_failed"
        }
        _ => "http_body_failed",
    }
}

impl ReqwestTransport {
    pub fn new() -> StorageResult<Self> {
        let no_redirect = build_client(false)
            .map_err(|code| StorageError::network(code, "HTTP client could not be initialized"))?;
        let follow_redirect = build_client(true)
            .map_err(|code| StorageError::network(code, "HTTP client could not be initialized"))?;
        Ok(Self {
            no_redirect,
            follow_redirect,
        })
    }
}

impl HttpTransport for ReqwestTransport {
    fn execute(&self, request: HttpRequest) -> StorageResult<HttpResponse> {
        let method = reqwest::Method::from_bytes(request.method.as_bytes()).map_err(|_| {
            StorageError::invalid_config("http_method_invalid", "HTTP method is not valid")
        })?;
        let mut builder = self
            .client_for(request.follow_redirects)
            .request(method, request.url);
        for (name, value) in &request.headers {
            builder = builder.header(name, value);
        }
        if let Some(body) = request.body {
            builder = builder.body(body);
        }
        let mut response = builder.send().map_err(|error| {
            StorageError::network(
                client_error_code(&error),
                "HTTP request failed before a response was received",
            )
        })?;
        let status = response.status().as_u16();
        let headers = response
            .headers()
            .iter()
            .filter_map(|(name, value)| {
                value
                    .to_str()
                    .ok()
                    .map(|value| (name.as_str().to_string(), value.to_string()))
            })
            .collect();
        let mut body = Vec::new();
        response.read_to_end(&mut body).map_err(|error| {
            StorageError::network(
                io_error_code(&error),
                "HTTP response body could not be read",
            )
        })?;
        Ok(HttpResponse {
            status,
            headers,
            body,
        })
    }
}

impl ReqwestTransport {
    fn client_for(&self, follow: bool) -> &Client {
        if follow {
            &self.follow_redirect
        } else {
            &self.no_redirect
        }
    }
}

static DEFAULT_TRANSPORT: OnceLock<Result<ReqwestTransport, String>> = OnceLock::new();

/// Shared production transport with a pooled client.
pub fn default_transport() -> StorageResult<&'static ReqwestTransport> {
    let result = DEFAULT_TRANSPORT
        .get_or_init(|| ReqwestTransport::new().map_err(|error| error.code().to_string()));
    result
        .as_ref()
        .map_err(|code| StorageError::network(code.clone(), "HTTP client could not be initialized"))
}

/// Convert a provider's non-success status to a typed error. Response bodies
/// are intentionally not included: some APIs echo request data in errors.
pub(crate) fn check_http_status(status: u16, auth_code: &str) -> StorageResult<()> {
    match status {
        200..=299 => Ok(()),
        401 | 403 => Err(StorageError::auth(
            auth_code,
            format!("remote service rejected authentication or authorization (HTTP {status})"),
        )),
        404 => Err(StorageError::NotFound {
            code: "remote_not_found".into(),
            message: "remote service reported that the resource was not found".into(),
        }),
        429 => Err(StorageError::Http {
            status,
            code: "rate_limited".into(),
            message: "remote service throttled the request".into(),
        }),
        _ => Err(StorageError::Http {
            status,
            code: format!("http_status_{status}"),
            message: "remote service returned an unexpected HTTP status".into(),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_never_prints_header_values_or_url_queries() {
        let request = HttpRequest::new(
            "GET",
            Url::parse("https://example.invalid/file?signature=topsecret").unwrap(),
        )
        .header("Authorization", "Bearer supersecrettoken");
        let shown = format!("{request:?}");
        assert!(!shown.contains("topsecret"));
        assert!(!shown.contains("supersecrettoken"));
        assert!(!shown.contains("example.invalid"));
    }
}
