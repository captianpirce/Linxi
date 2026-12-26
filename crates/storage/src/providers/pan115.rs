//! 115 cloud driver based on OpenList's `drivers/115` and the protocol of its
//! `SheltonZhu/115driver` dependency.
//!
//! Implemented: cookie import, qrcode-token-to-cookie exchange, paginated
//! directory listing, encrypted PickCode download-link resolution, request
//! pacing and signed-link refresh. Login is deliberately not persisted by this
//! crate: a qrcode token exchanged here yields a cookie that the caller may
//! place in the vault through `CredentialVault`.

use super::common::{
    apply_all_response_cookies, config_f64, config_str, config_u64, parse_json_response,
    safe_api_message, secret_value, shared_rate_limiter, value_i64, value_string, value_u64,
    RateLimiter,
};
use super::m115;
use crate::error::{StorageError, StorageResult};
use crate::http_range::{LinkResolver, RefreshReason, ResolvedLink};
use crate::transport::{check_http_status, HttpRequest, HttpTransport};
use crate::types::{decode_basic_html, join_display, RemoteEntry};
use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine as _;
use parking_lot::Mutex;
use serde_json::{json, Value};
use sonora_core::ProviderConfig;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use url::Url;
use zeroize::Zeroizing;

pub(crate) const DEFAULT_USER_AGENT: &str = "Mozilla/5.0 115Browser/27.0.5.7";
const QR_APPS: [&str; 7] = [
    "web",
    "android",
    "ios",
    "tv",
    "alipaymini",
    "wechatmini",
    "qandroid",
];

/// Endpoint overrides for local protocol fixtures or future upstream moves.
#[derive(Debug, Clone)]
pub struct Pan115Endpoints {
    pub web_api: String,
    pub passport_api: String,
    pub pro_api: String,
    pub qr_api: String,
}

impl Default for Pan115Endpoints {
    fn default() -> Self {
        Self {
            web_api: "https://webapi.115.com".into(),
            passport_api: "https://passportapi.115.com".into(),
            pro_api: "https://proapi.115.com".into(),
            qr_api: "https://qrcodeapi.115.com".into(),
        }
    }
}

/// Active QR login token returned by `qrcodeapi.115.com` (same flow as qmediasync / 115driver).
#[derive(Debug, Clone)]
pub struct Pan115QrToken {
    pub uid: String,
    pub time: i64,
    pub sign: String,
    pub qrcode: String,
    pub image_data_url: Option<String>,
}

/// Polling state returned by `qrcodeapi.115.com/get/status/`.
#[derive(Debug, Clone)]
pub struct Pan115QrStatus {
    /// 0 = waiting for scan, 1 = scanned awaiting confirm, 2 = confirmed, -1/-2 = expired/cancelled.
    pub status: i64,
    pub message: String,
}

/// Request a fresh 115 QR login token and fetch its official PNG image as a data URL.
pub fn pan115_qr_token(
    transport: &dyn HttpTransport,
    endpoints: &Pan115Endpoints,
    qrcode_source: &str,
    user_agent: &str,
) -> StorageResult<Pan115QrToken> {
    let app = qrcode_source.trim().to_ascii_lowercase();
    let app = if QR_APPS.contains(&app.as_str()) { app.as_str() } else { "web" };
    let ua = if user_agent.trim().is_empty() { DEFAULT_USER_AGENT } else { user_agent };
    let url = endpoint_url(&endpoints.qr_api, &format!("api/1.0/{app}/1.0/token/"))?;
    let request = HttpRequest::new("GET", url)
        .header("User-Agent", ua)
        .header("Referer", "https://115.com/")
        .header("Accept", "application/json");
    let response = transport.execute(request)?;
    check_http_status(response.status, "pan115_qr_token_failed")?;
    let payload = parse_json_response(&response, "pan115_qr_token_invalid_json")?;
    check_basic(&payload, "pan115_qr_token_rejected", "qr_token")?;
    let data = payload.get("data").ok_or_else(|| {
        StorageError::protocol("pan115_qr_token_shape", "115 QR token response omitted data")
    })?;
    let uid = value_string(data.get("uid")).filter(|s| !s.is_empty()).ok_or_else(|| {
        StorageError::protocol("pan115_qr_token_uid_missing", "115 QR token omitted uid")
    })?;
    let time = value_i64(data.get("time")).unwrap_or(0);
    let sign = value_string(data.get("sign")).unwrap_or_default();
    let qrcode = value_string(data.get("qrcode")).unwrap_or_default();

    // Fetch official PNG QR image on backend so frontend renders a sharp scannable image offline-safe wrt CORS/CSP.
    let mut image_data_url = None;
    if let Ok(mut img_url) = endpoint_url(&endpoints.qr_api, &format!("api/1.0/{app}/1.0/qrcode")) {
        img_url.query_pairs_mut().append_pair("uid", &uid);
        let img_req = HttpRequest::new("GET", img_url)
            .header("User-Agent", ua)
            .header("Referer", "https://115.com/");
        if let Ok(img_resp) = transport.execute(img_req) {
            if (200..300).contains(&img_resp.status) && !img_resp.body.is_empty() {
                let mime = img_resp
                    .header("content-type")
                    .and_then(|c| c.split(';').next())
                    .map(str::trim)
                    .filter(|m| m.starts_with("image/"))
                    .unwrap_or("image/png");
                image_data_url = Some(format!("data:{mime};base64,{}", BASE64.encode(&img_resp.body)));
            }
        }
    }

    Ok(Pan115QrToken { uid, time, sign, qrcode, image_data_url })
}

