//! Quark cloud drive driver following OpenList `drivers/quark_uc`.
//!
//! Supports cookie-authenticated directory pagination using `/file/sort`,
//! rotating `__puus`/`__pus` cookies from `Set-Cookie`, and per-file download
//! URL resolution through `/file/download`. UC uses another API host and is
//! not a separate Sonora subtype.

use super::common::{
    config_str, config_u64, json_body, parse_json_response, safe_api_message, secret_value,
    update_cookie_from_headers, value_i64, value_string, value_u64,
};
use crate::error::{StorageError, StorageResult};
use crate::http_range::{LinkResolver, RefreshReason, ResolvedLink};
use crate::transport::{check_http_status, HttpRequest, HttpResponse, HttpTransport};
use crate::types::{decode_basic_html, join_display, RemoteEntry};
use parking_lot::Mutex;
use serde_json::{json, Value};
use sonora_core::ProviderConfig;
use std::collections::BTreeMap;
use std::sync::Arc;
use url::Url;
use zeroize::Zeroizing;

const DEFAULT_API: &str = "https://drive.quark.cn/1/clouddrive";
const DEFAULT_REFERER: &str = "https://pan.quark.cn";
const DEFAULT_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) quark-cloud-drive/2.5.20 Chrome/100.0.4896.160 Electron/18.3.5.4-b478491100 Safari/537.36 Channel/pckk_other_ch";

/// Quark public settings and endpoint overrides.
#[derive(Debug, Clone)]
pub struct QuarkConfig {
    pub api_base: String,
    pub referer: String,
    pub user_agent: String,
    pub page_size: u64,
    pub root_id: String,
}

impl Default for QuarkConfig {
    fn default() -> Self {
        Self {
            api_base: DEFAULT_API.into(),
            referer: DEFAULT_REFERER.into(),
            user_agent: DEFAULT_UA.into(),
            page_size: 100,
            root_id: "0".into(),
        }
    }
}

impl QuarkConfig {
    pub fn from_provider(provider: &ProviderConfig) -> Self {
        Self {
            api_base: config_str(provider, "api_base")
                .unwrap_or(DEFAULT_API)
                .to_string(),
            referer: config_str(provider, "referer")
                .unwrap_or(DEFAULT_REFERER)
                .to_string(),
            user_agent: config_str(provider, "user_agent")
                .unwrap_or(DEFAULT_UA)
                .to_string(),
            page_size: config_u64(provider, "page_size", 100).clamp(1, 1000),
            root_id: config_str(provider, "root_id").unwrap_or("0").to_string(),
        }
    }
}

/// Cookie-authenticated Quark API client.
pub struct QuarkClient {
    transport: Arc<dyn HttpTransport>,
    config: QuarkConfig,
    cookie: Mutex<Zeroizing<String>>,
    on_secret_update: Option<super::SecretUpdateCallback>,
}

impl std::fmt::Debug for QuarkClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("QuarkClient")
            .field("transport", &"<injected>")
            .field("config", &self.config)
            .field("cookie", &"<redacted>")
            .finish()
    }
}

fn endpoint_url(base: &str, pathname: &str) -> StorageResult<Url> {
    let joined = format!(
        "{}/{}",
        base.trim_end_matches('/'),
        pathname.trim_start_matches('/')
    );
    Url::parse(&joined).map_err(|_| {
        StorageError::invalid_config(
            "quark_endpoint_invalid",
            "Quark api_base is not a valid URL",
        )
    })
}

impl QuarkClient {
    pub fn new(
        transport: impl HttpTransport + 'static,
        config: QuarkConfig,
        secrets: &BTreeMap<String, String>,
    ) -> StorageResult<Self> {
        let cookie = secret_value(secrets, "cookie").ok_or_else(|| {
            StorageError::auth(
                "quark_cookie_missing",
                "provide the cookie exported from a signed-in Quark web session",
            )
        })?;
        Ok(Self {
            transport: Arc::new(transport),
            config,
            cookie: Mutex::new(cookie),
            on_secret_update: None,
        })
    }

    pub fn with_secret_callback(mut self, callback: super::SecretUpdateCallback) -> Self {
        self.on_secret_update = Some(callback);
        self
    }

