//! Official 115 Open Platform (115 Open API) client.
//!
//! Endpoints follow the official OAuth 2.0 + PKCE device-code specification:
//! - `POST https://passportapi.115.com/open/authDeviceCode`
//! - `GET  https://qrcodeapi.115.com/api/1.0/web/1.0/qrcode?uid=...`
//! - `GET  https://qrcodeapi.115.com/get/status/?uid=...&time=...&sign=...`
//! - `POST https://passportapi.115.com/open/deviceCodeToToken`
//! - `POST https://passportapi.115.com/open/refreshToken`
//! - `GET  https://proapi.115.com/open/ufile/files`
//! - `POST https://proapi.115.com/open/ufile/downurl`
//!
//! Traditional Cookie mode remains available in `pan115.rs` for compatibility.

use super::common::{
    parse_json_response, safe_api_message, secret_value, shared_rate_limiter, value_i64,
    value_string, value_u64, RateLimiter,
};
use super::pan115::{Pan115Config, Pan115Endpoints};
use crate::error::{StorageError, StorageResult};
use crate::http_range::{LinkResolver, RefreshReason, ResolvedLink};
use crate::transport::{check_http_status, HttpRequest, HttpTransport};
use crate::types::{decode_basic_html, join_display, RemoteEntry};
use aes_gcm::aead::rand_core::RngCore;
use aes_gcm::aead::OsRng;
use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine as _;
use parking_lot::Mutex;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, OnceLock};
use url::Url;
use zeroize::Zeroizing;

const DEFAULT_OPEN_UA: &str = "Linxi/0.1 (115Open)";

/// Return a clean Open API User-Agent instead of falling back to the legacy
/// `115Browser` Web-Cookie UA, which triggers cookie enforcement (HTTP 403)
/// on 115 Open CDN download links.
fn resolve_open_ua(ua: &str) -> &str {
    let trimmed = ua.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case(super::pan115::DEFAULT_USER_AGENT) {
        DEFAULT_OPEN_UA
    } else {
        trimmed
    }
}

fn infer_open_url_expiry(url: &Url) -> Option<i64> {
    let now_secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    for (key, value) in url.query_pairs() {
        let is_expiry = key.eq_ignore_ascii_case("expire") || key.eq_ignore_ascii_case("expires");
        let is_future_t = key.eq_ignore_ascii_case("t");
        if is_expiry || is_future_t {
            let Ok(raw) = value.trim().parse::<i64>() else {
                continue;
            };
            let secs = if raw > 10_000_000_000 { raw / 1000 } else { raw };
            if is_expiry || secs > now_secs {
                return Some(if raw > 10_000_000_000 {
                    raw
                } else {
                    raw.saturating_mul(1000)
                });
            }
        }
    }
    None
}

/// Active 115 Open PKCE QR login session. `code_verifier` is redacted from Debug.
pub struct Pan115OpenQrSession {
    pub uid: String,
    pub time: i64,
    pub sign: String,
    pub qrcode: String,
    pub code_verifier: Zeroizing<String>,
    pub image_data_url: Option<String>,
}

impl std::fmt::Debug for Pan115OpenQrSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pan115OpenQrSession")
            .field("uid", &self.uid)
            .field("time", &self.time)
            .field("has_image", &self.image_data_url.is_some())
            .field("code_verifier", &"<redacted>")
            .finish()
    }
}

/// OAuth token pair returned by `/open/deviceCodeToToken` or `/open/refreshToken`.
pub struct Pan115OpenTokens {
    pub access_token: Zeroizing<String>,
    pub refresh_token: Option<Zeroizing<String>>,
    pub expires_in: Option<i64>,
}

impl std::fmt::Debug for Pan115OpenTokens {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pan115OpenTokens")
            .field("has_access_token", &!self.access_token.is_empty())
            .field("has_refresh_token", &self.refresh_token.is_some())
            .field("expires_in", &self.expires_in)
            .finish()
    }
}

/// Public account summary returned by `GET /open/user/info`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pan115OpenUserInfo {
    pub user_id: String,
    pub user_name: String,
    pub vip_name: String,
}

/// Generate a 115 Open PKCE pair `(code_verifier, code_challenge)`.
/// Matches `chen8945/QMediaSync` (`utils.go`) and `OpenListTeam/115-sdk-go` (`auth.go`):
/// 64-char alphanumeric verifier, **standard Base64 with `=` padding** over SHA-256.
pub fn generate_pkce() -> (Zeroizing<String>, String) {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
    let mut entropy = [0u8; 64];
    OsRng.fill_bytes(&mut entropy);
    let verifier_str: String = entropy
        .iter()
        .map(|b| ALPHABET[(*b as usize) % ALPHABET.len()] as char)
        .collect();
    let verifier = Zeroizing::new(verifier_str);
    let digest = Sha256::digest(verifier.as_bytes());
    let challenge = BASE64.encode(digest);
    (verifier, challenge)
}

fn open_url(base: &str, path: &str) -> StorageResult<Url> {
    let joined = format!("{}/{}", base.trim_end_matches('/'), path.trim_start_matches('/'));
    Url::parse(&joined).map_err(|_| {
        StorageError::invalid_config(
            "pan115_open_endpoint_invalid",
            "115 Open API endpoint override is not a valid URL",
        )
    })
}

fn is_state_ok(value: &Value) -> bool {
    match value.get("state") {
        Some(Value::Bool(flag)) => *flag,
        Some(Value::Number(n)) => n.as_i64().is_some_and(|v| v != 0),
        Some(Value::String(s)) => matches!(s.trim(), "true" | "1"),
        _ => false,
    }
}