/// Poll the scan status of an active 115 QR login session.
pub fn pan115_qr_status(
    transport: &dyn HttpTransport,
    endpoints: &Pan115Endpoints,
    uid: &str,
    time: i64,
    sign: &str,
    user_agent: &str,
) -> StorageResult<Pan115QrStatus> {
    let ua = if user_agent.trim().is_empty() { DEFAULT_USER_AGENT } else { user_agent };
    let mut url = endpoint_url(&endpoints.qr_api, "get/status/")?;
    url.query_pairs_mut()
        .append_pair("uid", uid)
        .append_pair("time", &time.to_string())
        .append_pair("sign", sign);
    let request = HttpRequest::new("GET", url)
        .header("User-Agent", ua)
        .header("Referer", "https://115.com/")
        .header("Accept", "application/json");
    let response = transport.execute(request)?;
    check_http_status(response.status, "pan115_qr_status_failed")?;
    let payload = parse_json_response(&response, "pan115_qr_status_invalid_json")?;
    let code = value_i64(payload.get("code")).unwrap_or(0);
    if code == 40199002 {
        return Ok(Pan115QrStatus { status: -1, message: "二维码已过期，请刷新".into() });
    }
    let data = payload.get("data");
    let status = data.and_then(|d| value_i64(d.get("status"))).unwrap_or(0);
    let raw_msg = data
        .and_then(|d| d.get("msg").or_else(|| d.get("message")))
        .or_else(|| payload.get("message"))
        .or_else(|| payload.get("error"));
    let default_msg = match status {
        0 => "请使用 115 App 扫描二维码",
        1 => "已扫码，请在手机 115 App 上点击确认登录",
        2 => "扫码登录成功，正在保存加密凭据",
        -1 => "二维码已过期，请刷新重试",
        -2 => "已在手机端取消登录",
        _ => "等待扫码",
    };
    let message = safe_api_message(raw_msg, default_msg);
    Ok(Pan115QrStatus { status, message })
}

/// Public 115 driver settings. Never contains credentials.
#[derive(Debug, Clone)]
pub struct Pan115Config {
    pub page_size: u64,
    pub limit_rate: f64,
    pub qrcode_source: String,
    pub root_id: String,
    pub user_agent: String,
    pub endpoints: Pan115Endpoints,
    pub limiter_key: Option<String>,
}

impl Default for Pan115Config {
    fn default() -> Self {
        Self {
            page_size: 1000,
            limit_rate: 2.0,
            qrcode_source: "web".into(),
            root_id: "0".into(),
            user_agent: DEFAULT_USER_AGENT.into(),
            endpoints: Pan115Endpoints::default(),
            limiter_key: None,
        }
    }
}

impl Pan115Config {
    pub fn from_provider(provider: &ProviderConfig) -> Self {
        let mut config = Self {
            page_size: config_u64(provider, "page_size", 1000).clamp(1, 1150),
            limit_rate: config_f64(provider, "limit_rate", 2.0),
            qrcode_source: config_str(provider, "qrcode_source")
                .unwrap_or("web")
                .to_ascii_lowercase(),
            limiter_key: Some(format!("pan115:{}", provider.id)),
            ..Default::default()
        };
        if let Some(root_id) = config_str(provider, "root_id") {
            config.root_id = root_id.to_string();
        }
        if let Some(ua) = config_str(provider, "user_agent") {
            config.user_agent = ua.to_string();
        }
        if let Some(base) = config_str(provider, "api_base") {
            config.endpoints.web_api = base.to_string();
        }
        if let Some(base) = config_str(provider, "auth_base") {
            config.endpoints.passport_api = base.to_string();
        }
        if let Some(base) = config_str(provider, "download_base") {
            // The UI calls this a full URL override; accept a root as well.
            if let Some(root) = base.strip_suffix("/app/chrome/downurl") {
                config.endpoints.pro_api = root.to_string();
            } else {
                config.endpoints.pro_api = base.to_string();
            }
        }
        config
    }
}

/// Authenticated 115 protocol client with an in-memory rotating cookie and
/// optional shared rate limiter.
pub struct Pan115Client {
    transport: Arc<dyn HttpTransport>,
    config: Pan115Config,
    limiter: Option<Arc<RateLimiter>>,
    cookie: Mutex<Option<Zeroizing<String>>>,
    qr_uid: Option<Zeroizing<String>>,
    on_secret_update: Option<super::SecretUpdateCallback>,
}