    fn remember_cookies(&self, response: &HttpResponse) {
        let updated = {
            let mut cookie = self.cookie.lock();
            let before = cookie.to_string();
            update_cookie_from_headers(&mut cookie, response, &["__puus", "__pus"]);
            if cookie.as_str() != before {
                Some(cookie.to_string())
            } else {
                None
            }
        };
        if let (Some(new_cookie), Some(cb)) = (updated, &self.on_secret_update) {
            cb(BTreeMap::from([("cookie".to_string(), new_cookie)]));
        }
    }

    fn request(
        &self,
        method: &str,
        pathname: &str,
        query: &[(String, String)],
        body: Option<Value>,
    ) -> StorageResult<Value> {
        let mut url = endpoint_url(&self.config.api_base, pathname)?;
        {
            let mut pairs = url.query_pairs_mut();
            pairs.append_pair("pr", "ucpro").append_pair("fr", "pc");
            for (key, value) in query {
                pairs.append_pair(key, value);
            }
        }
        let cookie = self.cookie.lock().to_string();
        let mut request = HttpRequest::new(method, url)
            .header("Cookie", cookie)
            .header("Accept", "application/json, text/plain, */*")
            .header("Referer", self.config.referer.as_str())
            .header("User-Agent", self.config.user_agent.as_str());
        if let Some(body) = body {
            request = request
                .header("Content-Type", "application/json")
                .body(json_body(&body)?);
        }
        let response = self.transport.execute(request)?;
        check_http_status(response.status, "quark_auth_rejected")?;
        self.remember_cookies(&response);
        let payload = parse_json_response(&response, "quark_invalid_json")?;
        let code = value_i64(payload.get("code")).unwrap_or(-1);
        let status = value_i64(payload.get("status")).unwrap_or(response.status as i64);
        if code == 0 && status < 400 {
            return Ok(payload);
        }
        let message = safe_api_message(payload.get("message"), "Quark API request was rejected");
        if status == 401 || status == 403 || matches!(code, 401 | 31001 | 310_000) {
            return Err(StorageError::auth(
                "quark_auth_rejected",
                format!("Quark rejected the session ({message})"),
            ));
        }
        Err(StorageError::protocol(
            "quark_api_rejected",
            format!("Quark API rejected the request: {message} (code {code})"),
        ))
    }

    fn list_page(
        &self,
        parent: &str,
        page: u64,
        size: u64,
    ) -> StorageResult<(Vec<RemoteEntry>, u64)> {
        let query = vec![
            ("pdir_fid".into(), parent.to_string()),
            ("_size".into(), size.to_string()),
            ("_fetch_total".into(), "1".into()),
            ("fetch_all_file".into(), "1".into()),
            ("fetch_risk_file_name".into(), "1".into()),
            ("_page".into(), page.to_string()),
        ];
        let payload = self.request("GET", "/file/sort", &query, None)?;
        let total = value_u64(payload.pointer("/metadata/_total")).unwrap_or(0);
        let list = payload
            .pointer("/data/list")
            .and_then(Value::as_array)
            .ok_or_else(|| {
                StorageError::protocol(
                    "quark_list_shape",
                    "Quark list response has no data.list array",
                )
            })?;
        let mut entries = Vec::with_capacity(list.len());
        for file in list {
            let Some(fid) = value_string(file.get("fid")).filter(|id| !id.is_empty()) else {
                continue;
            };
            let name = decode_basic_html(&value_string(file.get("file_name")).unwrap_or_default());
            if name.is_empty() {
                continue;
            }
            let is_dir = !file.get("file").and_then(Value::as_bool).unwrap_or(false);
            let size = if is_dir {
                None
            } else {
                Some(value_u64(file.get("size")).unwrap_or(0))
            };
            let modified_ms = value_i64(file.get("updated_at"))
                .filter(|value| *value > 0)
                .or_else(|| value_i64(file.get("l_updated_at")).filter(|value| *value > 0));
            entries.push(RemoteEntry {
                remote_path: format!("/{name}"),
                remote_key: fid.clone(),
                name,
                is_dir,
                size,
                modified_ms,
                etag: None,
                content_type: None,
                provider_file_id: Some(fid),
            });
        }
        Ok((entries, total))
    }

