//! Google Drive v3 driver with refresh-token OAuth and media Range playback.
//!
//! References OpenList `drivers/google_drive` for token refresh, file-list
//! fields and pagination. The access token is kept in memory only; a rejected
//! token is refreshed once and retried. Service-account JWT signing is not
//! implemented (use an OAuth client + refresh token).

use super::common::{config_str, parse_json_response, safe_api_message, secret_value, value_u64};
use crate::error::{StorageError, StorageResult};
use crate::http_range::{LinkResolver, RefreshReason, ResolvedLink};
use crate::transport::{check_http_status, HttpRequest, HttpTransport};
use crate::types::{join_display, parse_utc_rfc3339_ms, RemoteEntry};
use parking_lot::Mutex;
use serde_json::Value;
use sonora_core::ProviderConfig;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};
use url::Url;
use zeroize::Zeroizing;

const DEFAULT_TOKEN_URL: &str = "https://www.googleapis.com/oauth2/v4/token";
const DEFAULT_DRIVE_API: &str = "https://www.googleapis.com/drive/v3";
const FOLDER_MIME: &str = "application/vnd.google-apps.folder";
const SHORTCUT_MIME: &str = "application/vnd.google-apps.shortcut";
const LIST_FIELDS: &str = "nextPageToken,files(id,name,mimeType,size,modifiedTime,createdTime,md5Checksum,sha1Checksum,thumbnailLink,shortcutDetails)";

/// Google Drive non-secret configuration.
#[derive(Debug, Clone)]
pub struct GoogleDriveConfig {
    pub client_id: String,
    pub root_id: String,
    pub order_by: Option<String>,
    pub order_direction: String,
    pub token_url: String,
    pub drive_api_base: String,
}

impl Default for GoogleDriveConfig {
    fn default() -> Self {
        Self {
            client_id: String::new(),
            root_id: "root".into(),
            order_by: None,
            order_direction: "desc".into(),
            token_url: DEFAULT_TOKEN_URL.into(),
            drive_api_base: DEFAULT_DRIVE_API.into(),
        }
    }
}

impl GoogleDriveConfig {
    pub fn from_provider(provider: &ProviderConfig) -> Self {
        Self {
            client_id: config_str(provider, "client_id").unwrap_or("").to_string(),
            root_id: config_str(provider, "root_id")
                .unwrap_or("root")
                .to_string(),
            order_by: config_str(provider, "order_by").map(str::to_string),
            order_direction: config_str(provider, "order_direction")
                .unwrap_or("desc")
                .to_ascii_lowercase(),
            token_url: config_str(provider, "token_url")
                .unwrap_or(DEFAULT_TOKEN_URL)
                .to_string(),
            drive_api_base: config_str(provider, "drive_api_base")
                .unwrap_or(DEFAULT_DRIVE_API)
                .to_string(),
        }
    }
}

struct TokenState {
    access: Zeroizing<String>,
    expires_at: Option<Instant>,
}

impl TokenState {
    fn is_fresh(&self) -> bool {
        self.expires_at.is_none_or(|expiry| Instant::now() < expiry)
    }
}

/// OAuth-authenticated Drive API client. No token is ever displayed by Debug.
pub struct GoogleDriveClient {
    transport: Arc<dyn HttpTransport>,
    config: GoogleDriveConfig,
    client_secret: Option<Zeroizing<String>>,
    refresh_token: Option<Zeroizing<String>>,
    token: Mutex<Option<TokenState>>,
    on_secret_update: Option<super::SecretUpdateCallback>,
}

impl std::fmt::Debug for GoogleDriveClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GoogleDriveClient")
            .field("transport", &"<injected>")
            .field("config", &self.config)
            .field("has_client_secret", &self.client_secret.is_some())
            .field("has_refresh_token", &self.refresh_token.is_some())
            .field("has_cached_access_token", &self.token.lock().is_some())
            .finish()
    }
}

fn endpoint_url(base: &str, resource: &str) -> StorageResult<Url> {
    let trimmed = base.trim_end_matches('/');
    let joined = if resource.is_empty() {
        trimmed.to_string()
    } else {
        format!("{trimmed}/{}", resource.trim_start_matches('/'))
    };
    Url::parse(&joined).map_err(|_| {
        StorageError::invalid_config(
            "google_endpoint_invalid",
            "Google endpoint override is not a valid URL",
        )
    })
}

