//! WebDAV client for NAS and cloud WebDAV endpoints.
//!
//! Read paths use PROPFIND/HEAD/GET (including byte ranges through
//! [`RangeReader`]); `put` adds an ETag precondition for sync writes. The
//! request shapes follow OpenList's `drivers/webdav`: Basic authentication,
//! `Depth: 1` directory discovery and standard `DAV:` properties.

use crate::error::{StorageError, StorageResult};
use crate::http_range::ResolvedLink;
use crate::transport::{check_http_status, HttpRequest, HttpTransport};
use crate::types::{normalize_relative_key, RemoteEntry};
use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use percent_encoding::percent_decode_str;
use std::collections::BTreeMap;
use std::sync::Arc;
use url::Url;
use zeroize::Zeroizing;

const PROPFIND_BODY: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<d:propfind xmlns:d="DAV:"><d:prop><d:displayname/><d:resourcetype/><d:getcontentlength/><d:getlastmodified/><d:getetag/><d:getcontenttype/></d:prop></d:propfind>"#;

/// Non-secret WebDAV settings. Passwords/tokens are passed separately.
#[derive(Debug, Clone)]
pub struct WebDavOptions {
    pub base_url: String,
    pub root_path: String,
    pub username: Option<String>,
}

impl Default for WebDavOptions {
    fn default() -> Self {
        Self {
            base_url: String::new(),
            root_path: "/".into(),
            username: None,
        }
    }
}

/// Metadata returned by [`WebDavClient::head`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WebDavHead {
    pub content_length: Option<u64>,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    pub content_type: Option<String>,
}

/// Optimistic concurrency guard for [`WebDavClient::put`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WebDavPrecondition<'a> {
    None,
    /// Send `If-Match: <etag>`.
    IfMatch(&'a str),
    /// Send `If-None-Match: *`, creating only when the target does not exist.
    IfNoneMatchStar,
}

/// Blocking WebDAV client backed by the mockable transport seam.
pub struct WebDavClient {
    transport: Arc<dyn HttpTransport>,
    base_url: Url,
    root_segments: Vec<String>,
    authorization: Option<Zeroizing<String>>,
}

impl std::fmt::Debug for WebDavClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WebDavClient")
            .field("transport", &"<injected>")
            .field("base_url", &"<redacted>")
            .field("root_segments", &self.root_segments.len())
            .field("has_authorization", &self.authorization.is_some())
            .finish()
    }
}