    /// Paginated listing. `parent_key` is a Quark folder `fid` (`""` uses configured `root_id`, defaulting to `"0"`).
    pub fn list(&self, parent_key: &str, parent_path: &str) -> StorageResult<Vec<RemoteEntry>> {
        let parent = if !parent_key.is_empty() {
            parent_key
        } else if !self.config.root_id.trim().is_empty() {
            self.config.root_id.trim()
        } else {
            "0"
        };
        let size = self.config.page_size.max(1);
        let mut output = Vec::new();
        for page in 1u64..=10_000 {
            let (entries, total) = self.list_page(parent, page, size)?;
            let received = entries.len() as u64;
            for mut entry in entries {
                entry.remote_path = join_display(parent_path, &entry.name);
                output.push(entry);
            }
            if received == 0
                || (total > 0 && page.saturating_mul(size) >= total)
                || (total == 0 && received < size)
            {
                break;
            }
        }
        Ok(output)
    }

    pub fn check_connection(&self) -> StorageResult<usize> {
        let root = if self.config.root_id.trim().is_empty() {
            "0"
        } else {
            self.config.root_id.trim()
        };
        let (entries, _) = self.list_page(root, 1, 1)?;
        Ok(entries.len())
    }

    /// Resolve a file `fid` into a signed link plus required Cookie, Referer
    /// and Quark desktop User-Agent headers.
    pub fn download_link(&self, fid: &str) -> StorageResult<ResolvedLink> {
        if fid.trim().is_empty() {
            return Err(StorageError::invalid_config(
                "quark_fid_missing",
                "Quark playback requires the file fid returned by listing",
            ));
        }
        let payload = self.request("POST", "/file/download", &[], Some(json!({"fids":[fid]})))?;
        let raw_url = payload
            .pointer("/data/0/download_url")
            .and_then(Value::as_str)
            .filter(|url| !url.is_empty())
            .ok_or_else(|| {
                StorageError::protocol(
                    "quark_download_url_missing",
                    "Quark download response did not include data[0].download_url",
                )
            })?;
        let url = Url::parse(raw_url).map_err(|_| {
            StorageError::protocol(
                "quark_download_url_invalid",
                "Quark returned an invalid download URL",
            )
        })?;
        let cookie = self.cookie.lock().to_string();
        ResolvedLink::new(
            url,
            vec![
                ("Cookie".into(), cookie),
                ("Referer".into(), self.config.referer.clone()),
                ("User-Agent".into(), self.config.user_agent.clone()),
            ],
        )
    }
}

/// Provider-backed resolver used by `RangeReader`.
pub struct QuarkResolver {
    pub client: Arc<QuarkClient>,
    pub fid: String,
}