fn is_access_token_refresh_code(code: i64, msg: &str) -> bool {
    if matches!(code, 99 | 401 | 990001 | 40_140_124 | 40_140_125 | 40_140_126) {
        return true;
    }
    let lower = msg.to_lowercase();
    lower.contains("access_token")
        || lower.contains("token expired")
        || lower.contains("login")
        || lower.contains("登录")
}

fn is_dead_refresh_token_code(code: i64) -> bool {
    matches!(code, 40_140_114 | 40_140_115 | 40_140_116 | 40_140_119 | 40_140_120)
}

fn is_rate_limit_code(code: i64) -> bool {
    matches!(code, 770_004 | 406 | 40_140_117 | 590_075)
}

fn is_transient_refresh_code(code: i64) -> bool {
    matches!(code, 40_140_121 | 40_140_117)
}

fn check_open_response(value: &Value, context: &str) -> StorageResult<()> {
    let code = value_i64(value.get("code"))
        .filter(|c| *c != 0)
        .or_else(|| value_i64(value.get("errno")).filter(|c| *c != 0))
        .unwrap_or(0);
    if is_state_ok(value) && code == 0 {
        return Ok(());
    }
    let message = safe_api_message(
        value
            .get("message")
            .or_else(|| value.get("error"))
            .or_else(|| value.get("msg")),
        "115 Open API request was rejected",
    );
    if is_rate_limit_code(code) {
        return Err(StorageError::Http {
            status: 429,
            code: "rate_limited".into(),
            message: format!("115 Open 接口频率受限（{code}）：{message}"),
        });
    }
    if is_transient_refresh_code(code) {
        return Err(StorageError::Http {
            status: 503,
            code: format!("pan115_open_transient_{code}"),
            message: format!("115 Open 令牌刷新暂时失败（{code}），已保留凭据：{message}"),
        });
    }
    if is_dead_refresh_token_code(code) {
        return Err(StorageError::auth(
            format!("pan115_open_refresh_dead_{code}"),
            format!("115 Open 授权已过期或失效（{code}），请重新扫码授权：{message}"),
        ));
    }
    if is_access_token_refresh_code(code, &message) {
        return Err(StorageError::auth(
            "pan115_open_auth_rejected",
            format!("115 Open API rejected authorization ({message})"),
        ));
    }
    Err(StorageError::protocol(
        format!("pan115_open_{context}_rejected"),
        format!("115 Open API rejected the request: {message} (code {code})"),
    ))
}

fn parse_tokens(payload: &Value, context: &str) -> StorageResult<Pan115OpenTokens> {
    check_open_response(payload, context)?;
    let data = payload.get("data").ok_or_else(|| {
        StorageError::protocol("pan115_open_token_shape", "115 Open token response omitted data")
    })?;
    let access_token = value_string(data.get("access_token"))
        .filter(|s| !s.trim().is_empty())
        .map(Zeroizing::new)
        .ok_or_else(|| {
            StorageError::protocol(
                "pan115_open_access_token_missing",
                "115 Open token response omitted access_token",
            )
        })?;
    let refresh_token = value_string(data.get("refresh_token"))
        .filter(|s| !s.trim().is_empty())
        .map(Zeroizing::new);
    let expires_in = value_i64(data.get("expires_in"));
    Ok(Pan115OpenTokens {
        access_token,
        refresh_token,
        expires_in,
    })
}

/// Start a 115 Open PKCE QR login session (`POST /open/authDeviceCode`).
pub fn pan115_open_auth_device_code(
    transport: &dyn HttpTransport,
    endpoints: &Pan115Endpoints,
    client_id: &str,
    user_agent: &str,
) -> StorageResult<Pan115OpenQrSession> {
    let client_id = client_id.trim();
    if client_id.is_empty() {
        return Err(StorageError::invalid_config(
            "pan115_open_client_id_missing",
            "请先填写 115 开放平台 AppID (client_id)，或切换为「115 Open 令牌」/「Cookie 兼容」模式",
        ));
    }
    let ua = resolve_open_ua(user_agent);
    let (code_verifier, code_challenge) = generate_pkce();
    let url = open_url(&endpoints.passport_api, "open/authDeviceCode")?;
    let form = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("client_id", client_id)
        .append_pair("code_challenge", &code_challenge)
        .append_pair("code_challenge_method", "sha256")
        .finish();
    let request = HttpRequest::new("POST", url)
        .header("User-Agent", ua)
        .header("Accept", "application/json")
        .header("Content-Type", "application/x-www-form-urlencoded")
        .body(form);
    let response = transport.execute(request)?;
    check_http_status(response.status, "pan115_open_device_code_failed")?;
    let payload = parse_json_response(&response, "pan115_open_device_code_invalid_json")?;
    check_open_response(&payload, "auth_device_code")?;
    let data = payload.get("data").ok_or_else(|| {
        StorageError::protocol("pan115_open_device_code_shape", "115 Open authDeviceCode omitted data")
    })?;
    let uid = value_string(data.get("uid"))
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            StorageError::protocol("pan115_open_uid_missing", "115 Open authDeviceCode omitted uid")
        })?;
    let time = value_i64(data.get("time")).unwrap_or(0);
    let sign = value_string(data.get("sign")).unwrap_or_default();
    let qrcode = value_string(data.get("qrcode")).unwrap_or_default();

    let mut image_data_url = None;
    if let Ok(mut img_url) = open_url(&endpoints.qr_api, "api/1.0/web/1.0/qrcode") {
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

    Ok(Pan115OpenQrSession {
        uid,
        time,
        sign,
        qrcode,
        code_verifier,
        image_data_url,
    })
}