fn escape_drive_query_literal(value: &str) -> String {
    value.replace('\\', "\\\\").replace('\'', "\\'")
}

impl GoogleDriveClient {
    pub fn new(
        transport: impl HttpTransport + 'static,
        config: GoogleDriveConfig,
        secrets: &BTreeMap<String, String>,
    ) -> StorageResult<Self> {
        let client_secret = secret_value(secrets, "client_secret");
        let refresh_token = secret_value(secrets, "refresh_token");
        let initial_access = secret_value(secrets, "access_token");
        let can_refresh = !config.client_id.trim().is_empty()
            && client_secret.is_some()
            && refresh_token.is_some();
        if initial_access.is_none() && !can_refresh {
            return Err(StorageError::auth(
                "google_drive_missing_credentials",
                "provide an access_token, or client_id + client_secret + refresh_token",
            ));
        }
        let token = initial_access.map(|access| TokenState {
            access,
            expires_at: None,
        });
        Ok(Self {
            transport: Arc::new(transport),
            config,
            client_secret,
            refresh_token,
            token: Mutex::new(token),
            on_secret_update: None,
        })
    }

    pub fn with_secret_callback(mut self, callback: super::SecretUpdateCallback) -> Self {
        self.on_secret_update = Some(callback);
        self
    }