impl std::fmt::Debug for Pan115Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pan115Client")
            .field("transport", &"<injected>")
            .field("config", &self.config)
            .field("authenticated_cookie", &self.cookie.lock().is_some())
            .field("has_qr_token", &self.qr_uid.is_some())
            .finish()
    }
}

fn endpoint_url(base: &str, path: &str) -> StorageResult<Url> {
    let joined = format!(
        "{}/{}",
        base.trim_end_matches('/'),
        path.trim_start_matches('/')
    );
    Url::parse(&joined).map_err(|_| {
        StorageError::invalid_config(
            "pan115_endpoint_invalid",
            "115 endpoint override is not a valid URL",
        )
    })
}

fn now_seconds() -> String {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
        .to_string()
}

fn state_is_success(value: Option<&Value>) -> Option<bool> {
    match value? {
        Value::Bool(flag) => Some(*flag),
        Value::Number(number) => Some(number.as_i64().is_some_and(|value| value != 0)),
        Value::String(text) => Some(matches!(text.trim(), "true" | "1")),
        _ => None,
    }
}

fn check_basic(value: &Value, auth_code: &str, context: &str) -> StorageResult<()> {
    let state = state_is_success(value.get("state"));
    let errno = value_i64(value.get("errno"))
        .filter(|code| *code != 0)
        .or_else(|| value_i64(value.get("errNo")).filter(|code| *code != 0))
        .unwrap_or(0);
    if state == Some(true) && errno == 0 {
        return Ok(());
    }
    let message = safe_api_message(
        value
            .get("error")
            .or_else(|| value.get("msg"))
            .or_else(|| value.get("message")),
        "115 API request was rejected",
    );
    let lowercase = message.to_lowercase();
    if matches!(errno, 770_004 | 406 | 590_075) {
        return Err(StorageError::Http {
            status: 429,
            code: "rate_limited".into(),
            message: format!("115 接口频率受限（{errno}）：{message}"),
        });
    }
    if matches!(errno, 99 | 401 | 990001 | 40_100_000)
        || lowercase.contains("login")
        || lowercase.contains("cookie")
        || lowercase.contains("登录")
        || lowercase.contains("凭证")
    {
        return Err(StorageError::auth(
            auth_code,
            format!("115 rejected the session ({message})"),
        ));
    }
    Err(StorageError::protocol(
        format!("pan115_{context}_rejected"),
        format!("115 API rejected the request: {message} (errno {errno})"),
    ))
}

impl Pan115Client {
    pub fn new(
        transport: impl HttpTransport + 'static,
        config: Pan115Config,
        secrets: &BTreeMap<String, String>,
    ) -> StorageResult<Self> {
        if !QR_APPS.contains(&config.qrcode_source.as_str()) {
            return Err(StorageError::invalid_config(
                "pan115_qrcode_source_invalid",
                "qrcode_source is not one of the supported 115 app identifiers",
            ));
        }
        let cookie = secret_value(secrets, "cookie");
        let qr_uid = secret_value(secrets, "qrcode_token");
        if cookie.is_none() && qr_uid.is_none() {
            return Err(StorageError::auth(
                "pan115_missing_credentials",
                "provide a 115 cookie or a qrcode_token from a scanned login session",
            ));
        }
        let limiter = config
            .limiter_key
            .as_deref()
            .map(|k| shared_rate_limiter(k, config.limit_rate))
            .unwrap_or_else(|| RateLimiter::new(config.limit_rate));
        Ok(Self {
            transport: Arc::new(transport),
            config,
            limiter,
            cookie: Mutex::new(cookie),
            qr_uid,
            on_secret_update: None,
        })
    }

    pub fn with_secret_callback(mut self, callback: super::SecretUpdateCallback) -> Self {
        self.on_secret_update = Some(callback);
        self
    }

    /// Exchange the configured QR login UID for a cookie string. Returned
    /// value is zeroized on drop and should be persisted via the vault.
    pub fn exchange_qr_token(&self) -> StorageResult<Zeroizing<String>> {
        let uid = self.qr_uid.as_ref().ok_or_else(|| {
            StorageError::auth("pan115_qr_token_missing", "no qrcode_token is configured")
        })?;
        let path = format!("app/1.0/{}/1.0/login/qrcode", self.config.qrcode_source);
        let url = endpoint_url(&self.config.endpoints.passport_api, &path)?;
        let form = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("account", uid.as_str())
            .append_pair("app", &self.config.qrcode_source)
            .finish();
        let request = HttpRequest::new("POST", url)
            .header("User-Agent", self.config.user_agent.as_str())
            .header("Referer", "https://115.com/")
            .header("Accept", "application/json")
            .header("Content-Type", "application/x-www-form-urlencoded")
            .body(form);
        let response = self.transport.execute(request)?;
        let payload = parse_json_response(&response, "pan115_qr_login_invalid_json")?;
        let cookie = payload.pointer("/data/cookie");
        let Some(cookie) = cookie.filter(|value| value.is_object()) else {
            if !(200..300).contains(&response.status) {
                check_http_status(response.status, "pan115_auth_rejected")?;
            }
            let message = safe_api_message(
                payload
                    .get("error")
                    .or_else(|| payload.get("msg"))
                    .or_else(|| payload.get("message")),
                "115 QR login was not accepted",
            );
            return Err(StorageError::auth(
                "pan115_qr_login_failed",
                format!("115 did not return a login cookie ({message})"),
            ));
        };
        let value = |name: &str| {
            cookie
                .get(name)
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string()
        };
        let (uid, cid, seid, kid) = (value("UID"), value("CID"), value("SEID"), value("KID"));
        if uid.is_empty() || cid.is_empty() || seid.is_empty() {
            return Err(StorageError::auth(
                "pan115_qr_login_incomplete",
                "115 QR login response omitted UID, CID, or SEID",
            ));
        }
        let assembled = Zeroizing::new(format!("UID={uid};CID={cid};SEID={seid};KID={kid}"));
        *self.cookie.lock() = Some(Zeroizing::new(assembled.to_string()));
        Ok(assembled)
    }