/// Exchange an approved device code `uid` + PKCE `code_verifier` for OAuth tokens.
pub fn pan115_open_exchange_device_code(
    transport: &dyn HttpTransport,
    endpoints: &Pan115Endpoints,
    uid: &str,
    code_verifier: &str,
    user_agent: &str,
) -> StorageResult<Pan115OpenTokens> {
    let ua = resolve_open_ua(user_agent);
    let url = open_url(&endpoints.passport_api, "open/deviceCodeToToken")?;
    let form = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("uid", uid)
        .append_pair("code_verifier", code_verifier)
        .finish();
    let request = HttpRequest::new("POST", url)
        .header("User-Agent", ua)
        .header("Accept", "application/json")
        .header("Content-Type", "application/x-www-form-urlencoded")
        .body(form);
    let response = transport.execute(request)?;
    check_http_status(response.status, "pan115_open_exchange_failed")?;
    let payload = parse_json_response(&response, "pan115_open_exchange_invalid_json")?;
    parse_tokens(&payload, "device_code_to_token")
}

/// Refresh an access token using a 115 Open `refresh_token`.
pub fn pan115_open_refresh_token(
    transport: &dyn HttpTransport,
    endpoints: &Pan115Endpoints,
    refresh_token: &str,
    user_agent: &str,
) -> StorageResult<Pan115OpenTokens> {
    let ua = resolve_open_ua(user_agent);
    let url = open_url(&endpoints.passport_api, "open/refreshToken")?;
    let form = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("refresh_token", refresh_token)
        .finish();
    let request = HttpRequest::new("POST", url)
        .header("User-Agent", ua)
        .header("Accept", "application/json")
        .header("Content-Type", "application/x-www-form-urlencoded")
        .body(form);
    let response = transport.execute(request)?;
    check_http_status(response.status, "pan115_open_refresh_failed")?;
    let payload = parse_json_response(&response, "pan115_open_refresh_invalid_json")?;
    parse_tokens(&payload, "refresh_token")
}

/// OAuth Bearer client for the official 115 Open API (`proapi.115.com/open/*`).
pub struct Pan115OpenClient {
    transport: Arc<dyn HttpTransport>,
    config: Pan115Config,
    limiter: Option<Arc<RateLimiter>>,
    downurl_limiter: Option<Arc<RateLimiter>>,
    access_token: Mutex<Option<Zeroizing<String>>>,
    refresh_token: Mutex<Option<Zeroizing<String>>>,
    on_secret_update: Option<super::SecretUpdateCallback>,
}

impl std::fmt::Debug for Pan115OpenClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pan115OpenClient")
            .field("transport", &"<injected>")
            .field("config", &self.config)
            .field("has_access_token", &self.access_token.lock().is_some())
            .field("has_refresh_token", &self.refresh_token.lock().is_some())
            .finish()
    }
}

type OpenTokenCacheEntry = (String, Option<String>);
type OpenTokenCacheMap = HashMap<String, OpenTokenCacheEntry>;

fn open_token_cache() -> &'static Mutex<OpenTokenCacheMap> {
    static CACHE: OnceLock<Mutex<OpenTokenCacheMap>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn open_refresh_lock(key: &str) -> Arc<Mutex<()>> {
    type LockMap = HashMap<String, Arc<Mutex<()>>>;
    static LOCKS: OnceLock<Mutex<LockMap>> = OnceLock::new();
    let mut map = LOCKS.get_or_init(|| Mutex::new(HashMap::new())).lock();
    map.entry(key.to_string())
        .or_insert_with(|| Arc::new(Mutex::new(())))
        .clone()
}

impl Pan115OpenClient {
    pub fn new(
        transport: impl HttpTransport + 'static,
        config: Pan115Config,
        secrets: &BTreeMap<String, String>,
    ) -> StorageResult<Self> {
        let mut access_token = secret_value(secrets, "access_token");
        let mut refresh_token = secret_value(secrets, "refresh_token");
        if access_token.is_none() && refresh_token.is_none() {
            return Err(StorageError::auth(
                "pan115_open_missing_credentials",
                "请使用 115 Open 扫码授权，或填写 access_token / refresh_token",
            ));
        }
        // Only share rotated tokens across short-lived clients when a provider key is set.
        if let Some(cache_key) = config.limiter_key.as_deref() {
            let guard = open_token_cache().lock();
            if let Some((cached_at, cached_rt)) = guard.get(cache_key) {
                let input_rt = refresh_token.as_ref().map(|z| z.as_str());
                let cache_matches_or_newer = match (input_rt, cached_rt.as_deref()) {
                    (Some(a), Some(b)) => a == b,
                    (None, Some(_)) => true,
                    (Some(_), None) => false,
                    (None, None) => true,
                };
                if cache_matches_or_newer && !cached_at.is_empty() {
                    access_token = Some(Zeroizing::new(cached_at.clone()));
                    if let Some(rt) = cached_rt {
                        refresh_token = Some(Zeroizing::new(rt.clone()));
                    }
                }
            }
        }
        let limiter = config
            .limiter_key
            .as_deref()
            .map(|k| shared_rate_limiter(k, config.limit_rate))
            .unwrap_or_else(|| RateLimiter::new(config.limit_rate));
        let downurl_limiter = if config.limit_rate.is_finite() && config.limit_rate > 0.0 {
            let down_rate = config.limit_rate.min(1.1);
            config
                .limiter_key
                .as_deref()
                .map(|k| shared_rate_limiter(&format!("{k}:downurl"), down_rate))
                .unwrap_or_else(|| RateLimiter::new(down_rate))
        } else {
            None
        };
        Ok(Self {
            transport: Arc::new(transport),
            config,
            limiter,
            downurl_limiter,
            access_token: Mutex::new(access_token),
            refresh_token: Mutex::new(refresh_token),
            on_secret_update: None,
        })
    }