impl WebDavClient {
    /// Construct a client. `secrets` may contain `password` (for Basic auth)
    /// and/or `bearer_token` (which takes precedence when non-empty).
    pub fn new(
        transport: impl HttpTransport + 'static,
        options: &WebDavOptions,
        secrets: &BTreeMap<String, String>,
    ) -> StorageResult<Self> {
        let text = options.base_url.trim();
        if text.is_empty() {
            return Err(StorageError::invalid_config(
                "webdav_base_url_missing",
                "WebDAV config requires 'base_url'",
            ));
        }
        let mut base_url = Url::parse(text).map_err(|_| {
            StorageError::invalid_config(
                "webdav_base_url_invalid",
                "WebDAV base_url is not a valid URL",
            )
        })?;
        if !matches!(base_url.scheme(), "http" | "https") || base_url.host_str().is_none() {
            return Err(StorageError::invalid_config(
                "webdav_base_url_invalid",
                "WebDAV base_url must use http or https and include a host",
            ));
        }
        if base_url.query().is_some() || base_url.fragment().is_some() {
            return Err(StorageError::invalid_config(
                "webdav_base_url_invalid",
                "WebDAV base_url must not contain a query string or fragment",
            ));
        }
        base_url.set_query(None);
        base_url.set_fragment(None);
        let root_key = normalize_relative_key(&options.root_path)
            .map_err(|message| StorageError::invalid_config("webdav_root_invalid", message))?;
        let mut root_segments = Vec::new();
        for segment in root_key.split('/').filter(|segment| !segment.is_empty()) {
            root_segments.push(segment.to_string());
        }
        let bearer = secrets
            .get("bearer_token")
            .map(|value| value.trim())
            .filter(|value| !value.is_empty());
        let authorization = if let Some(token) = bearer {
            Some(Zeroizing::new(format!("Bearer {token}")))
        } else {
            let username = options
                .username
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty());
            match username {
                Some(username) => {
                    let password = secrets.get("password").map(String::as_str).unwrap_or("");
                    let joined = Zeroizing::new(format!("{username}:{password}"));
                    Some(Zeroizing::new(format!(
                        "Basic {}",
                        STANDARD.encode(joined.as_bytes())
                    )))
                }
                None => None,
            }
        };
        Ok(Self {
            transport: Arc::new(transport),
            base_url,
            root_segments,
            authorization,
        })
    }

    fn normalized_key(&self, remote_key: &str) -> StorageResult<String> {
        normalize_relative_key(remote_key)
            .map_err(|message| StorageError::invalid_config("webdav_path_invalid", message))
    }

    fn build_url(&self, key: &str, directory: bool) -> StorageResult<Url> {
        let mut url = self.base_url.clone();
        {
            let mut segments = url.path_segments_mut().map_err(|_| {
                StorageError::invalid_config(
                    "webdav_base_url_invalid",
                    "WebDAV base_url cannot have path segments",
                )
            })?;
            segments.pop_if_empty();
            for segment in &self.root_segments {
                segments.push(segment);
            }
            for segment in key.split('/').filter(|segment| !segment.is_empty()) {
                segments.push(segment);
            }
            if directory {
                segments.push("");
            }
        }
        Ok(url)
    }

    fn request(
        &self,
        method: &str,
        url: Url,
        headers: &[(&str, &str)],
        body: Option<Vec<u8>>,
    ) -> StorageResult<(crate::transport::HttpResponse, Url)> {
        let mut current_url = url;
        let mut send_auth = true;
        let mut remaining_redirects = 3u8;
        let is_read_only = matches!(method, "GET" | "HEAD");
        loop {
            let mut request = HttpRequest::new(method, current_url.clone());
            for (name, value) in headers {
                request = request.header(name, *value);
            }
            if send_auth {
                if let Some(authorization) = &self.authorization {
                    // HttpRequest stores a copy for reqwest. Neither Debug nor errors
                    // expose it, and the temporary is zeroized when this frame ends.
                    request = request.header("Authorization", authorization.as_str());
                }
            }
            if let Some(body) = body.clone() {
                request = request.body(body);
            }
            let response = self.transport.execute(request)?;
            if matches!(response.status, 301 | 302 | 307 | 308) {
                let Some(location) = header_string(&response, "location") else {
                    return Ok((response, current_url));
                };
                if remaining_redirects == 0 {
                    return Err(StorageError::protocol(
                        "webdav_too_many_redirects",
                        "WebDAV server exceeded redirect limit",
                    ));
                }
                let next_url = current_url.join(&location).map_err(|_| {
                    StorageError::protocol(
                        "webdav_invalid_redirect",
                        "WebDAV redirect Location header is invalid",
                    )
                })?;
                if !matches!(next_url.scheme(), "http" | "https") {
                    return Err(StorageError::protocol(
                        "webdav_invalid_redirect",
                        "WebDAV redirect used an unsupported URL scheme",
                    ));
                }
                let same_origin = next_url.origin() == current_url.origin();
                if !is_read_only && !same_origin {
                    return Err(StorageError::protocol(
                        "webdav_cross_origin_redirect",
                        "refusing to follow cross-origin redirect for WebDAV request",
                    ));
                }
                if !same_origin {
                    send_auth = false;
                }
                current_url = next_url;
                remaining_redirects -= 1;
                continue;
            }
            return Ok((response, current_url));
        }
    }

    fn map_status(status: u16) -> StorageResult<()> {
        match status {
            401 => Err(StorageError::auth(
                "webdav_unauthorized",
                "WebDAV server rejected the configured credentials",
            )),
            403 => Err(StorageError::PermissionDenied {
                code: "webdav_forbidden".into(),
                message: "WebDAV server denied access to the resource".into(),
            }),
            _ => check_http_status(status, "webdav_unauthorized"),
        }
    }

    /// Directory listing using `PROPFIND Depth: 1`.
    pub fn list(&self, remote_key: &str) -> StorageResult<Vec<RemoteEntry>> {
        let key = self.normalized_key(remote_key)?;
        let url = self.build_url(&key, true)?;
        let (response, final_url) = self.request(
            "PROPFIND",
            url,
            &[
                ("Depth", "1"),
                ("Content-Type", "application/xml; charset=utf-8"),
            ],
            Some(PROPFIND_BODY.as_bytes().to_vec()),
        )?;
        if response.status != 207 && response.status != 200 {
            return Err(Self::map_status(response.status).unwrap_err());
        }
        let xml = std::str::from_utf8(&response.body).map_err(|_| {
            StorageError::protocol(
                "invalid_dav_xml",
                "WebDAV multistatus response is not UTF-8 XML",
            )
        })?;
        parse_multistatus(&self.base_url, &self.root_segments, &final_url, &key, xml)
    }

    /// Fetch HEAD metadata, including the ETag used by `put` preconditions.
    pub fn head(&self, remote_key: &str) -> StorageResult<WebDavHead> {
        let key = self.normalized_key(remote_key)?;
        let url = self.build_url(&key, false)?;
        let (response, _) = self.request("HEAD", url, &[], None)?;
        if response.status != 200 && response.status != 204 {
            return Err(Self::map_status(response.status).unwrap_err());
        }
        let content_length = response
            .header("content-length")
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(|text| {
                text.parse::<u64>().map_err(|_| {
                    StorageError::protocol(
                        "invalid_content_length",
                        "WebDAV HEAD returned an invalid Content-Length",
                    )
                })
            })
            .transpose()?;
        Ok(WebDavHead {
            content_length,
            etag: header_string(&response, "etag"),
            last_modified: header_string(&response, "last-modified"),
            content_type: header_string(&response, "content-type"),
        })
    }

    /// Download a complete WebDAV object. Intended for settings/user-state
    /// sync documents; audio playback uses the bounded [`crate::RangeReader`].
    pub fn get(&self, remote_key: &str) -> StorageResult<Vec<u8>> {
        let key = self.normalized_key(remote_key)?;
        let url = self.build_url(&key, false)?;
        let (response, _) = self.request("GET", url, &[], None)?;
        if response.status != 200 {
            return Err(Self::map_status(response.status).unwrap_err());
        }
        Ok(response.body)
    }

    /// Upload an object. Returns the ETag response header when supplied.
    pub fn put(
        &self,
        remote_key: &str,
        body: &[u8],
        content_type: &str,
        precondition: WebDavPrecondition<'_>,
    ) -> StorageResult<Option<String>> {
        let key = self.normalized_key(remote_key)?;
        if key.is_empty() {
            return Err(StorageError::invalid_config(
                "webdav_file_key_required",
                "WebDAV PUT requires a non-empty object key",
            ));
        }
        let url = self.build_url(&key, false)?;
        let mut headers: Vec<(&str, &str)> = vec![(
            "Content-Type",
            if content_type.trim().is_empty() {
                "application/octet-stream"
            } else {
                content_type
            },
        )];
        match precondition {
            WebDavPrecondition::None => {}
            WebDavPrecondition::IfMatch(etag) => headers.push(("If-Match", etag)),
            WebDavPrecondition::IfNoneMatchStar => headers.push(("If-None-Match", "*")),
        }
        let (response, _) = self.request("PUT", url, &headers, Some(body.to_vec()))?;
        if response.status == 412 {
            return Err(StorageError::protocol(
                "webdav_precondition_failed",
                "remote object changed before the conditional PUT",
            ));
        }
        if !matches!(response.status, 200 | 201 | 204) {
            return Err(Self::map_status(response.status).unwrap_err());
        }
        Ok(header_string(&response, "etag"))
    }

    /// Ensure the configured root path and optional relative collection exist
    /// by issuing percent-encoded `MKCOL` requests for each path prefix.
    pub fn mkcol(&self, remote_key: &str) -> StorageResult<()> {
        let key = self.normalized_key(remote_key)?;
        let mut all_segments = self.root_segments.clone();
        all_segments.extend(
            key.split('/')
                .filter(|segment| !segment.is_empty())
                .map(str::to_string),
        );
        if all_segments.is_empty() {
            return Ok(());
        }
        for len in 1..=all_segments.len() {
            let mut url = self.base_url.clone();
            {
                let mut segments = url.path_segments_mut().map_err(|_| {
                    StorageError::invalid_config(
                        "webdav_base_url_invalid",
                        "WebDAV base_url cannot have path segments",
                    )
                })?;
                segments.pop_if_empty();
                for segment in &all_segments[..len] {
                    segments.push(segment);
                }
                segments.push("");
            }
            let (response, _) = self.request("MKCOL", url, &[], None)?;
            if !matches!(response.status, 200 | 201 | 204 | 405) {
                return Err(Self::map_status(response.status).unwrap_err());
            }
        }
        Ok(())
    }

    /// Atomically move/rename a WebDAV object within this provider root.
    pub fn move_object(&self, from_key: &str, to_key: &str) -> StorageResult<()> {
        let from = self.normalized_key(from_key)?;
        let to = self.normalized_key(to_key)?;
        if from.is_empty() || to.is_empty() {
            return Err(StorageError::invalid_config(
                "webdav_file_key_required",
                "WebDAV MOVE requires non-empty source and destination keys",
            ));
        }
        let src_url = self.build_url(&from, false)?;
        let dst_url = self.build_url(&to, false)?;
        let (response, _) = self.request(
            "MOVE",
            src_url,
            &[("Destination", dst_url.as_str()), ("Overwrite", "T")],
            None,
        )?;
        if !matches!(response.status, 200 | 201 | 204) {
            return Err(Self::map_status(response.status).unwrap_err());
        }
        Ok(())
    }

    /// Delete a WebDAV object (treating HTTP 404 as already removed).
    pub fn delete(&self, remote_key: &str) -> StorageResult<()> {
        let key = self.normalized_key(remote_key)?;
        if key.is_empty() {
            return Err(StorageError::invalid_config(
                "webdav_file_key_required",
                "WebDAV DELETE requires a non-empty object key",
            ));
        }
        let url = self.build_url(&key, false)?;
        let (response, _) = self.request("DELETE", url, &[], None)?;
        if !matches!(response.status, 200 | 202 | 204 | 404) {
            return Err(Self::map_status(response.status).unwrap_err());
        }
        Ok(())
    }

    /// Build a resolved direct link for `RangeReader`.
    pub(crate) fn resolved_link(&self, remote_key: &str) -> StorageResult<ResolvedLink> {
        let key = self.normalized_key(remote_key)?;
        if key.is_empty() {
            return Err(StorageError::invalid_config(
                "webdav_file_key_required",
                "WebDAV playback requires a non-empty file key",
            ));
        }
        let url = self.build_url(&key, false)?;
        let mut link = ResolvedLink::from_url(url);
        if let Some(authorization) = &self.authorization {
            link = link.with_header("Authorization", authorization.as_str())?;
        }
        Ok(link)
    }
}