    fn ensure_cookie(&self) -> StorageResult<Zeroizing<String>> {
        if let Some(cookie) = self.cookie.lock().as_ref() {
            return Ok(Zeroizing::new(cookie.to_string()));
        }
        self.exchange_qr_token()
    }

    fn remember_cookies(&self, response: &crate::transport::HttpResponse) {
        let updated = {
            let mut guard = self.cookie.lock();
            if let Some(cookie) = guard.as_mut() {
                let before = cookie.to_string();
                apply_all_response_cookies(cookie, response);
                if cookie.as_str() != before {
                    Some(cookie.to_string())
                } else {
                    None
                }
            } else {
                None
            }
        };
        if let (Some(new_cookie), Some(cb)) = (updated, &self.on_secret_update) {
            cb(BTreeMap::from([("cookie".to_string(), new_cookie)]));
        }
    }

    fn authorized(&self, method: &str, url: Url) -> StorageResult<HttpRequest> {
        let cookie = self.ensure_cookie()?;
        Ok(HttpRequest::new(method, url)
            .header("Cookie", cookie.as_str())
            .header("User-Agent", self.config.user_agent.as_str())
            .header("Referer", "https://115.com/")
            .header("Accept", "application/json, text/plain, */*"))
    }

    fn wait_rate(&self) {
        if let Some(limiter) = &self.limiter {
            limiter.acquire();
        }
    }

    /// Fetch one directory page and return `(entries, raw_offset, raw_count)`.
    fn list_page(
        &self,
        parent_id: &str,
        parent_path: &str,
        offset: u64,
        limit: u64,
    ) -> StorageResult<(Vec<RemoteEntry>, u64, u64)> {
        let mut url = endpoint_url(&self.config.endpoints.web_api, "files")?;
        url.query_pairs_mut()
            .append_pair("aid", "1")
            .append_pair("cid", if parent_id.is_empty() { "0" } else { parent_id })
            .append_pair("o", "user_ptime")
            .append_pair("asc", "1")
            .append_pair("offset", &offset.to_string())
            .append_pair("show_dir", "1")
            .append_pair("limit", &limit.to_string())
            .append_pair("snap", "0")
            .append_pair("natsort", "0")
            .append_pair("record_open_time", "1")
            .append_pair("format", "json")
            .append_pair("fc_mix", "0");
        #[cfg(not(test))]
        const RATE_BACKOFF_MS: &[u64] = &[1_000, 2_000, 4_000];
        #[cfg(test)]
        const RATE_BACKOFF_MS: &[u64] = &[20, 40, 60];
        let mut rate_retries = 0usize;
        let payload = loop {
            self.wait_rate();
            let request = self.authorized("GET", url.clone())?;
            let response = self.transport.execute(request)?;
            if response.status == 429 && rate_retries < RATE_BACKOFF_MS.len() {
                let delay = RATE_BACKOFF_MS[rate_retries];
                rate_retries += 1;
                std::thread::sleep(std::time::Duration::from_millis(delay));
                continue;
            }
            check_http_status(response.status, "pan115_auth_rejected")?;
            self.remember_cookies(&response);
            let parsed = parse_json_response(&response, "pan115_list_invalid_json")?;
            match check_basic(&parsed, "pan115_auth_rejected", "list") {
                Ok(()) => break parsed,
                Err(StorageError::Http { status: 429, .. })
                    if rate_retries < RATE_BACKOFF_MS.len() =>
                {
                    let delay = RATE_BACKOFF_MS[rate_retries];
                    rate_retries += 1;
                    std::thread::sleep(std::time::Duration::from_millis(delay));
                    continue;
                }
                Err(err) => return Err(err),
            }
        };
        let count = value_u64(payload.get("count")).unwrap_or(0);
        let raw_offset = value_u64(payload.get("offset")).unwrap_or(offset);
        let data = payload
            .get("data")
            .and_then(Value::as_array)
            .ok_or_else(|| {
                StorageError::protocol("pan115_list_shape", "115 list response has no data array")
            })?;
        let mut entries = Vec::with_capacity(data.len());
        for file in data {
            let Some(name) = value_string(file.get("n")).filter(|name| !name.is_empty()) else {
                continue;
            };
            let name = decode_basic_html(&name);
            let folder_id = value_string(file.get("cid")).unwrap_or_default();
            let file_id = value_string(file.get("fid")).unwrap_or_default();
            let pick_code = value_string(file.get("pc")).unwrap_or_default();
            let is_dir = file_id.is_empty();
            let remote_key = if is_dir {
                folder_id.clone()
            } else if !pick_code.is_empty() {
                pick_code.clone()
            } else {
                file_id.clone()
            };
            if remote_key.is_empty() {
                continue;
            }
            let size = if is_dir {
                None
            } else {
                Some(value_u64(file.get("s")).unwrap_or(0))
            };
            let modified_ms = file
                .get("t")
                .and_then(|value| parse_115_time(value, is_dir));
            let etag = value_string(file.get("sha")).filter(|value| !value.is_empty());
            let remote_path = join_display(parent_path, &name);
            let provider_file_id = if is_dir { folder_id } else { file_id };
            entries.push(RemoteEntry {
                remote_key,
                remote_path,
                name,
                is_dir,
                size,
                modified_ms,
                etag,
                content_type: None,
                provider_file_id: Some(provider_file_id).filter(|id| !id.is_empty()),
            });
        }
        Ok((entries, raw_offset, count))
    }