    pub fn with_secret_callback(mut self, callback: super::SecretUpdateCallback) -> Self {
        self.on_secret_update = Some(callback);
        self
    }

    fn ua(&self) -> &str {
        resolve_open_ua(&self.config.user_agent)
    }

    fn current_access_token(&self) -> StorageResult<String> {
        if let Some(tok) = self.access_token.lock().as_ref() {
            if !tok.is_empty() {
                return Ok(tok.to_string());
            }
        }
        self.refresh_now()
    }

    fn refresh_now(&self) -> StorageResult<String> {
        let _refresh_guard = self.config.limiter_key.as_deref().map(open_refresh_lock);
        let _locked = _refresh_guard.as_ref().map(|m| m.lock());
        if let Some(cache_key) = self.config.limiter_key.as_deref() {
            let current_at = self.access_token.lock().as_ref().map(|z| z.to_string());
            let cached = open_token_cache().lock().get(cache_key).cloned();
            if let Some((cached_at, cached_rt)) = cached {
                if !cached_at.is_empty() && current_at.as_deref() != Some(cached_at.as_str()) {
                    *self.access_token.lock() = Some(Zeroizing::new(cached_at.clone()));
                    if let Some(rt) = cached_rt {
                        *self.refresh_token.lock() = Some(Zeroizing::new(rt));
                    }
                    return Ok(cached_at);
                }
            }
        }
        let rt = self
            .refresh_token
            .lock()
            .as_ref()
            .map(|z| z.to_string())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                StorageError::auth(
                    "pan115_open_refresh_token_missing",
                    "115 Open 访问令牌已失效且无可用 refresh_token，请重新扫码授权",
                )
            })?;
        let tokens = pan115_open_refresh_token(
            self.transport.as_ref(),
            &self.config.endpoints,
            &rt,
            self.ua(),
        )?;
        let fresh = tokens.access_token.to_string();
        let mut updates = BTreeMap::new();
        updates.insert("access_token".to_string(), fresh.clone());
        let next_rt_str = tokens.refresh_token.as_ref().map(|z| z.to_string());
        *self.access_token.lock() = Some(tokens.access_token);
        if let Some(next_rt) = tokens.refresh_token {
            updates.insert("refresh_token".to_string(), next_rt.to_string());
            *self.refresh_token.lock() = Some(next_rt);
        }
        if let Some(cache_key) = self.config.limiter_key.as_deref() {
            let mut guard = open_token_cache().lock();
            let stored_rt = next_rt_str.or(Some(rt));
            guard.insert(cache_key.to_string(), (fresh.clone(), stored_rt));
        }
        if let Some(cb) = &self.on_secret_update {
            cb(updates);
        }
        Ok(fresh)
    }

    fn execute_authorized(
        &self,
        method: &str,
        url: Url,
        form_body: Option<&str>,
        context: &str,
    ) -> StorageResult<Value> {
        if let Some(limiter) = &self.limiter {
            limiter.acquire();
        }
        let mut can_refresh = self.refresh_token.lock().is_some();
        #[cfg(not(test))]
        const RATE_BACKOFF_MS: &[u64] = &[1_000, 2_000, 4_000, 8_000];
        #[cfg(test)]
        const RATE_BACKOFF_MS: &[u64] = &[20, 40, 60, 80];
        let mut rate_retries = 0usize;
        loop {
            let token = self.current_access_token()?;
            let mut req = HttpRequest::new(method, url.clone())
                .header("Authorization", format!("Bearer {token}"))
                .header("User-Agent", self.ua())
                .header("Accept", "application/json");
            if let Some(body) = form_body {
                req = req
                    .header("Content-Type", "application/x-www-form-urlencoded")
                    .body(body.to_string());
            }
            let resp = self.transport.execute(req)?;
            if (resp.status == 401 || resp.status == 403) && can_refresh {
                can_refresh = false;
                self.refresh_now()?;
                continue;
            }
            if resp.status == 429 && rate_retries < RATE_BACKOFF_MS.len() {
                let delay = RATE_BACKOFF_MS[rate_retries];
                rate_retries += 1;
                std::thread::sleep(std::time::Duration::from_millis(delay));
                continue;
            }
            check_http_status(resp.status, "pan115_open_auth_rejected")?;
            let payload = parse_json_response(&resp, "pan115_open_invalid_json")?;
            match check_open_response(&payload, context) {
                Ok(()) => return Ok(payload),
                Err(StorageError::Http { status: 429, .. })
                    if rate_retries < RATE_BACKOFF_MS.len() =>
                {
                    let delay = RATE_BACKOFF_MS[rate_retries];
                    rate_retries += 1;
                    std::thread::sleep(std::time::Duration::from_millis(delay));
                    continue;
                }
                Err(err) if err.auth_required() && !err.code().starts_with("pan115_open_refresh_dead_") && can_refresh => {
                    can_refresh = false;
                    self.refresh_now()?;
                    continue;
                }
                Err(err) => return Err(err),
            }
        }
    }

    fn list_page(
        &self,
        cid: &str,
        parent_path: &str,
        offset: u64,
        limit: u64,
    ) -> StorageResult<(Vec<RemoteEntry>, u64, u64)> {
        let mut url = open_url(&self.config.endpoints.pro_api, "open/ufile/files")?;
        url.query_pairs_mut()
            .append_pair("cid", cid)
            .append_pair("limit", &limit.to_string())
            .append_pair("offset", &offset.to_string())
            .append_pair("show_dir", "1");
        let payload = self.execute_authorized("GET", url, None, "list")?;
        let count = value_u64(payload.get("count")).unwrap_or(0);
        let raw_offset = value_u64(payload.get("offset")).unwrap_or(offset);
        let data = match payload.get("data") {
            Some(Value::Array(arr)) => arr.as_slice(),
            Some(Value::Null) | None => &[],
            Some(_) => {
                return Err(StorageError::protocol(
                    "pan115_open_list_shape",
                    "115 Open list response has no data array",
                ));
            }
        };
        let mut entries = Vec::with_capacity(data.len());
        for item in data {
            let Some(name) = value_string(item.get("fn"))
                .or_else(|| value_string(item.get("n")))
                .filter(|n| !n.is_empty())
            else {
                continue;
            };
            let name = decode_basic_html(&name);
            let fid = value_string(item.get("fid"))
                .or_else(|| value_string(item.get("cid")))
                .unwrap_or_default();
            let pick_code = value_string(item.get("pc")).unwrap_or_default();
            let is_dir = match item.get("fc").and_then(|v| value_i64(Some(v))) {
                Some(0) => true,
                Some(1) => false,
                _ => pick_code.is_empty(),
            };
            let remote_key = if is_dir {
                fid.clone()
            } else if !pick_code.is_empty() {
                pick_code.clone()
            } else {
                fid.clone()
            };
            if remote_key.is_empty() {
                continue;
            }
            let size = if is_dir {
                None
            } else {
                value_u64(item.get("fs")).or_else(|| value_u64(item.get("s")))
            };
            let modified_ms = value_i64(item.get("upt"))
                .or_else(|| value_i64(item.get("uet")))
                .filter(|v| *v > 0)
                .map(|v| if v < 10_000_000_000 { v * 1000 } else { v });
            let etag = value_string(item.get("sha1"))
                .or_else(|| value_string(item.get("sha")))
                .filter(|s| !s.is_empty());
            let remote_path = join_display(parent_path, &name);
            entries.push(RemoteEntry {
                remote_key,
                remote_path,
                name,
                is_dir,
                size,
                modified_ms,
                etag,
                content_type: None,
                provider_file_id: Some(fid).filter(|id| !id.is_empty()),
            });
        }
        Ok((entries, raw_offset, count))
    }

    /// Paginated directory listing (`""` uses configured `root_id`, defaulting to `"0"`).
    pub fn list(&self, parent_key: &str, parent_path: &str) -> StorageResult<Vec<RemoteEntry>> {
        let cid = if !parent_key.is_empty() {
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
            let (entries, raw_offset, count) = self.list_page(cid, parent_path, offset, limit)?;
            let received = entries.len() as u64;
            output.extend(entries);
            offset = raw_offset.saturating_add(limit);
            if offset >= count {
                break;
            }
            if received == 0 {
                break;
            }
        }
        Ok(output)
    }

    /// Fetch account profile (`GET /open/user/info`).
    pub fn user_info(&self) -> StorageResult<Pan115OpenUserInfo> {
        let url = open_url(&self.config.endpoints.pro_api, "open/user/info")?;
        let payload = self.execute_authorized("GET", url, None, "user_info")?;
        let data = payload.get("data").unwrap_or(&Value::Null);
        let user_id = value_string(data.get("user_id"))
            .or_else(|| value_i64(data.get("user_id")).map(|v| v.to_string()))
            .unwrap_or_default();
        let user_name = value_string(data.get("user_name")).unwrap_or_default();
        let vip_name = value_string(data.pointer("/vip_info/level_name")).unwrap_or_default();
        Ok(Pan115OpenUserInfo {
            user_id,
            user_name,
            vip_name,
        })
    }

    /// Connectivity probe via a 1-item Open API listing request.
    pub fn check_connection(&self) -> StorageResult<usize> {
        let cid = if !self.config.root_id.trim().is_empty() {
            self.config.root_id.trim()
        } else {
            "0"
        };
        let (entries, _, _) = self.list_page(cid, "/", 0, 1)?;
        Ok(entries.len())
    }

    /// Resolve a file `pick_code` into a signed download URL via `/open/ufile/downurl`.
    pub fn download_link(&self, pick_code: &str) -> StorageResult<ResolvedLink> {
        if pick_code.trim().is_empty() {
            return Err(StorageError::invalid_config(
                "pan115_open_pickcode_missing",
                "115 Open playback needs a valid pick_code",
            ));
        }
        if let Some(limiter) = &self.downurl_limiter {
            limiter.acquire();
        }
        let url = open_url(&self.config.endpoints.pro_api, "open/ufile/downurl")?;
        let form = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("pick_code", pick_code)
            .finish();
        let payload = self.execute_authorized("POST", url, Some(&form), "downurl")?;
        let data = match payload.get("data") {
            Some(Value::Array(arr)) if arr.is_empty() => {
                return Err(StorageError::protocol(
                    "pan115_open_downurl_missing",
                    "115 Open downurl returned an empty array",
                ));
            }
            Some(v) => v,
            None => {
                return Err(StorageError::protocol(
                    "pan115_open_downurl_shape",
                    "115 Open downurl response omitted data",
                ));
            }
        };
        let download_url = find_open_download_url(data).ok_or_else(|| {
            StorageError::protocol(
                "pan115_open_downurl_missing",
                "115 Open downurl response did not contain a valid download URL",
            )
        })?;
        let parsed = Url::parse(&download_url).map_err(|_| {
            StorageError::protocol(
                "pan115_open_downurl_invalid",
                "115 Open returned an invalid download URL",
            )
        })?;
        let expiry = infer_open_url_expiry(&parsed);
        Ok(ResolvedLink::from_url(parsed)
            .with_header("User-Agent", self.ua())?
            .with_expiry_unix_ms(expiry))
    }
}