fn header_string(response: &crate::transport::HttpResponse, name: &str) -> Option<String> {
    response
        .header(name)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_string)
}

fn child_text(node: roxmltree::Node<'_, '_>, local_name: &str) -> Option<String> {
    node.children()
        .filter(|child| child.is_element() && child.tag_name().name() == local_name)
        .filter_map(|child| child.text())
        .map(|text| text.trim().to_string())
        .find(|text| !text.is_empty())
}

fn descendant_text(node: roxmltree::Node<'_, '_>, local_name: &str) -> Option<String> {
    node.descendants()
        .filter(|child| child.is_element() && child.tag_name().name() == local_name)
        .filter_map(|child| child.text())
        .map(|text| text.trim().to_string())
        .find(|text| !text.is_empty())
}

fn decoded_segments(url: &Url) -> Option<Vec<String>> {
    let mut segments = Vec::new();
    for encoded in url.path_segments()? {
        let decoded = percent_decode_str(encoded).decode_utf8().ok()?;
        let decoded = decoded.into_owned();
        if decoded == "." {
            continue;
        }
        if decoded == ".." {
            segments.pop()?;
        } else if !decoded.is_empty() {
            segments.push(decoded);
        }
    }
    Some(segments)
}

fn parse_multistatus(
    base_url: &Url,
    root_segments: &[String],
    request_url: &Url,
    parent_key: &str,
    xml: &str,
) -> StorageResult<Vec<RemoteEntry>> {
    let document = roxmltree::Document::parse(xml).map_err(|_| {
        StorageError::protocol(
            "invalid_dav_xml",
            "WebDAV server returned malformed multistatus XML",
        )
    })?;
    let mut root_prefix = decoded_segments(base_url).ok_or_else(|| {
        StorageError::invalid_config(
            "webdav_base_url_invalid",
            "WebDAV base path could not be decoded",
        )
    })?;
    root_prefix.extend(root_segments.iter().cloned());

    let mut entries = Vec::new();
    for response in document
        .descendants()
        .filter(|node| node.is_element() && node.tag_name().name() == "response")
    {
        let Some(href) = child_text(response, "href") else {
            continue;
        };
        let Ok(resolved) = request_url.join(&href) else {
            continue;
        };
        if resolved.origin() != base_url.origin() {
            // An absolute href on another origin is never part of this root.
            continue;
        }
        let Some(segments) = decoded_segments(&resolved) else {
            continue;
        };
        if segments.len() < root_prefix.len() || segments[..root_prefix.len()] != root_prefix[..] {
            // A href outside the configured WebDAV root is not part of this
            // provider instance.
            continue;
        }
        let tail = segments[root_prefix.len()..].join("/");
        let key = normalize_relative_key(&tail).unwrap_or_default();
        if key == parent_key {
            continue;
        }
        let is_dir = response
            .descendants()
            .any(|node| node.is_element() && node.tag_name().name() == "collection");
        let name = segments
            .last()
            .cloned()
            .or_else(|| descendant_text(response, "displayname"))
            .unwrap_or_else(|| key.clone());
        let size =
            descendant_text(response, "getcontentlength").and_then(|text| text.parse::<u64>().ok());
        let etag = descendant_text(response, "getetag");
        let content_type = descendant_text(response, "getcontenttype");
        let modified_ms = descendant_text(response, "getlastmodified")
            .and_then(|text| httpdate::parse_http_date(&text).ok())
            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|duration| duration.as_millis() as i64);
        let remote_path = if key.is_empty() {
            "/".into()
        } else {
            format!("/{key}")
        };
        if is_dir {
            entries.push(RemoteEntry::directory(key, remote_path, name, modified_ms));
        } else {
            entries.push(RemoteEntry {
                remote_key: key,
                remote_path,
                name,
                is_dir: false,
                size,
                modified_ms,
                etag,
                content_type,
                provider_file_id: None,
            });
        }
    }
    entries.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then_with(|| a.name.cmp(&b.name))
    });
    Ok(entries)
}