    /// Paginated listing. `parent_key` is a folder ID (`""` uses configured `root_id`, defaulting to `"0"`).
    pub fn list(&self, parent_key: &str, parent_path: &str) -> StorageResult<Vec<RemoteEntry>> {
        let parent_id = if !parent_key.is_empty() {
            parent_key
        } else if !self.config.root_id.trim().is_empty() {
            self.config.root_id.trim()
        } else {
            "0"
        };
        let limit = self.config.page_size.clamp(1, 1150);
        let mut offset = 0u64;
        let mut output = Vec::new();
        for _ in 0..10_000u32 {
            let (entries, raw_offset, count) =
                self.list_page(parent_id, parent_path, offset, limit)?;
            let received = entries.len() as u64;
            output.extend(entries);
            offset = raw_offset.saturating_add(limit);
            if offset >= count {
                break;
            }
            if received == 0 {
                return Err(StorageError::protocol(
                    "pan115_empty_page_before_count",
                    "115 returned an empty page while reporting more items",
                ));
            }
        }
        Ok(output)
    }

    /// Health probe: one small directory request through the authenticated API.
    pub fn check_connection(&self) -> StorageResult<usize> {
        let root_id = if !self.config.root_id.trim().is_empty() {
            self.config.root_id.trim()
        } else {
            "0"
        };
        let (entries, _, _) = self.list_page(root_id, "/", 0, 1)?;
        Ok(entries.len())
    }