fn find_open_download_url(data: &Value) -> Option<String> {
    if let Some(direct) = data.pointer("/url/url").and_then(Value::as_str) {
        if !direct.is_empty() {
            return Some(direct.to_string());
        }
    }
    if let Some(direct) = data.get("url").and_then(Value::as_str) {
        if !direct.is_empty() {
            return Some(direct.to_string());
        }
    }
    if let Some(arr) = data.as_array() {
        for value in arr {
            if let Some(u) = value.pointer("/url/url").and_then(Value::as_str) {
                if !u.is_empty() {
                    return Some(u.to_string());
                }
            }
            if let Some(u) = value.get("url").and_then(Value::as_str) {
                if !u.is_empty() {
                    return Some(u.to_string());
                }
            }
        }
    }
    if let Some(map) = data.as_object() {
        for value in map.values() {
            if let Some(u) = value.pointer("/url/url").and_then(Value::as_str) {
                if !u.is_empty() {
                    return Some(u.to_string());
                }
            }
            if let Some(u) = value.get("url").and_then(Value::as_str) {
                if !u.is_empty() {
                    return Some(u.to_string());
                }
            }
        }
    }
    None
}

/// Provider-backed resolver for `RangeReader` using 115 Open API.
pub struct Pan115OpenResolver {
    pub client: Arc<Pan115OpenClient>,
    pub pick_code: String,
}