/// Resolver used by playback. WebDAV credentials are static per client; a 401
/// retry returns the same credentials and therefore still requires the user
/// to update the vault when the server rejects them.
pub(crate) struct WebDavResolver {
    pub(crate) client: Arc<WebDavClient>,
    pub(crate) remote_key: String,
}

impl crate::http_range::LinkResolver for WebDavResolver {
    fn resolve(&self, _reason: crate::http_range::RefreshReason) -> StorageResult<ResolvedLink> {
        self.client.resolved_link(&self.remote_key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::providers::test_support::{MockResponse, MockTransport};

    #[test]
    fn follows_same_origin_propfind_redirect_and_strips_auth_on_cross_origin_get() {
        let xml = r#"<?xml version="1.0" encoding="utf-8"?>
<d:multistatus xmlns:d="DAV:">
  <d:response>
    <d:href>/dav/</d:href>
    <d:propstat><d:prop><d:resourcetype><d:collection/></d:resourcetype></d:prop></d:propstat>
  </d:response>
  <d:response>
    <d:href>/dav/Music/</d:href>
    <d:propstat><d:prop><d:resourcetype><d:collection/></d:resourcetype></d:prop></d:propstat>
  </d:response>
</d:multistatus>"#;
        let transport = MockTransport::script(vec![
            (
                "PROPFIND http://nas.invalid/dav/",
                MockResponse::bytes(Vec::new(), "text/plain")
                    .with_status(301)
                    .with_header("Location", "http://nas.invalid/dav/"),
            ),
            (
                "PROPFIND http://nas.invalid/dav/",
                MockResponse::bytes(xml.as_bytes().to_vec(), "application/xml").with_status(207),
            ),
            (
                "GET http://nas.invalid/dav/song.flac",
                MockResponse::bytes(Vec::new(), "text/plain")
                    .with_status(302)
                    .with_header("Location", "https://cdn.other.invalid/signed/song.flac"),
            ),
            (
                "GET https://cdn.other.invalid/signed/song.flac",
                MockResponse::bytes(b"ok".to_vec(), "application/octet-stream").with_status(200),
            ),
        ]);
        let options = WebDavOptions {
            base_url: "http://nas.invalid/dav".into(),
            root_path: "/".into(),
            username: Some("alice".into()),
        };
        let secrets = BTreeMap::from([("password".into(), "secret".into())]);
        let client = WebDavClient::new(transport.clone(), &options, &secrets).unwrap();
        let entries = client.list("").unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].name, "Music");

        let body = client.get("song.flac").unwrap();
        assert_eq!(body, b"ok");
        let reqs = transport.requests();
        assert!(reqs[1].headers().iter().any(|(k, _)| k.eq_ignore_ascii_case("Authorization")));
        assert!(
            !reqs[3].headers().iter().any(|(k, _)| k.eq_ignore_ascii_case("Authorization")),
            "cross-origin GET redirect must strip Authorization header"
        );
    }