    fn refresh_locked(&self) -> StorageResult<TokenState> {
        let client_id = self.config.client_id.trim();
        let client_secret = self.client_secret.as_ref().ok_or_else(|| {
            StorageError::auth(
                "google_refresh_credentials_missing",
                "OAuth refresh needs client_id, client_secret and refresh_token",
            )
        })?;
        let refresh_token = self.refresh_token.as_ref().ok_or_else(|| {
            StorageError::auth(
                "google_refresh_credentials_missing",
                "OAuth refresh needs client_id, client_secret and refresh_token",
            )
        })?;
        if client_id.is_empty() {
            return Err(StorageError::auth(
                "google_refresh_credentials_missing",
                "OAuth refresh needs a non-empty client_id",
            ));
        }
        let url = Url::parse(&self.config.token_url).map_err(|_| {
            StorageError::invalid_config(
                "google_token_url_invalid",
                "OAuth token_url is not a valid URL",
            )
        })?;
        let form = Zeroizing::new(
            url::form_urlencoded::Serializer::new(String::new())
                .append_pair("client_id", client_id)
                .append_pair("client_secret", client_secret.as_str())
                .append_pair("refresh_token", refresh_token.as_str())
                .append_pair("grant_type", "refresh_token")
                .finish(),
        );
        let request = HttpRequest::new("POST", url)
            .header("Content-Type", "application/x-www-form-urlencoded")
            .header("Accept", "application/json")
            .body(form.as_bytes().to_vec());
        let response = self.transport.execute(request)?;
        let payload: Option<Value> = serde_json::from_slice(&response.body).ok();
        if !(200..300).contains(&response.status) {
            let error = safe_api_message(
                payload
                    .as_ref()
                    .and_then(|p| p.get("error").or_else(|| p.get("error_description"))),
                "OAuth refresh was rejected",
            );
            if matches!(response.status, 400 | 401 | 403) {
                return Err(StorageError::auth(
                    "google_oauth_refresh_failed",
                    format!("Google OAuth refresh was rejected ({error})"),
                ));
            }
            check_http_status(response.status, "google_oauth_refresh_failed")?;
            return Err(StorageError::protocol(
                "google_oauth_refresh_failed",
                format!("Google OAuth refresh failed ({error})"),
            ));
        }
        let payload = payload.ok_or_else(|| {
            StorageError::protocol(
                "google_oauth_invalid_json",
                "remote service returned invalid JSON",
            )
        })?;
        let access = payload
            .get("access_token")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| {
                StorageError::auth(
                    "google_oauth_access_token_missing",
                    "Google OAuth response did not contain an access_token",
                )
            })?;
        let expires_in = value_u64(payload.get("expires_in")).unwrap_or(3600).max(1);
        // Renew a little before the server's nominal expiry to avoid a race.
        let safety = (expires_in / 20).min(60);
        let lifetime = Duration::from_secs(expires_in.saturating_sub(safety));
        Ok(TokenState {
            access: Zeroizing::new(access.to_string()),
            expires_at: Some(Instant::now() + lifetime),
        })
    }

    fn access_token(&self, force_refresh: bool) -> StorageResult<Zeroizing<String>> {
        let mut refreshed_token = None;
        let result = {
            let mut guard = self.token.lock();
            let needs_refresh = force_refresh || !guard.as_ref().is_some_and(|state| state.is_fresh());
            if needs_refresh {
                match self.refresh_locked() {
                    Ok(state) => {
                        refreshed_token = Some(state.access.to_string());
                        *guard = Some(state);
                    }
                    Err(error) => {
                        if force_refresh {
                            *guard = None;
                        }
                        return Err(error);
                    }
                }
            }
            guard
                .as_ref()
                .map(|state| Zeroizing::new(state.access.to_string()))
                .ok_or_else(|| {
                    StorageError::auth(
                        "google_access_token_missing",
                        "no usable Google access token is available",
                    )
                })
        };
        if let (Some(tok), Some(cb)) = (refreshed_token, &self.on_secret_update) {
            cb(BTreeMap::from([("access_token".to_string(), tok)]));
        }
        result
    }

    fn api_get(&self, url: Url) -> StorageResult<Value> {
        let mut refreshed_for_401 = false;
        loop {
            let token = self.access_token(false)?;
            let request = HttpRequest::new("GET", url.clone())
                .header("Authorization", format!("Bearer {}", token.as_str()))
                .header("Accept", "application/json");
            let response = self.transport.execute(request)?;
            if response.status == 401 && !refreshed_for_401 {
                // Force a refresh and retry once. If refresh credentials are
                // missing this returns the typed auth error directly.
                self.access_token(true)?;
                refreshed_for_401 = true;
                continue;
            }
            check_http_status(response.status, "google_drive_auth_rejected")?;
            let payload = parse_json_response(&response, "google_drive_invalid_json")?;
            if let Some(code) = value_u64(payload.pointer("/error/code")) {
                let message =
                    safe_api_message(payload.pointer("/error/message"), "Google Drive API error");
                if code == 401 {
                    return Err(StorageError::auth(
                        "google_drive_auth_rejected",
                        format!("Google Drive rejected the token ({message})"),
                    ));
                }
                return Err(StorageError::protocol(
                    format!("google_drive_api_{code}"),
                    format!("Google Drive API rejected the request: {message}"),
                ));
            }
            return Ok(payload);
        }
    }

    fn list_page(
        &self,
        parent: &str,
        page_token: &str,
        page_size: u64,
    ) -> StorageResult<(Vec<RemoteEntry>, String)> {
        let mut url = endpoint_url(&self.config.drive_api_base, "files")?;
        let order = match &self.config.order_by {
            Some(order_by) if !order_by.trim().is_empty() => {
                format!("{} {}", order_by.trim(), self.config.order_direction)
            }
            _ => "folder,name,modifiedTime desc".to_string(),
        };
        {
            let mut query = url.query_pairs_mut();
            query
                .append_pair("orderBy", &order)
                .append_pair("fields", LIST_FIELDS)
                .append_pair("pageSize", &page_size.to_string())
                .append_pair(
                    "q",
                    &format!(
                        "'{}' in parents and trashed = false",
                        escape_drive_query_literal(parent)
                    ),
                )
                .append_pair("includeItemsFromAllDrives", "true")
                .append_pair("supportsAllDrives", "true");
            if !page_token.is_empty() {
                query.append_pair("pageToken", page_token);
            }
        }
        let payload = self.api_get(url)?;
        let next = payload
            .get("nextPageToken")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let files = payload
            .get("files")
            .and_then(Value::as_array)
            .ok_or_else(|| {
                StorageError::protocol(
                    "google_drive_list_shape",
                    "Google Drive list response has no files array",
                )
            })?;
        let mut entries = Vec::with_capacity(files.len());
        for file in files {
            let Some(original_id) = file
                .get("id")
                .and_then(Value::as_str)
                .filter(|id| !id.is_empty())
            else {
                continue;
            };
            let name = file
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            if name.is_empty() {
                continue;
            }
            let mime = file.get("mimeType").and_then(Value::as_str).unwrap_or("");
            let target_id = file
                .pointer("/shortcutDetails/targetId")
                .and_then(Value::as_str);
            let target_mime = file
                .pointer("/shortcutDetails/targetMimeType")
                .and_then(Value::as_str);
            let is_shortcut = mime == SHORTCUT_MIME;
            let remote_key = if is_shortcut {
                target_id.filter(|id| !id.is_empty()).unwrap_or(original_id)
            } else {
                original_id
            }
            .to_string();
            let is_dir = if is_shortcut {
                target_mime == Some(FOLDER_MIME)
            } else {
                mime == FOLDER_MIME
            };
            let size = if is_dir {
                None
            } else {
                file.get("size").and_then(|value| value_u64(Some(value)))
            };
            let modified_ms = file
                .get("modifiedTime")
                .and_then(Value::as_str)
                .and_then(parse_utc_rfc3339_ms);
            let etag = file
                .get("md5Checksum")
                .and_then(Value::as_str)
                .or_else(|| file.get("sha1Checksum").and_then(Value::as_str))
                .map(str::to_string);
            entries.push(RemoteEntry {
                remote_path: format!("/{name}"),
                remote_key,
                name,
                is_dir,
                size,
                modified_ms,
                etag,
                content_type: Some(mime.to_string()).filter(|value| !value.is_empty()),
                provider_file_id: Some(original_id.to_string()),
            });
        }
        Ok((entries, next))
    }

    /// Paginated listing. `parent_key` is a Drive folder ID, or empty/root.
    pub fn list(&self, parent_key: &str, parent_path: &str) -> StorageResult<Vec<RemoteEntry>> {
        let parent = if parent_key.is_empty() || parent_key == "/" {
            if self.config.root_id.trim().is_empty() {
                "root"
            } else {
                self.config.root_id.as_str()
            }
        } else {
            parent_key
        };
        let mut token = String::new();
        let mut seen_tokens = std::collections::BTreeSet::new();
        let mut output = Vec::new();
        for _ in 0..10_000u32 {
            let (entries, next) = self.list_page(parent, &token, 1000)?;
            for mut entry in entries {
                entry.remote_path = join_display(parent_path, &entry.name);
                output.push(entry);
            }
            if next.is_empty() {
                break;
            }
            if !seen_tokens.insert(next.clone()) {
                return Err(StorageError::protocol(
                    "google_drive_page_token_repeated",
                    "Google Drive repeated a pagination token",
                ));
            }
            token = next;
        }
        Ok(output)
    }

    /// Health check refreshes (if needed) and requests one root entry.
    pub fn check_connection(&self) -> StorageResult<usize> {
        let parent = if self.config.root_id.trim().is_empty() {
            "root"
        } else {
            self.config.root_id.as_str()
        };
        let (entries, _) = self.list_page(parent, "", 1)?;
        Ok(entries.len())
    }

    /// Resolve a Drive file ID into an authenticated media URL.
    pub fn download_link(&self, file_id: &str, force_refresh: bool) -> StorageResult<ResolvedLink> {
        if file_id.trim().is_empty() {
            return Err(StorageError::invalid_config(
                "google_drive_file_id_missing",
                "Google Drive playback requires a file ID returned by listing",
            ));
        }
        let mut url = endpoint_url(&self.config.drive_api_base, "files")?;
        url.path_segments_mut()
            .map_err(|_| {
                StorageError::invalid_config(
                    "google_endpoint_invalid",
                    "Google Drive API base cannot take path segments",
                )
            })?
            .push(file_id);
        url.query_pairs_mut()
            .append_pair("alt", "media")
            .append_pair("acknowledgeAbuse", "true")
            .append_pair("includeItemsFromAllDrives", "true")
            .append_pair("supportsAllDrives", "true");
        let token = self.access_token(force_refresh)?;
        ResolvedLink::new(
            url,
            vec![("Authorization".into(), format!("Bearer {}", token.as_str()))],
        )
    }
}