impl LinkResolver for Pan115OpenResolver {
    fn resolve(&self, _reason: RefreshReason) -> StorageResult<ResolvedLink> {
        self.client.download_link(&self.pick_code)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::providers::test_support::{MockResponse, MockTransport};
    use serde_json::json;

    fn cfg() -> Pan115Config {
        Pan115Config {
            page_size: 2,
            limit_rate: 0.0,
            qrcode_source: "web".into(),
            root_id: "0".into(),
            user_agent: "SonoraOpenFixture".into(),
            endpoints: Pan115Endpoints {
                web_api: "http://fixture.invalid/web".into(),
                passport_api: "http://fixture.invalid/passport".into(),
                pro_api: "http://fixture.invalid/pro".into(),
                qr_api: "http://fixture.invalid/qr".into(),
            },
            limiter_key: None,
        }
    }

    #[test]
    fn pkce_pair_is_valid_rfc7636_sha256() {
        let (verifier, challenge) = generate_pkce();
        assert_eq!(verifier.len(), 64);
        assert!(verifier.bytes().all(|b| b.is_ascii_alphanumeric()));
        assert_eq!(challenge, BASE64.encode(Sha256::digest(verifier.as_bytes())));
        assert_eq!(challenge.len(), 44);
        assert!(challenge.ends_with('='));
    }

    #[test]
    fn auth_device_code_and_token_exchange_work() {
        let fake_png = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
        let transport = MockTransport::script(vec![
            (
                "POST http://fixture.invalid/passport/open/authDeviceCode",
                MockResponse::json(json!({
                    "state": true,
                    "code": 0,
                    "data": {"uid": "open-uid", "time": 1700000000, "sign": "s1", "qrcode": "https://115.com/open/qr"}
                })),
            ),
            (
                "GET http://fixture.invalid/qr/api/1.0/web/1.0/qrcode?uid=open-uid",
                MockResponse::bytes(fake_png.clone(), "image/png"),
            ),
            (
                "POST http://fixture.invalid/passport/open/deviceCodeToToken",
                MockResponse::json(json!({
                    "state": true,
                    "code": 0,
                    "data": {"access_token": "at-1", "refresh_token": "rt-1", "expires_in": 7200}
                })),
            ),
        ]);
        let eps = cfg().endpoints;
        let qr = pan115_open_auth_device_code(&transport, &eps, "100197", "SonoraOpenFixture").unwrap();
        assert_eq!(qr.uid, "open-uid");
        assert!(qr.image_data_url.as_deref().unwrap().starts_with("data:image/png;base64,"));
        assert!(!format!("{qr:?}").contains(qr.code_verifier.as_str()));

        let tokens = pan115_open_exchange_device_code(&transport, &eps, &qr.uid, &qr.code_verifier, "SonoraOpenFixture").unwrap();
        assert_eq!(tokens.access_token.as_str(), "at-1");
        assert_eq!(tokens.refresh_token.as_deref().unwrap(), "rt-1");
        assert!(!format!("{tokens:?}").contains("at-1"));
        assert!(!format!("{tokens:?}").contains("rt-1"));
    }

    #[test]
    fn lists_paginated_open_files_and_resolves_downurl() {
        let transport = MockTransport::script(vec![
            (
                "GET http://fixture.invalid/pro/open/ufile/files?cid=0&limit=2&offset=0&show_dir=1",
                MockResponse::json(json!({
                    "state": true, "code": 0, "count": 3, "offset": 0,
                    "data": [
                        {"fid": "10", "fc": "0", "fn": "Music", "upt": 1700000000},
                        {"fid": "f1", "fc": "1", "fn": "A &amp; B.flac", "pc": "pc1", "fs": 12345, "sha1": "abc"}
                    ]
                })),
            ),
            (
                "GET http://fixture.invalid/pro/open/ufile/files?cid=0&limit=2&offset=2&show_dir=1",
                MockResponse::json(json!({
                    "state": true, "code": 0, "count": 3, "offset": 2,
                    "data": [
                        {"fid": "f2", "fc": "1", "fn": "C.mp3", "pc": "pc2", "fs": 999}
                    ]
                })),
            ),
            (
                "POST http://fixture.invalid/pro/open/ufile/downurl",
                MockResponse::json(json!({
                    "state": true, "code": 0,
                    "data": {"f1": {"file_name": "A & B.flac", "url": {"url": "https://cdn.115.example/a.flac"}}}
                })),
            ),
        ]);
        let secrets = BTreeMap::from([("access_token".into(), "at-live".into())]);
        let client = Pan115OpenClient::new(transport.clone(), cfg(), &secrets).unwrap();
        let entries = client.list("", "/").unwrap();
        assert_eq!(entries.len(), 3);
        assert!(entries[0].is_dir);
        assert_eq!(entries[0].remote_key, "10");
        assert_eq!(entries[1].name, "A & B.flac");
        assert_eq!(entries[1].remote_key, "pc1");
        assert_eq!(entries[1].size, Some(12345));
        assert_eq!(entries[1].etag.as_deref(), Some("abc"));
        let link = client.download_link("pc1").unwrap();
        assert_eq!(link.url().as_str(), "https://cdn.115.example/a.flac");
        assert_eq!(
            transport.requests()[0].headers().iter().find(|(k, _)| k == "Authorization").unwrap().1,
            "Bearer at-live"
        );
    }

    #[test]
    fn refreshes_expired_access_token_once_on_401() {
        let transport = MockTransport::script(vec![
            (
                "GET http://fixture.invalid/pro/open/ufile/files?cid=42&limit=1&offset=0&show_dir=1",
                MockResponse::json(json!({"state": false, "code": 40140125, "message": "expired"})).with_status(401),
            ),
            (
                "POST http://fixture.invalid/passport/open/refreshToken",
                MockResponse::json(json!({
                    "state": true, "code": 0,
                    "data": {"access_token": "at-new", "refresh_token": "rt-new", "expires_in": 7200}
                })),
            ),
            (
                "GET http://fixture.invalid/pro/open/ufile/files?cid=42&limit=1&offset=0&show_dir=1",
                MockResponse::json(json!({"state": true, "code": 0, "count": 0, "offset": 0, "data": []})),
            ),
        ]);
        let mut c = cfg();
        c.root_id = "42".into();
        let secrets = BTreeMap::from([
            ("access_token".into(), "at-old".into()),
            ("refresh_token".into(), "rt-old".into()),
        ]);
        let client = Pan115OpenClient::new(transport.clone(), c, &secrets).unwrap();
        assert_eq!(client.check_connection().unwrap(), 0);
        assert_eq!(
            transport.requests()[2].headers().iter().find(|(k, _)| k == "Authorization").unwrap().1,
            "Bearer at-new"
        );
    }

    #[test]
    fn refresh_token_invokes_secret_update_callback_with_rotated_tokens() {
        let transport = MockTransport::script(vec![
            (
                "GET http://fixture.invalid/pro/open/ufile/files?cid=0&limit=1&offset=0&show_dir=1",
                MockResponse::json(json!({"state": false, "code": 40140125, "message": "expired"})).with_status(401),
            ),
            (
                "POST http://fixture.invalid/passport/open/refreshToken",
                MockResponse::json(json!({
                    "state": true, "code": 0,
                    "data": {"access_token": "at-rotated", "refresh_token": "rt-rotated", "expires_in": 7200}
                })),
            ),
            (
                "GET http://fixture.invalid/pro/open/ufile/files?cid=0&limit=1&offset=0&show_dir=1",
                MockResponse::json(json!({"state": true, "code": 0, "count": 0, "offset": 0, "data": []})),
            ),
        ]);
        let captured = Arc::new(Mutex::new(BTreeMap::new()));
        let captured_cb = captured.clone();
        let secrets = BTreeMap::from([
            ("access_token".into(), "at-old".into()),
            ("refresh_token".into(), "rt-old".into()),
        ]);
        let client = Pan115OpenClient::new(transport, cfg(), &secrets)
            .unwrap()
            .with_secret_callback(Arc::new(move |updates| {
                captured_cb.lock().extend(updates);
            }));
        assert_eq!(client.check_connection().unwrap(), 0);
        let saved = captured.lock();
        assert_eq!(saved.get("access_token").map(String::as_str), Some("at-rotated"));
        assert_eq!(saved.get("refresh_token").map(String::as_str), Some("rt-rotated"));
    }

    #[test]
    fn rate_limit_770004_retries_once_without_treating_as_auth_error() {
        let transport = MockTransport::script(vec![
            (
                "GET http://fixture.invalid/pro/open/ufile/files?cid=0&limit=1&offset=0&show_dir=1",
                MockResponse::json(json!({"state": false, "code": 770004, "message": "too many requests"})),
            ),
            (
                "GET http://fixture.invalid/pro/open/ufile/files?cid=0&limit=1&offset=0&show_dir=1",
                MockResponse::json(json!({"state": true, "code": 0, "count": 0, "offset": 0, "data": []})),
            ),
        ]);
        let secrets = BTreeMap::from([("access_token".into(), "at-live".into())]);
        let client = Pan115OpenClient::new(transport.clone(), cfg(), &secrets).unwrap();
        assert_eq!(client.check_connection().unwrap(), 0);
        assert_eq!(transport.requests().len(), 2);
    }

    #[test]
    fn dead_refresh_token_40140119_returns_auth_required() {
        let transport = MockTransport::script(vec![
            (
                "GET http://fixture.invalid/pro/open/ufile/files?cid=0&limit=1&offset=0&show_dir=1",
                MockResponse::json(json!({"state": false, "code": 40140119, "message": "refresh expired"})),
            ),
        ]);
        let secrets = BTreeMap::from([
            ("access_token".into(), "at-live".into()),
            ("refresh_token".into(), "rt-dead".into()),
        ]);
        let client = Pan115OpenClient::new(transport, cfg(), &secrets).unwrap();
        let err = client.check_connection().unwrap_err();
        assert!(err.auth_required());
        assert_eq!(err.code(), "pan115_open_refresh_dead_40140119");
    }

    #[test]
    fn user_info_parses_official_open_response() {
        let transport = MockTransport::script(vec![(
            "GET http://fixture.invalid/pro/open/user/info",
            MockResponse::json(json!({
                "state": true,
                "code": 0,
                "data": {
                    "user_id": 123456,
                    "user_name": "LinxiUser",
                    "vip_info": {"level_name": "年费VIP", "expire": 1893456000}
                }
            })),
        )]);
        let secrets = BTreeMap::from([("access_token".into(), "at-live".into())]);
        let client = Pan115OpenClient::new(transport, cfg(), &secrets).unwrap();
        let info = client.user_info().unwrap();
        assert_eq!(info.user_id, "123456");
        assert_eq!(info.user_name, "LinxiUser");
        assert_eq!(info.vip_name, "年费VIP");
    }

    #[test]
    fn rate_limit_770004_retries_multiple_times_with_backoff() {
        let transport = MockTransport::script(vec![
            (
                "GET http://fixture.invalid/pro/open/ufile/files?cid=0&limit=1&offset=0&show_dir=1",
                MockResponse::json(json!({"state": false, "code": 770004, "message": "too many requests"})),
            ),
            (
                "GET http://fixture.invalid/pro/open/ufile/files?cid=0&limit=1&offset=0&show_dir=1",
                MockResponse::json(json!({"state": false, "code": 770004, "message": "too many requests"})),
            ),
            (
                "GET http://fixture.invalid/pro/open/ufile/files?cid=0&limit=1&offset=0&show_dir=1",
                MockResponse::json(json!({"state": false, "code": 770004, "message": "too many requests"})),
            ),
            (
                "GET http://fixture.invalid/pro/open/ufile/files?cid=0&limit=1&offset=0&show_dir=1",
                MockResponse::json(json!({"state": true, "code": 0, "count": 0, "offset": 0, "data": []})),
            ),
        ]);
        let secrets = BTreeMap::from([("access_token".into(), "at-live".into())]);
        let client = Pan115OpenClient::new(transport.clone(), cfg(), &secrets).unwrap();
        assert_eq!(client.check_connection().unwrap(), 0);
        assert_eq!(transport.requests().len(), 4);
    }

    #[test]
    fn find_open_download_url_supports_array_and_object_shapes() {
        let arr = json!([{ "url": { "url": "https://cdn.115.example/array.flac" } }]);
        assert_eq!(
            find_open_download_url(&arr).as_deref(),
            Some("https://cdn.115.example/array.flac")
        );
        let flat = json!([{ "url": "https://cdn.115.example/flat.flac" }]);
        assert_eq!(
            find_open_download_url(&flat).as_deref(),
            Some("https://cdn.115.example/flat.flac")
        );
        let map = json!({ "fid1": { "url": { "url": "https://cdn.115.example/map.flac" } } });
        assert_eq!(
            find_open_download_url(&map).as_deref(),
            Some("https://cdn.115.example/map.flac")
        );
    }

    #[test]
    fn open_client_uses_clean_open_ua_instead_of_legacy_115browser_ua() {
        let default_cfg = Pan115Config {
            limit_rate: 0.0,
            endpoints: cfg().endpoints,
            limiter_key: None,
            ..Default::default()
        };
        let transport = MockTransport::script(vec![(
            "POST http://fixture.invalid/pro/open/ufile/downurl",
            MockResponse::json(json!({
                "state": true,
                "code": 0,
                "data": {
                    "f1": {
                        "url": { "url": "https://cdn.115.example/song.flac?t=1999999999" }
                    }
                }
            })),
        )]);
        let secrets = BTreeMap::from([("access_token".into(), "at-live".into())]);
        let client = Pan115OpenClient::new(transport.clone(), default_cfg, &secrets).unwrap();
        let link = client.download_link("pick1").unwrap();
        assert_eq!(link.headers().get("user-agent").and_then(|v| v.to_str().ok()), Some(DEFAULT_OPEN_UA));
        assert_eq!(link.expires_at_unix_ms(), Some(1_999_999_999_000));
        let sent = transport.requests();
        assert_eq!(sent.len(), 1);
        let sent_ua = sent[0]
            .headers()
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("user-agent"))
            .map(|(_, v)| v.as_str());
        assert_eq!(sent_ua, Some(DEFAULT_OPEN_UA));
    }
}