    #[test]
    fn mkcol_creates_nested_and_non_ascii_collections_and_move_delete_encode_paths() {
        let base = "http://nas.invalid/dav";
        let music = "%E9%9F%B3%E4%B9%90";
        let linxi = "%E8%81%86%E6%B1%90";
        let transport = MockTransport::script(vec![
            (
                format!("MKCOL {base}/{music}/"),
                MockResponse::bytes(Vec::new(), "text/plain").with_status(201),
            ),
            (
                format!("MKCOL {base}/{music}/{linxi}/"),
                MockResponse::bytes(Vec::new(), "text/plain").with_status(405),
            ),
            (
                format!("MKCOL {base}/{music}/{linxi}/sub/"),
                MockResponse::bytes(Vec::new(), "text/plain").with_status(201),
            ),
            (
                format!("MOVE {base}/{music}/{linxi}/a.json.tmp"),
                MockResponse::bytes(Vec::new(), "text/plain").with_status(204),
            ),
            (
                format!("DELETE {base}/{music}/{linxi}/a.json.tmp"),
                MockResponse::bytes(Vec::new(), "text/plain").with_status(404),
            ),
        ]);
        let options = WebDavOptions {
            base_url: base.into(),
            root_path: "/音乐/聆汐".into(),
            username: Some("alice".into()),
        };
        let secrets = BTreeMap::from([("password".into(), "secret".into())]);
        let client = WebDavClient::new(transport.clone(), &options, &secrets).unwrap();
        client.mkcol("sub").unwrap();
        client.move_object("a.json.tmp", "a.json").unwrap();
        client.delete("a.json.tmp").unwrap();

        let reqs = transport.requests();
        assert_eq!(reqs.len(), 5);
        assert!(reqs[3].headers().iter().any(|(k, v)| {
            k.eq_ignore_ascii_case("Destination")
                && v == &format!("{base}/{music}/{linxi}/a.json")
        }));
        assert!(reqs[3]
            .headers()
            .iter()
            .any(|(k, v)| k.eq_ignore_ascii_case("Overwrite") && v == "T"));
    }

    #[test]
    fn parse_multistatus_skips_empty_404_propstat_before_populated_200_propstat() {
        let xml = r#"<?xml version="1.0" encoding="utf-8"?>
<d:multistatus xmlns:d="DAV:">
  <d:response>
    <d:href>/dav/track.flac</d:href>
    <d:propstat>
      <d:prop><d:getcontentlength/><d:getetag/><d:getcontenttype/></d:prop>
      <d:status>HTTP/1.1 404 Not Found</d:status>
    </d:propstat>
    <d:propstat>
      <d:prop>
        <d:getcontentlength>12345</d:getcontentlength>
        <d:getetag>"abc-123"</d:getetag>
        <d:getcontenttype>audio/flac</d:getcontenttype>
      </d:prop>
      <d:status>HTTP/1.1 200 OK</d:status>
    </d:propstat>
  </d:response>
</d:multistatus>"#;
        let base_url = Url::parse("http://nas.invalid/dav/").unwrap();
        let entries = parse_multistatus(&base_url, &[], &base_url, "", xml).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].size, Some(12345));
        assert_eq!(entries[0].etag.as_deref(), Some("\"abc-123\""));
        assert_eq!(entries[0].content_type.as_deref(), Some("audio/flac"));
    }
}