    /// Resolve a PickCode into a signed download link and required headers.
    pub fn download_link(&self, pick_code: &str) -> StorageResult<ResolvedLink> {
        if pick_code.trim().is_empty() {
            return Err(StorageError::invalid_config(
                "pan115_pickcode_missing",
                "115 playback needs the pick code returned by directory listing",
            ));
        }
        let key = m115::generate_key();
        let params = json!({ "pickcode": pick_code }).to_string();
        let encoded = m115::encode(params.as_bytes(), &key);
        let body = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("data", &encoded)
            .finish();
        let mut url = endpoint_url(&self.config.endpoints.pro_api, "app/chrome/downurl")?;
        url.query_pairs_mut().append_pair("t", &now_seconds());
        #[cfg(not(test))]
        const RATE_BACKOFF_MS: &[u64] = &[1_000, 2_000, 4_000];
        #[cfg(test)]
        const RATE_BACKOFF_MS: &[u64] = &[20, 40, 60];
        let mut rate_retries = 0usize;
        let payload = loop {
            self.wait_rate();
            let request = self
                .authorized("POST", url.clone())?
                .header("Content-Type", "application/x-www-form-urlencoded")
                .body(body.clone());
            let response = self.transport.execute(request)?;
            if response.status == 429 && rate_retries < RATE_BACKOFF_MS.len() {
                let delay = RATE_BACKOFF_MS[rate_retries];
                rate_retries += 1;
                std::thread::sleep(std::time::Duration::from_millis(delay));
                continue;
            }
            check_http_status(response.status, "pan115_auth_rejected")?;
            self.remember_cookies(&response);
            let parsed = parse_json_response(&response, "pan115_download_invalid_json")?;
            match check_basic(&parsed, "pan115_auth_rejected", "download") {
                Ok(()) => break parsed,
                Err(StorageError::Http { status: 429, .. })
                    if rate_retries < RATE_BACKOFF_MS.len() =>
                {
                    let delay = RATE_BACKOFF_MS[rate_retries];
                    rate_retries += 1;
                    std::thread::sleep(std::time::Duration::from_millis(delay));
                    continue;
                }
                Err(err) => return Err(err),
            }
        };
        let encrypted = payload
            .get("data")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| {
                StorageError::protocol(
                    "pan115_download_payload_missing",
                    "115 download response did not contain encrypted data",
                )
            })?;
        let plaintext = Zeroizing::new(m115::decode(encrypted, &key)?);
        let decoded: Value = serde_json::from_slice(&plaintext).map_err(|_| {
            StorageError::protocol(
                "pan115_download_decoded_invalid_json",
                "decrypted 115 download payload was not valid JSON",
            )
        })?;
        let first = if decoded.get("url").is_some() {
            &decoded
        } else {
            decoded
                .as_object()
                .and_then(|object| object.values().find(|value| value.get("url").is_some()))
                .ok_or_else(|| {
                    StorageError::protocol(
                        "pan115_download_info_missing",
                        "decrypted 115 payload did not contain download info",
                    )
                })?
        };
        let raw_url = match first.get("url") {
            Some(Value::String(text)) => Some(text.clone()),
            Some(Value::Object(object)) => value_string(object.get("url")),
            _ => None,
        }
        .filter(|url| !url.is_empty())
        .ok_or_else(|| {
            StorageError::protocol(
                "pan115_download_url_missing",
                "115 download info did not contain a usable URL",
            )
        })?;
        let url = Url::parse(&raw_url).map_err(|_| {
            StorageError::protocol(
                "pan115_download_url_invalid",
                "115 returned an invalid download URL",
            )
        })?;
        let cookie = self.ensure_cookie()?;
        let mut headers = vec![
            ("User-Agent".to_string(), self.config.user_agent.clone()),
            ("Referer".to_string(), "https://115.com/".to_string()),
            ("Cookie".to_string(), cookie.to_string()),
        ];
        // Response cookies (if any) are already merged into `self.cookie`.
        if let Some(updated) = self.cookie.lock().as_ref() {
            for header in &mut headers {
                if header.0 == "Cookie" {
                    header.1 = updated.to_string();
                }
            }
        }
        let expiry = infer_url_expiry(&url);
        let link = ResolvedLink::new(url, headers)?;
        Ok(link.with_expiry_unix_ms(expiry))
    }
}

fn parse_115_time(value: &Value, is_dir: bool) -> Option<i64> {
    if is_dir {
        let seconds = value_i64(Some(value))?;
        return Some(if seconds.abs() > 100_000_000_000 {
            seconds
        } else {
            seconds * 1000
        });
    }
    let text = value.as_str()?.trim();
    if let Ok(seconds) = text.parse::<i64>() {
        return Some(if seconds.abs() > 100_000_000_000 {
            seconds
        } else {
            seconds * 1000
        });
    }
    let (date, time) = text.split_once(' ')?;
    let mut ymd = date.split('-');
    let year: i64 = ymd.next()?.parse().ok()?;
    let month: i64 = ymd.next()?.parse().ok()?;
    let day: i64 = ymd.next()?.parse().ok()?;
    let mut hm = time.split(':');
    let hour: i64 = hm.next()?.parse().ok()?;
    let minute: i64 = hm.next()?.parse().ok()?;
    let second: i64 = hm.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let y = year - if month <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = month + if month > 2 { -3 } else { 9 };
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    // 115 file timestamps omit a zone and are China Standard Time (UTC+8).
    let seconds = days * 86_400 + hour * 3600 + minute * 60 + second - 8 * 3600;
    Some(seconds * 1000)
}

fn infer_url_expiry(url: &Url) -> Option<i64> {
    for (key, value) in url.query_pairs() {
        if key.eq_ignore_ascii_case("expire") || key.eq_ignore_ascii_case("expires") {
            let raw: i64 = value.trim().parse().ok()?;
            return Some(if raw > 10_000_000_000 {
                raw
            } else {
                raw * 1000
            });
        }
    }
    None
}

/// Provider-backed resolver used by `RangeReader`.
pub struct Pan115Resolver {
    pub client: Arc<Pan115Client>,
    pub pick_code: String,
}