impl LinkResolver for QuarkResolver {
    fn resolve(&self, _reason: RefreshReason) -> StorageResult<ResolvedLink> {
        self.client.download_link(&self.fid)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::providers::test_support::{MockResponse, MockTransport};

    fn config() -> QuarkConfig {
        QuarkConfig {
            api_base: "http://fixture.invalid/1/clouddrive".into(),
            referer: "http://pan.fixture.invalid".into(),
            user_agent: "QuarkFixtureUA".into(),
            page_size: 2,
            root_id: "0".into(),
        }
    }

    fn secrets() -> BTreeMap<String, String> {
        BTreeMap::from([("cookie".to_string(), "__puus=old; foo=bar".to_string())])
    }

    #[test]
    fn lists_with_pagination_and_unescapes_names() {
        let base = "http://fixture.invalid/1/clouddrive/file/sort?pr=ucpro&fr=pc&pdir_fid=0&_size=2&_fetch_total=1&fetch_all_file=1&fetch_risk_file_name=1&_page=";
        let transport = MockTransport::script(vec![
            (
                format!("{base}1"),
                MockResponse::json(json!({
                    "status": 200, "code": 0,
                    "metadata": {"_total": 3},
                    "data": {"list": [
                        {"fid":"d1","file_name":"Albums","file":false,"size":0},
                        {"fid":"f1","file_name":"A &amp; B.flac","file":true,"size":123,"updated_at":1700000000000u64}
                    ]}
                }))
                .with_header("Set-Cookie", "__puus=new; Path=/; HttpOnly"),
            ),
            (
                format!("{base}2"),
                MockResponse::json(json!({
                    "status": 200, "code": 0,
                    "metadata": {"_total": 3},
                    "data": {"list": [{"fid":"f2","file_name":"C.mp3","file":true,"size":9,"l_updated_at":1700000001000u64}]}
                })),
            ),
        ]);
        let client = QuarkClient::new(transport.clone(), config(), &secrets()).unwrap();
        let entries = client.list("0", "/").unwrap();
        assert_eq!(entries.len(), 3);
        assert!(entries[0].is_dir);
        assert_eq!(entries[1].name, "A & B.flac");
        assert_eq!(entries[1].remote_key, "f1");
        assert_eq!(entries[1].size, Some(123));
        assert_eq!(entries[1].remote_path, "/A & B.flac");
        assert_eq!(entries[2].remote_key, "f2");
        let requests = transport.requests();
        assert_eq!(requests.len(), 2);
        let cookie_header = |request: &HttpRequest| {
            request
                .headers()
                .iter()
                .find(|(k, _)| k == "Cookie")
                .unwrap()
                .1
                .clone()
        };
        assert_eq!(cookie_header(&requests[0]), "__puus=old; foo=bar");
        assert_eq!(cookie_header(&requests[1]), "__puus=new; foo=bar");
        assert_eq!(
            requests[0]
                .headers()
                .iter()
                .find(|(k, _)| k == "Referer")
                .unwrap()
                .1,
            "http://pan.fixture.invalid"
        );
        assert_eq!(
            requests[0]
                .headers()
                .iter()
                .find(|(k, _)| k == "User-Agent")
                .unwrap()
                .1,
            "QuarkFixtureUA"
        );
        assert!(!format!("{client:?}").contains("__puus=old"));
    }

    #[test]
    fn resolves_download_with_cookie_referer_and_user_agent() {
        let transport = MockTransport::script(vec![(
            "POST http://fixture.invalid/1/clouddrive/file/download?pr=ucpro&fr=pc".to_string(),
            MockResponse::json(json!({
                "status": 200, "code": 0,
                "data": [{"download_url": "https://cdn.fixture.invalid/song.flac?signature=secret"}]
            }))
            .with_header("Set-Cookie", "__puus=rotated; Path=/"),
        )]);
        let client = QuarkClient::new(transport.clone(), config(), &secrets()).unwrap();
        let link = client.download_link("f1").unwrap();
        assert_eq!(
            link.url().as_str(),
            "https://cdn.fixture.invalid/song.flac?signature=secret"
        );
        assert_eq!(
            link.headers().get("Cookie").unwrap(),
            "__puus=rotated; foo=bar"
        );
        assert_eq!(
            link.headers().get("Referer").unwrap(),
            "http://pan.fixture.invalid"
        );
        assert_eq!(link.headers().get("User-Agent").unwrap(), "QuarkFixtureUA");
        let request = &transport.requests()[0];
        assert_eq!(request.method(), "POST");
        let body: Value = serde_json::from_slice(request.body_bytes().unwrap()).unwrap();
        assert_eq!(body, json!({"fids":["f1"]}));
        let debug = format!("{link:?}");
        assert!(!debug.contains("secret"));
        assert!(!debug.contains("rotated"));
    }

    #[test]
    fn missing_cookie_is_typed_auth_required() {
        let client = QuarkClient::new(MockTransport::empty(), config(), &BTreeMap::new());
        let error = client.unwrap_err();
        assert_eq!(error.code(), "quark_cookie_missing");
        assert!(error.auth_required());
    }

    #[test]
    fn list_continues_paginating_when_total_is_omitted() {
        let base = "http://fixture.invalid/1/clouddrive/file/sort?pr=ucpro&fr=pc&pdir_fid=0&_size=2&_fetch_total=1&fetch_all_file=1&fetch_risk_file_name=1&_page=";
        let transport = MockTransport::script(vec![
            (
                format!("{base}1"),
                MockResponse::json(json!({
                    "status": 200, "code": 0,
                    "data": {"list": [
                        {"fid":"f1","file_name":"One.flac","file":true,"size":10},
                        {"fid":"f2","file_name":"Two.flac","file":true,"size":20}
                    ]}
                })),
            ),
            (
                format!("{base}2"),
                MockResponse::json(json!({
                    "status": 200, "code": 0,
                    "data": {"list": [
                        {"fid":"f3","file_name":"Three.flac","file":true,"size":30}
                    ]}
                })),
            ),
        ]);
        let client = QuarkClient::new(transport.clone(), config(), &secrets()).unwrap();
        let entries = client.list("0", "/").unwrap();
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[2].remote_key, "f3");
        assert_eq!(transport.requests().len(), 2);
    }
}