/// Provider-backed resolver used by `RangeReader`.
pub struct GoogleDriveResolver {
    pub client: Arc<GoogleDriveClient>,
    pub file_id: String,
}

impl LinkResolver for GoogleDriveResolver {
    fn resolve(&self, reason: RefreshReason) -> StorageResult<ResolvedLink> {
        let force_refresh = matches!(reason, RefreshReason::Rejected | RefreshReason::Reopen);
        self.client.download_link(&self.file_id, force_refresh)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::providers::test_support::{MockResponse, MockTransport};
    use serde_json::json;

    fn config() -> GoogleDriveConfig {
        GoogleDriveConfig {
            client_id: "cid.apps.googleusercontent.com".into(),
            root_id: "root".into(),
            order_by: None,
            order_direction: "desc".into(),
            token_url: "http://fixture.invalid/oauth/token".into(),
            drive_api_base: "http://fixture.invalid/drive/v3".into(),
        }
    }

    fn secrets() -> BTreeMap<String, String> {
        BTreeMap::from([
            ("client_secret".into(), "shh-client-secret".into()),
            ("refresh_token".into(), "shh-refresh".into()),
        ])
    }

    #[test]
    fn refreshes_token_lists_paginated_files_and_resolves_shortcuts() {
        let mut page2 = String::from("http://fixture.invalid/drive/v3/files?orderBy=folder%2Cname%2CmodifiedTime+desc&fields=");
        page2.push_str("nextPageToken%2Cfiles%28id%2Cname%2CmimeType%2Csize%2CmodifiedTime%2CcreatedTime%2Cmd5Checksum%2Csha1Checksum%2CthumbnailLink%2CshortcutDetails%29");
        page2.push_str("&pageSize=1000&q=%27root%27+in+parents+and+trashed+%3D+false&includeItemsFromAllDrives=true&supportsAllDrives=true&pageToken=next%2Ftoken");
        let page1 = page2.replace("&pageToken=next%2Ftoken", "");
        let transport = MockTransport::script(vec![
            (
                "POST http://fixture.invalid/oauth/token".to_string(),
                MockResponse::json(
                    json!({"access_token":"tok-one","expires_in":3600,"token_type":"Bearer"}),
                ),
            ),
            (
                page1,
                MockResponse::json(json!({
                    "nextPageToken": "next/token",
                    "files": [
                        {"id":"folder1","name":"Music's","mimeType":FOLDER_MIME},
                        {"id":"file1","name":"01.flac","mimeType":"audio/flac","size":"1234","modifiedTime":"2024-02-29T12:34:56.789Z","md5Checksum":"md5-1"}
                    ]
                })),
            ),
            (
                page2,
                MockResponse::json(json!({
                    "files": [
                        {"id":"shortcut1","name":"Alias.flac","mimeType":SHORTCUT_MIME,"shortcutDetails":{"targetId":"target1","targetMimeType":"audio/flac"}}
                    ]
                })),
            ),
        ]);
        let client = GoogleDriveClient::new(transport.clone(), config(), &secrets()).unwrap();
        let entries = client.list("root", "/Inbox").unwrap();
        assert_eq!(entries.len(), 3);
        assert!(entries[0].is_dir);
        assert_eq!(entries[0].remote_key, "folder1");
        assert_eq!(entries[0].remote_path, "/Inbox/Music's");
        assert_eq!(entries[1].size, Some(1234));
        assert_eq!(entries[1].modified_ms, Some(1_709_210_096_789));
        assert_eq!(entries[1].etag.as_deref(), Some("md5-1"));
        assert_eq!(entries[2].remote_key, "target1");
        assert_eq!(entries[2].provider_file_id.as_deref(), Some("shortcut1"));
        assert!(!entries[2].is_dir);
        let requests = transport.requests();
        assert_eq!(requests.len(), 3);
        let form = std::str::from_utf8(requests[0].body_bytes().unwrap()).unwrap();
        assert!(form.contains("grant_type=refresh_token"));
        assert!(form.contains("client_id=cid.apps.googleusercontent.com"));
        assert!(form.contains("refresh_token=shh-refresh"));
        assert_eq!(
            requests[1]
                .headers()
                .iter()
                .find(|(k, _)| k == "Authorization")
                .unwrap()
                .1,
            "Bearer tok-one"
        );
        assert!(requests[2]
            .url()
            .query()
            .unwrap()
            .contains("pageToken=next%2Ftoken"));
        let debug = format!("{client:?}");
        assert!(!debug.contains("tok-one"));
        assert!(!debug.contains("shh-refresh"));
        assert!(!debug.contains("shh-client-secret"));
    }

    #[test]
    fn rejected_access_token_is_refreshed_once_and_retried() {
        let files_url = "http://fixture.invalid/drive/v3/files?orderBy=folder%2Cname%2CmodifiedTime+desc&fields=nextPageToken%2Cfiles%28id%2Cname%2CmimeType%2Csize%2CmodifiedTime%2CcreatedTime%2Cmd5Checksum%2Csha1Checksum%2CthumbnailLink%2CshortcutDetails%29&pageSize=1&q=%27root%27+in+parents+and+trashed+%3D+false&includeItemsFromAllDrives=true&supportsAllDrives=true";
        let transport = MockTransport::script(vec![
            (
                "POST http://fixture.invalid/oauth/token".to_string(),
                MockResponse::json(json!({"access_token":"tok-one","expires_in":3600})),
            ),
            (
                files_url.to_string(),
                MockResponse::json(json!({"error":{"code":401,"message":"expired"}}))
                    .with_status(401),
            ),
            (
                "POST http://fixture.invalid/oauth/token".to_string(),
                MockResponse::json(json!({"access_token":"tok-two","expires_in":3600})),
            ),
            (
                files_url.to_string(),
                MockResponse::json(json!({"files":[]})),
            ),
        ]);
        let client = GoogleDriveClient::new(transport.clone(), config(), &secrets()).unwrap();
        assert_eq!(client.check_connection().unwrap(), 0);
        assert_eq!(transport.requests().len(), 4);
        assert_eq!(
            transport.requests()[3]
                .headers()
                .iter()
                .find(|(k, _)| k == "Authorization")
                .unwrap()
                .1,
            "Bearer tok-two"
        );
    }

    #[test]
    fn refresh_failure_is_auth_required_and_debug_is_safe() {
        let transport = MockTransport::script(vec![(
            "POST http://fixture.invalid/oauth/token".to_string(),
            MockResponse::json(
                json!({"error":"invalid_grant","error_description":"bad refresh token"}),
            )
            .with_status(400),
        )]);
        let client = GoogleDriveClient::new(transport, config(), &secrets()).unwrap();
        let err = client.check_connection().unwrap_err();
        assert_eq!(err.code(), "google_oauth_refresh_failed");
        assert!(err.auth_required());
        let text = format!("{err:?}");
        assert!(!text.contains("shh-refresh"));
        assert!(!text.contains("shh-client-secret"));
    }

    #[test]
    fn download_link_contains_bearer_and_escaped_file_id() {
        let transport = MockTransport::script(vec![(
            "POST http://fixture.invalid/oauth/token".to_string(),
            MockResponse::json(json!({"access_token":"tok-media","expires_in":3600})),
        )]);
        let client = GoogleDriveClient::new(transport.clone(), config(), &secrets()).unwrap();
        let link = client.download_link("file/a b", false).unwrap();
        assert_eq!(link.url().as_str(), "http://fixture.invalid/drive/v3/files/file%2Fa%20b?alt=media&acknowledgeAbuse=true&includeItemsFromAllDrives=true&supportsAllDrives=true");
        assert_eq!(
            link.headers().get("Authorization").unwrap(),
            "Bearer tok-media"
        );
        assert!(!format!("{link:?}").contains("tok-media"));
        assert!(!format!("{link:?}").contains("acknowledgeAbuse"));
    }

    #[test]
    fn refresh_handles_non_json_503_as_transient_and_401_as_auth() {
        let t503 = MockTransport::script(vec![(
            "POST http://fixture.invalid/oauth/token".to_string(),
            MockResponse::bytes(b"<html>Service Unavailable</html>".to_vec(), "text/html")
                .with_status(503),
        )]);
        let c503 = GoogleDriveClient::new(t503, config(), &secrets()).unwrap();
        let err503 = c503.check_connection().unwrap_err();
        assert_eq!(err503.code(), "http_status_503");
        assert!(!err503.auth_required());

        let t401 = MockTransport::script(vec![(
            "POST http://fixture.invalid/oauth/token".to_string(),
            MockResponse::bytes(Vec::new(), "text/plain").with_status(401),
        )]);
        let c401 = GoogleDriveClient::new(t401, config(), &secrets()).unwrap();
        let err401 = c401.check_connection().unwrap_err();
        assert_eq!(err401.code(), "google_oauth_refresh_failed");
        assert!(err401.auth_required());
    }
}