impl LinkResolver for Pan115Resolver {
    fn resolve(&self, _reason: RefreshReason) -> StorageResult<ResolvedLink> {
        self.client.download_link(&self.pick_code)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::providers::test_support::{MockResponse, MockTransport};

    fn config() -> Pan115Config {
        Pan115Config {
            page_size: 2,
            limit_rate: 0.0,
            qrcode_source: "web".into(),
            root_id: "0".into(),
            user_agent: "SonoraFixtureUA".into(),
            endpoints: Pan115Endpoints {
                web_api: "http://fixture.invalid/web".into(),
                passport_api: "http://fixture.invalid/passport".into(),
                pro_api: "http://fixture.invalid/pro".into(),
                qr_api: "http://fixture.invalid/qr".into(),
            },
            limiter_key: None,
        }
    }

    fn cookie_secrets() -> BTreeMap<String, String> {
        BTreeMap::from([("cookie".to_string(), "UID=u;CID=c;SEID=s;KID=k".to_string())])
    }

    #[test]
    fn lists_paginated_files_and_uses_pickcode_as_opaque_key() {
        let transport = MockTransport::script(vec![
            (
                "GET http://fixture.invalid/web/files?aid=1&cid=0&o=user_ptime&asc=1&offset=0&show_dir=1&limit=2&snap=0&natsort=0&record_open_time=1&format=json&fc_mix=0",
                MockResponse::json(json!({
                    "state": true,
                    "count": 3,
                    "offset": 0,
                    "data": [
                        {"cid":"10","n":"Music","t":"1700000000"},
                        {"fid":"f1","cid":"0","n":"A &amp; B.flac","pc":"pick1","s":"12","t":"2024-01-02 03:04","sha":"abc"}
                    ]
                })),
            ),
            (
                "GET http://fixture.invalid/web/files?aid=1&cid=0&o=user_ptime&asc=1&offset=2&show_dir=1&limit=2&snap=0&natsort=0&record_open_time=1&format=json&fc_mix=0",
                MockResponse::json(json!({
                    "state": true,
                    "count": 3,
                    "offset": 2,
                    "data": [
                        {"fid":"f2","cid":"0","n":"C.mp3","pc":"pick2","s":99,"t":"1700000100"}
                    ]
                })),
            ),
        ]);
        let client = Pan115Client::new(transport.clone(), config(), &cookie_secrets()).unwrap();
        let entries = client.list("", "/").unwrap();
        assert_eq!(entries.len(), 3);
        assert!(entries[0].is_dir);
        assert_eq!(entries[0].remote_key, "10");
        assert_eq!(entries[0].provider_file_id.as_deref(), Some("10"));
        assert_eq!(entries[1].remote_key, "pick1");
        assert_eq!(entries[1].name, "A & B.flac");
        assert_eq!(entries[1].size, Some(12));
        assert_eq!(entries[1].provider_file_id.as_deref(), Some("f1"));
        assert_eq!(entries[2].remote_key, "pick2");
        assert_eq!(entries[2].size, Some(99));
        let requests = transport.requests();
        assert_eq!(requests.len(), 2);
        assert_eq!(requests[0].method(), "GET");
        assert_eq!(
            requests[0]
                .headers()
                .iter()
                .find(|(k, _)| k == "Cookie")
                .unwrap()
                .1,
            "UID=u;CID=c;SEID=s;KID=k"
        );
        assert_eq!(
            requests[0]
                .headers()
                .iter()
                .find(|(k, _)| k == "User-Agent")
                .unwrap()
                .1,
            "SonoraFixtureUA"
        );
        assert!(!format!("{:?}", client).contains("SEID=s"));
    }

    #[test]
    fn exchanges_qr_token_then_lists_with_assembled_cookie() {
        let transport = MockTransport::script(vec![
            (
                "POST http://fixture.invalid/passport/app/1.0/web/1.0/login/qrcode",
                MockResponse::json(json!({
                    "state": 1,
                    "data": {"cookie": {"UID":"u2","CID":"c2","SEID":"s2","KID":"k2"}}
                })),
            ),
            (
                "GET http://fixture.invalid/web/files?aid=1&cid=0&o=user_ptime&asc=1&offset=0&show_dir=1&limit=1&snap=0&natsort=0&record_open_time=1&format=json&fc_mix=0",
                MockResponse::json(json!({"state": true, "count": 0, "offset": 0, "data": []})),
            ),
        ]);
        let mut cfg = config();
        cfg.page_size = 1;
        let secrets = BTreeMap::from([("qrcode_token".to_string(), "qr-uid".to_string())]);
        let client = Pan115Client::new(transport.clone(), cfg, &secrets).unwrap();
        assert_eq!(client.check_connection().unwrap(), 0);
        let requests = transport.requests();
        assert_eq!(requests.len(), 2);
        assert!(requests[0]
            .body_bytes()
            .unwrap()
            .starts_with(b"account=qr-uid&app=web"));
        assert_eq!(
            requests[1]
                .headers()
                .iter()
                .find(|(k, _)| k == "Cookie")
                .unwrap()
                .1,
            "UID=u2;CID=c2;SEID=s2;KID=k2"
        );
        let debug = format!("{client:?}");
        assert!(!debug.contains("u2"));
        assert!(!debug.contains("qr-uid"));
    }

    #[test]
    fn download_request_is_m115_encoded_and_api_rejection_is_typed() {
        let transport = MockTransport::dynamic(move |request| {
            assert_eq!(request.method(), "POST");
            let body = std::str::from_utf8(request.body_bytes().unwrap()).unwrap();
            let encoded = url::form_urlencoded::parse(body.as_bytes())
                .find(|(k, _)| k == "data")
                .unwrap()
                .1;
            assert!(!encoded.contains("pick1"));
            assert_eq!(encoded.len() % 172, 0, "Base64 of 128-byte RSA blocks");
            assert!(request.url().query().unwrap().starts_with("t="));
            assert_eq!(request.url().path(), "/pro/app/chrome/downurl");
            assert_eq!(
                request
                    .headers()
                    .iter()
                    .find(|(k, _)| k == "Cookie")
                    .unwrap()
                    .1,
                "UID=u;CID=c;SEID=s;KID=k"
            );
            assert_eq!(
                request
                    .headers()
                    .iter()
                    .find(|(k, _)| k == "User-Agent")
                    .unwrap()
                    .1,
                "SonoraFixtureUA"
            );
            MockResponse::json(
                json!({"state": false, "errno": 0, "error": "fixture rejected the request"}),
            )
        });
        let client = Pan115Client::new(transport, config(), &cookie_secrets()).unwrap();
        let err = client.download_link("pick1").unwrap_err();
        assert_eq!(err.code(), "pan115_download_rejected");
        assert!(!format!("{err:?}").contains("pick1"));
        assert_eq!(
            client.download_link("").unwrap_err().code(),
            "pan115_pickcode_missing"
        );
    }

    #[test]
    fn qr_token_is_required_when_cookie_missing() {
        let transport = MockTransport::empty();
        let err = Pan115Client::new(transport, config(), &BTreeMap::new()).unwrap_err();
        assert!(err.auth_required());
        assert_eq!(err.code(), "pan115_missing_credentials");
    }

    #[test]
    fn qr_token_fetches_image_data_url_and_status_handles_expiry() {
        let fake_png = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
        let transport = MockTransport::script(vec![
            (
                "GET http://fixture.invalid/qr/api/1.0/web/1.0/token/",
                MockResponse::json(json!({
                    "state": 1,
                    "data": {"uid": "qr-123", "time": 1700000000, "sign": "sig", "qrcode": "https://115.com/scan/qr-123"}
                })),
            ),
            (
                "GET http://fixture.invalid/qr/api/1.0/web/1.0/qrcode?uid=qr-123",
                MockResponse::bytes(fake_png.clone(), "image/png"),
            ),
            (
                "GET http://fixture.invalid/qr/get/status/?uid=qr-123&time=1700000000&sign=sig",
                MockResponse::json(json!({"state": 1, "data": {"status": 0, "msg": "等待扫码"}})),
            ),
            (
                "GET http://fixture.invalid/qr/get/status/?uid=qr-123&time=1700000000&sign=sig",
                MockResponse::json(json!({"state": 1, "data": {"status": 1, "msg": "已扫码"}})),
            ),
            (
                "GET http://fixture.invalid/qr/get/status/?uid=qr-123&time=1700000000&sign=sig",
                MockResponse::json(json!({"state": 1, "data": {"status": 2, "msg": "已确认"}})),
            ),
            (
                "GET http://fixture.invalid/qr/get/status/?uid=qr-123&time=1700000000&sign=sig",
                MockResponse::json(json!({"state": 0, "code": 40199002, "message": "expired"})),
            ),
        ]);
        let endpoints = config().endpoints;
        let tok = pan115_qr_token(&transport, &endpoints, "web", "SonoraFixtureUA").unwrap();
        assert_eq!(tok.uid, "qr-123");
        assert_eq!(tok.time, 1700000000);
        assert_eq!(tok.sign, "sig");
        assert_eq!(
            tok.image_data_url.as_deref(),
            Some(format!("data:image/png;base64,{}", BASE64.encode(&fake_png)).as_str())
        );
        assert_eq!(
            pan115_qr_status(&transport, &endpoints, "qr-123", 1700000000, "sig", "SonoraFixtureUA")
                .unwrap()
                .status,
            0
        );
        assert_eq!(
            pan115_qr_status(&transport, &endpoints, "qr-123", 1700000000, "sig", "SonoraFixtureUA")
                .unwrap()
                .status,
            1
        );
        assert_eq!(
            pan115_qr_status(&transport, &endpoints, "qr-123", 1700000000, "sig", "SonoraFixtureUA")
                .unwrap()
                .status,
            2
        );
        assert_eq!(
            pan115_qr_status(&transport, &endpoints, "qr-123", 1700000000, "sig", "SonoraFixtureUA")
                .unwrap()
                .status,
            -1
        );
    }

    #[test]
    fn list_uses_configured_root_id_when_parent_key_empty() {
        let transport = MockTransport::script(vec![(
            "GET http://fixture.invalid/web/files?aid=1&cid=42&o=user_ptime&asc=1&offset=0&show_dir=1&limit=2&snap=0&natsort=0&record_open_time=1&format=json&fc_mix=0",
            MockResponse::json(json!({"state": true, "count": 0, "offset": 0, "data": []})),
        )]);
        let mut cfg = config();
        cfg.root_id = "42".into();
        let client = Pan115Client::new(transport.clone(), cfg, &cookie_secrets()).unwrap();
        assert!(client.list("", "/").unwrap().is_empty());
        assert_eq!(transport.requests().len(), 1);
    }
}
