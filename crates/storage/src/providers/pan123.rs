//! 123 cloud drive driver following OpenList `drivers/123`.
//!
//! Implemented: password/token login, duplicate-login retry, paginated file
//! list, signed query generation and two-step download-link resolution.
//! Listing returns opaque `p123d:` directory keys and `p1231:` file keys. The
//! latter seal the file metadata required by `/file/download_info`, because
//! `open_reader` only receives the persisted `remote_key`.

use super::common::{
    config_str, config_u64, json_body, parse_json_response, safe_api_message, secret_value,
    value_i64, value_string, value_u64,
};
use crate::error::{StorageError, StorageResult};
use crate::http_range::{LinkResolver, RefreshReason, ResolvedLink};
use crate::transport::{check_http_status, HttpRequest, HttpTransport};
use crate::types::{join_display, parse_utc_rfc3339_ms, RemoteEntry};
use aes_gcm::aead::rand_core::RngCore;
use aes_gcm::aead::OsRng;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use base64::Engine as _;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sonora_core::ProviderConfig;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use url::Url;
use zeroize::Zeroizing;

const DEFAULT_API: &str = "https://yun.123pan.com/b/api";
const DEFAULT_LOGIN: &str = "https://login.123pan.com/api";
const DEFAULT_UA: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) openlist-client";
const DIR_PREFIX: &str = "p123d:";
const FILE_PREFIX: &str = "p1231:";

/// Non-secret 123 settings and endpoint overrides.
#[derive(Debug, Clone)]
pub struct Pan123Config {
    pub username: String,
    pub platform: String,
    pub root_id: String,
    pub api_base: String,
    pub login_base: String,
    pub page_size: u64,
}

impl Default for Pan123Config {
    fn default() -> Self {
        Self {
            username: String::new(),
            platform: "web".into(),
            root_id: "0".into(),
            api_base: DEFAULT_API.into(),
            login_base: DEFAULT_LOGIN.into(),
            page_size: 100,
        }
    }
}

impl Pan123Config {
    pub fn from_provider(provider: &ProviderConfig) -> Self {
        Self {
            username: config_str(provider, "username").unwrap_or("").to_string(),
            platform: config_str(provider, "platform")
                .unwrap_or("web")
                .to_string(),
            root_id: config_str(provider, "root_id").unwrap_or("0").to_string(),
            api_base: config_str(provider, "api_base")
                .unwrap_or(DEFAULT_API)
                .to_string(),
            login_base: config_str(provider, "login_base")
                .unwrap_or(DEFAULT_LOGIN)
                .to_string(),
            page_size: config_u64(provider, "page_size", 100).clamp(1, 100),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Pan123FileToken {
    id: i64,
    name: String,
    size: u64,
    etag: String,
    s3key_flag: String,
    #[serde(rename = "type")]
    kind: u64,
}

/// Authenticated 123 API client.
pub struct Pan123Client {
    transport: Arc<dyn HttpTransport>,
    config: Pan123Config,
    password: Option<Zeroizing<String>>,
    access_token: Mutex<Option<Zeroizing<String>>>,
    on_secret_update: Option<super::SecretUpdateCallback>,
}

impl std::fmt::Debug for Pan123Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pan123Client")
            .field("transport", &"<injected>")
            .field("config", &self.config)
            .field("has_password", &self.password.is_some())
            .field("has_access_token", &self.access_token.lock().is_some())
            .finish()
    }
}

/// Bitwise IEEE CRC-32 (the checksum used by 123's `timeSign`).
pub(crate) fn crc32_ieee(bytes: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for byte in bytes {
        crc ^= *byte as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }
    !crc
}

/// Convert days since Unix epoch to a proleptic Gregorian date.
fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = mp + if mp < 10 { 3 } else { -9 };
    (y + if m <= 2 { 1 } else { 0 }, m, d)
}

/// `signPath` from OpenList `drivers/123/util.go`, with the clock and random
/// number injected for deterministic tests. Inputs are Unix seconds UTC and a
/// value in `0..10_000_000`. Returns `(timeSign, "timestamp-random-dataSign")`.
pub(crate) fn sign_path_at(path: &str, unix_seconds: i64, random: u32) -> (String, String) {
    sign_with_table(
        path,
        unix_seconds,
        random % 10_000_000,
        b"adefghlmyijnopkqrstubcvwsz",
    )
}

fn sign_with_table(
    path: &str,
    unix_seconds: i64,
    random: u32,
    table: &[u8; 26],
) -> (String, String) {
    let local_seconds = unix_seconds + 8 * 3600;
    let days = local_seconds.div_euclid(86_400);
    let seconds_of_day = local_seconds.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    let hour = seconds_of_day / 3600;
    let minute = (seconds_of_day % 3600) / 60;
    let now = format!("{year:04}{month:02}{day:02}{hour:02}{minute:02}");
    let mapped: Vec<u8> = now
        .bytes()
        .map(|digit| table[(digit.saturating_sub(b'0')) as usize % table.len()])
        .collect();
    let time_sign = crc32_ieee(&mapped).to_string();
    let timestamp = unix_seconds.to_string();
    let random = random.to_string();
    let data = format!("{timestamp}|{random}|{path}|web|3|{time_sign}");
    let data_sign = crc32_ieee(data.as_bytes()).to_string();
    (time_sign, format!("{timestamp}-{random}-{data_sign}"))
}

fn endpoint_url(base: &str, pathname: &str) -> StorageResult<Url> {
    let joined = format!(
        "{}/{}",
        base.trim_end_matches('/'),
        pathname.trim_start_matches('/')
    );
    Url::parse(&joined).map_err(|_| {
        StorageError::invalid_config(
            "pan123_endpoint_invalid",
            "123 endpoint override is not a valid URL",
        )
    })
}

fn get_ci<'a>(object: &'a Value, names: &[&str]) -> Option<&'a Value> {
    let map = object.as_object()?;
    for name in names {
        if let Some(value) = map.get(*name) {
            return Some(value);
        }
    }
    None
}

impl Pan123Client {
    pub fn new(
        transport: impl HttpTransport + 'static,
        config: Pan123Config,
        secrets: &BTreeMap<String, String>,
    ) -> StorageResult<Self> {
        let password = secret_value(secrets, "password");
        let access_token = secret_value(secrets, "access_token");
        if password.is_none() && access_token.is_none() {
            return Err(StorageError::auth(
                "pan123_missing_credentials",
                "provide a 123 access_token, or username and password",
            ));
        }
        if access_token.is_none() && config.username.trim().is_empty() {
            return Err(StorageError::auth(
                "pan123_username_missing",
                "123 password login requires the public 'username' config field",
            ));
        }
        Ok(Self {
            transport: Arc::new(transport),
            config,
            password,
            access_token: Mutex::new(access_token),
            on_secret_update: None,
        })
    }

    pub fn with_secret_callback(mut self, callback: super::SecretUpdateCallback) -> Self {
        self.on_secret_update = Some(callback);
        self
    }

    fn login(&self) -> StorageResult<Zeroizing<String>> {
        let password = self.password.as_ref().ok_or_else(|| {
            StorageError::auth(
                "pan123_relogin_credentials_missing",
                "123 access token expired and no password is stored for re-login",
            )
        })?;
        let username = self.config.username.trim();
        if username.is_empty() {
            return Err(StorageError::auth(
                "pan123_relogin_credentials_missing",
                "123 access token expired and username is empty",
            ));
        }
        let url = endpoint_url(&self.config.login_base, "user/sign_in")?;
        let body = if username.contains('@') {
            json!({"mail": username, "password": password.as_str(), "type": 2})
        } else {
            json!({"passport": username, "password": password.as_str(), "remember": true})
        };
        let request = HttpRequest::new("POST", url)
            .header("origin", "https://yun.123pan.com")
            .header("referer", "https://yun.123pan.com/")
            .header("user-agent", "Dart/2.19(dart:io)-openlist")
            .header("platform", self.config.platform.as_str())
            .header("app-version", "3")
            .header("Content-Type", "application/json")
            .body(json_body(&body)?);
        let response = self.transport.execute(request)?;
        let payload = parse_json_response(&response, "pan123_login_invalid_json")?;
        let code = value_i64(get_ci(&payload, &["code"])).unwrap_or(-1);
        if !(200..300).contains(&response.status) || code != 200 {
            let message = safe_api_message(
                get_ci(&payload, &["message", "msg"]),
                "123 login was rejected",
            );
            if matches!(code, 401 | 403) || matches!(response.status, 401 | 403) {
                return Err(StorageError::auth(
                    "pan123_login_rejected",
                    format!("123 rejected the username/password login ({message})"),
                ));
            }
            return Err(StorageError::protocol(
                "pan123_login_failed",
                format!("123 login failed: {message} (code {code})"),
            ));
        }
        let token = payload
            .pointer("/data/token")
            .and_then(Value::as_str)
            .filter(|token| !token.is_empty())
            .ok_or_else(|| {
                StorageError::protocol(
                    "pan123_login_token_missing",
                    "123 login response omitted data.token",
                )
            })?;
        let token = Zeroizing::new(token.to_string());
        *self.access_token.lock() = Some(Zeroizing::new(token.to_string()));
        if let Some(cb) = &self.on_secret_update {
            cb(BTreeMap::from([("access_token".to_string(), token.to_string())]));
        }
        Ok(token)
    }

    fn current_token(&self) -> StorageResult<Zeroizing<String>> {
        if let Some(token) = self.access_token.lock().as_ref() {
            return Ok(Zeroizing::new(token.to_string()));
        }
        self.login()
    }

    fn request(
        &self,
        method: &str,
        pathname: &str,
        query: &[(String, String)],
        body: Option<&Value>,
    ) -> StorageResult<Value> {
        for attempt in 0..2u8 {
            let token = self.current_token()?;
            let mut url = endpoint_url(&self.config.api_base, pathname)?;
            {
                let mut pairs = url.query_pairs_mut();
                for (key, value) in query {
                    pairs.append_pair(key, value);
                }
            }
            let path = url.path().to_string();
            let unix_seconds = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|duration| duration.as_secs() as i64)
                .unwrap_or(0);
            let random = (OsRng.next_u64() % 10_000_000) as u32;
            let (key, value) = sign_path_at(&path, unix_seconds, random);
            url.query_pairs_mut().append_pair(&key, &value);
            let mut request = HttpRequest::new(method, url)
                .header("origin", "https://yun.123pan.com")
                .header("referer", "https://yun.123pan.com/")
                .header("authorization", format!("Bearer {}", token.as_str()))
                .header("user-agent", DEFAULT_UA)
                .header("platform", self.config.platform.as_str())
                .header("app-version", "3")
                .header("Accept", "application/json");
            if let Some(body) = body {
                request = request
                    .header("Content-Type", "application/json")
                    .body(json_body(body)?);
            }
            let response = self.transport.execute(request)?;
            let payload: Option<Value> = serde_json::from_slice(&response.body).ok();
            if let Some(payload) = payload {
                let code = value_i64(get_ci(&payload, &["code"])).unwrap_or(-1);
                if code == 0 && (200..300).contains(&response.status) {
                    return Ok(payload);
                }
                if (code == 401 || response.status == 401)
                    && attempt == 0
                    && self.password.is_some()
                {
                    let _ = self.login()?;
                    continue;
                }
                let message = safe_api_message(
                    get_ci(&payload, &["message", "msg"]),
                    "123 API request was rejected",
                );
                if code == 401 || code == 403 || matches!(response.status, 401 | 403) {
                    return Err(StorageError::auth(
                        "pan123_auth_rejected",
                        format!("123 rejected the session ({message})"),
                    ));
                }
                return Err(StorageError::protocol(
                    "pan123_api_rejected",
                    format!("123 API rejected the request: {message} (code {code})"),
                ));
            }
            if response.status == 401 && attempt == 0 && self.password.is_some() {
                let _ = self.login()?;
                continue;
            }
            check_http_status(response.status, "pan123_auth_rejected")?;
            return Err(StorageError::protocol(
                "pan123_invalid_json",
                "123 API returned invalid JSON",
            ));
        }
        Err(StorageError::auth(
            "pan123_auth_rejected",
            "123 rejected a freshly refreshed login token",
        ))
    }

    fn directory_id(remote_key: &str) -> StorageResult<String> {
        let trimmed = remote_key.trim();
        if trimmed.is_empty() || trimmed == "/" {
            return Ok("0".into());
        }
        let id = trimmed.strip_prefix(DIR_PREFIX).unwrap_or(trimmed);
        if id.is_empty() || !id.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(StorageError::invalid_config(
                "pan123_directory_key_invalid",
                "expected a directory remote_key returned by list_entries, or a numeric folder ID",
            ));
        }
        Ok(id.to_string())
    }

    fn list_page(
        &self,
        parent_id: &str,
        parent_path: &str,
        page: u64,
        limit: u64,
    ) -> StorageResult<(Vec<RemoteEntry>, Option<String>)> {
        let query: Vec<(String, String)> = vec![
            ("driveId".into(), "0".into()),
            ("limit".into(), limit.to_string()),
            ("next".into(), "0".into()),
            ("orderBy".into(), "file_id".into()),
            ("orderDirection".into(), "desc".into()),
            ("parentFileId".into(), parent_id.to_string()),
            ("trashed".into(), "false".into()),
            ("SearchData".into(), String::new()),
            ("Page".into(), page.to_string()),
            ("OnlyLookAbnormalFile".into(), "0".into()),
            ("event".into(), "homeListFile".into()),
            ("operateType".into(), "4".into()),
            ("inDirectSpace".into(), "false".into()),
        ];
        let payload = self.request("GET", "/file/list/new", &query, None)?;
        let data = payload.get("data").ok_or_else(|| {
            StorageError::protocol("pan123_list_shape", "123 list response has no data object")
        })?;
        let list = get_ci(data, &["InfoList", "infoList"])
            .and_then(Value::as_array)
            .ok_or_else(|| {
                StorageError::protocol(
                    "pan123_list_shape",
                    "123 list response has no data.InfoList array",
                )
            })?;
        let next = get_ci(data, &["Next", "next"])
            .and_then(|value| match value {
                Value::String(text) if !text.is_empty() => Some(text.clone()),
                Value::Number(number) => Some(number.to_string()),
                _ => None,
            })
            .filter(|value| value != "-1");
        let mut entries = Vec::with_capacity(list.len());
        for file in list {
            let Some(id) = value_i64(get_ci(file, &["FileId", "fileId"])) else {
                continue;
            };
            if id <= 0 {
                continue;
            }
            let name = value_string(get_ci(file, &["FileName", "fileName"])).unwrap_or_default();
            if name.is_empty() {
                continue;
            }
            let kind = value_u64(get_ci(file, &["Type", "type"])).unwrap_or(0);
            let is_dir = kind == 1;
            let size = value_u64(get_ci(file, &["Size", "size"])).unwrap_or(0);
            let etag = value_string(get_ci(file, &["Etag", "etag"])).unwrap_or_default();
            let modified_ms = get_ci(file, &["UpdateAt", "updateAt"])
                .and_then(Value::as_str)
                .and_then(parse_utc_rfc3339_ms);
            let remote_key = if is_dir {
                format!("{DIR_PREFIX}{id}")
            } else {
                let token = Pan123FileToken {
                    id,
                    name: name.clone(),
                    size,
                    etag: etag.clone(),
                    s3key_flag: value_string(get_ci(file, &["S3KeyFlag", "s3KeyFlag"]))
                        .unwrap_or_default(),
                    kind,
                };
                let encoded = serde_json::to_vec(&token).map_err(|_| {
                    StorageError::protocol(
                        "pan123_key_encoding_failed",
                        "123 file metadata could not be encoded",
                    )
                })?;
                format!("{FILE_PREFIX}{}", URL_SAFE_NO_PAD.encode(encoded))
            };
            entries.push(RemoteEntry {
                remote_path: join_display(parent_path, &name),
                remote_key,
                name,
                is_dir,
                size: if is_dir { None } else { Some(size) },
                modified_ms,
                etag: Some(etag).filter(|value| !value.is_empty()),
                content_type: None,
                provider_file_id: Some(id.to_string()),
            });
        }
        Ok((entries, next))
    }

    /// Paginated listing. `parent_key` is a `p123d:` key, a numeric folder ID,
    /// or empty/`/` for the configured root.
    pub fn list(&self, parent_key: &str, parent_path: &str) -> StorageResult<Vec<RemoteEntry>> {
        let parent = if parent_key.trim().is_empty() || parent_key.trim() == "/" {
            Self::directory_id(&self.config.root_id)?
        } else {
            Self::directory_id(parent_key)?
        };
        let limit = self.config.page_size.max(1);
        let mut next: Option<String> = None;
        let mut seen = BTreeSet::new();
        let mut output = Vec::new();
        for page in 1u64..=10_000 {
            let (entries, next_page) = self.list_page(&parent, parent_path, page, limit)?;
            if entries.is_empty() {
                break;
            }
            output.extend(entries);
            match next_page {
                Some(token) if Some(&token) != next.as_ref() => {
                    if !seen.insert(token.clone()) {
                        return Err(StorageError::protocol(
                            "pan123_pagination_repeated",
                            "123 repeated a pagination cursor",
                        ));
                    }
                    next = Some(token);
                }
                _ => break,
            }
        }
        Ok(output)
    }

    pub fn check_connection(&self) -> StorageResult<usize> {
        let parent = Self::directory_id(&self.config.root_id)?;
        let (entries, _) = self.list_page(&parent, "/", 1, 1)?;
        Ok(entries.len())
    }

    fn decode_file_key(remote_key: &str) -> StorageResult<Pan123FileToken> {
        let encoded = remote_key.strip_prefix(FILE_PREFIX).ok_or_else(|| {
            StorageError::invalid_config(
                "pan123_file_key_invalid",
                "123 playback requires the sealed file remote_key returned by list_entries",
            )
        })?;
        let bytes = URL_SAFE_NO_PAD.decode(encoded).map_err(|_| {
            StorageError::invalid_config(
                "pan123_file_key_invalid",
                "123 file remote_key is not valid Base64",
            )
        })?;
        let token: Pan123FileToken = serde_json::from_slice(&bytes).map_err(|_| {
            StorageError::invalid_config(
                "pan123_file_key_invalid",
                "123 file remote_key metadata is invalid",
            )
        })?;
        if token.id <= 0 {
            return Err(StorageError::invalid_config(
                "pan123_file_key_invalid",
                "123 file remote_key has an invalid file ID",
            ));
        }
        Ok(token)
    }

    /// Resolve a sealed file key through `/file/download_info`, unwrap the
    /// optional Base64 `params` URL and follow the signed redirect without
    /// downloading the media body.
    pub fn download_link(&self, remote_key: &str) -> StorageResult<ResolvedLink> {
        let token = Self::decode_file_key(remote_key)?;
        let file_id = token.id;
        let body = json!({
            "driveId": 0,
            "etag": token.etag,
            "fileId": file_id,
            "fileName": token.name,
            "s3keyFlag": token.s3key_flag,
            "size": token.size,
            "type": token.kind,
        });
        let payload = self.request("POST", "/file/download_info", &[], Some(&body))?;
        let data = payload.get("data").ok_or_else(|| {
            StorageError::protocol(
                "pan123_download_info_missing",
                "123 download_info response has no data",
            )
        })?;
        let raw_url = get_ci(data, &["DownloadUrl", "downloadUrl"])
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| {
                StorageError::protocol(
                    "pan123_download_url_missing",
                    "123 download_info response did not contain DownloadUrl",
                )
            })?;
        let original = Url::parse(raw_url).map_err(|_| {
            StorageError::protocol(
                "pan123_download_url_invalid",
                "123 returned an invalid download URL",
            )
        })?;
        let mut target = original.clone();
        if let Some(encoded) = original
            .query_pairs()
            .find(|(key, _)| key == "params")
            .map(|(_, value)| value.into_owned())
            .filter(|value| !value.is_empty())
        {
            let decoded = STANDARD.decode(encoded.as_bytes()).map_err(|_| {
                StorageError::protocol(
                    "pan123_download_params_invalid",
                    "123 download URL params was not valid Base64",
                )
            })?;
            let decoded = String::from_utf8(decoded).map_err(|_| {
                StorageError::protocol(
                    "pan123_download_params_invalid",
                    "123 download URL params was not UTF-8",
                )
            })?;
            target = Url::parse(decoded.trim()).map_err(|_| {
                StorageError::protocol(
                    "pan123_download_params_invalid",
                    "123 download URL params did not contain a URL",
                )
            })?;
        }
        let referer_for_request = "https://yun.123pan.com/";
        let referer_for_media = format!(
            "{}://{}/",
            original.scheme(),
            original.host_str().unwrap_or_default()
        );
        let response = self.transport.execute(
            HttpRequest::new("GET", target.clone()).header("Referer", referer_for_request),
        )?;
        let final_url = if matches!(response.status, 301 | 302 | 303 | 307 | 308) {
            let location = response.header("location").ok_or_else(|| {
                StorageError::protocol(
                    "pan123_redirect_missing",
                    "123 redirect response omitted Location",
                )
            })?;
            target.join(location).map_err(|_| {
                StorageError::protocol(
                    "pan123_redirect_invalid",
                    "123 returned an invalid redirect Location",
                )
            })?
        } else if (200..300).contains(&response.status) {
            let payload = parse_json_response(&response, "pan123_redirect_invalid_json")?;
            let redirect = payload
                .pointer("/data/redirect_url")
                .and_then(Value::as_str)
                .or_else(|| payload.get("redirect_url").and_then(Value::as_str))
                .filter(|value| !value.is_empty())
                .ok_or_else(|| {
                    StorageError::protocol(
                        "pan123_redirect_url_missing",
                        "123 redirect step did not return data.redirect_url",
                    )
                })?;
            target.join(redirect).map_err(|_| {
                StorageError::protocol(
                    "pan123_redirect_invalid",
                    "123 returned an invalid redirect_url",
                )
            })?
        } else {
            check_http_status(response.status, "pan123_download_rejected")?;
            return Err(StorageError::protocol(
                "pan123_redirect_unexpected",
                "123 redirect step returned an unexpected status",
            ));
        };
        if !matches!(final_url.scheme(), "http" | "https") {
            return Err(StorageError::protocol(
                "pan123_redirect_invalid",
                "123 redirect did not lead to an HTTP(S) URL",
            ));
        }
        ResolvedLink::new(final_url, vec![("Referer".into(), referer_for_media)])
    }
}

/// Provider-backed resolver used by `RangeReader`.
pub struct Pan123Resolver {
    pub client: Arc<Pan123Client>,
    pub remote_key: String,
}

impl LinkResolver for Pan123Resolver {
    fn resolve(&self, _reason: RefreshReason) -> StorageResult<ResolvedLink> {
        self.client.download_link(&self.remote_key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::providers::test_support::{MockResponse, MockTransport};
    use parking_lot::Mutex as ParkingMutex;
    use std::collections::VecDeque;

    fn config() -> Pan123Config {
        Pan123Config {
            username: "fixture@example.invalid".into(),
            platform: "web".into(),
            root_id: "0".into(),
            api_base: "http://fixture.invalid/b/api".into(),
            login_base: "http://fixture.invalid/login/api".into(),
            page_size: 100,
        }
    }

    fn secrets() -> BTreeMap<String, String> {
        BTreeMap::from([
            ("password".into(), "shh-password".into()),
            ("access_token".into(), "tok-existing".into()),
        ])
    }

    #[test]
    fn crc_and_cst_signature_match_reference_algorithm_vector() {
        let (key, value) = sign_path_at("/b/api/file/list/new", 0, 1234567);
        assert_eq!(
            sign_path_at("/b/api/file/list/new", 0, 1234567),
            (key.clone(), value.clone())
        );
        assert_eq!(crc32_ieee(b"123456789"), 0xcbf4_3926);
        // 1970-01-01 08:00 in UTC+8 -> 197001010800 -> dimaadadayaa.
        assert_eq!(key, crc32_ieee(b"dimaadadayaa").to_string());
        // Also cross-checked against Python's zlib.crc32 implementation.
        assert_eq!(key, "1179791026");
        assert_eq!(value, "0-1234567-4148442573");
    }

    #[test]
    fn login_list_and_sealed_file_keys_use_reference_requests() {
        let responses = Arc::new(ParkingMutex::new(VecDeque::from([
            MockResponse::json(json!({"code":400,"message":"expired"})).with_status(401),
            MockResponse::json(json!({"code":200,"data":{"token":"tok-fresh"}})),
            MockResponse::json(json!({"code":0,"data":{"Next":"2","Total":2,"InfoList":[
                {"FileName":"Music","FileId":10,"Type":1,"Size":0,"Etag":"","S3KeyFlag":"","UpdateAt":"2024-01-02T03:04:05+08:00"},
                {"FileName":"第一首.flac","FileId":20,"Type":0,"Size":321,"Etag":"etag-20","S3KeyFlag":"flag-20","UpdateAt":"2024-01-02T03:04:05.123Z"}
            ]}})),
            MockResponse::json(json!({"code":0,"data":{"Next":"-1","Total":2,"InfoList":[
                {"FileName":"Second.mp3","FileId":21,"Type":0,"Size":11,"Etag":"etag-21","S3KeyFlag":"flag-21"}
            ]}})),
        ])));
        let queue = responses.clone();
        let transport = MockTransport::dynamic(move |request| {
            if request.method() == "POST" && request.url().path().ends_with("/file/download_info") {
                return MockResponse::json(json!({"code":0,"data":{
                    "DownloadUrl": format!("https://cdn.fixture.invalid/start?params={}", STANDARD.encode("https://cdn.fixture.invalid/redirect?x=1"))
                }}));
            }
            if request.url().host_str() == Some("cdn.fixture.invalid") && request.method() == "GET"
            {
                return MockResponse::json(json!({}))
                    .with_status(302)
                    .with_header("Location", "https://cdn.fixture.invalid/redirect?x=1");
            }
            queue.lock().pop_front().expect("scripted 123 response")
        });
        let client = Pan123Client::new(transport.clone(), config(), &secrets()).unwrap();
        let entries = client.list("", "/").unwrap();
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].remote_key, "p123d:10");
        assert!(entries[0].is_dir);
        assert_eq!(entries[2].name, "Second.mp3");
        let token = Pan123Client::decode_file_key(&entries[1].remote_key).unwrap();
        assert_eq!(token.id, 20);
        assert_eq!(token.s3key_flag, "flag-20");
        assert_eq!(entries[1].size, Some(321));
        let requests = transport.requests();
        assert_eq!(requests.len(), 4);
        assert_eq!(requests[0].url().path(), "/b/api/file/list/new");
        assert_eq!(
            requests[0]
                .headers()
                .iter()
                .find(|(k, _)| k == "authorization")
                .unwrap()
                .1,
            "Bearer tok-existing"
        );
        let login: Value = serde_json::from_slice(requests[1].body_bytes().unwrap()).unwrap();
        assert_eq!(
            login,
            json!({"mail":"fixture@example.invalid","password":"shh-password","type":2})
        );
        assert_eq!(
            requests[2]
                .headers()
                .iter()
                .find(|(k, _)| k == "authorization")
                .unwrap()
                .1,
            "Bearer tok-fresh"
        );
        assert!(requests[0]
            .url()
            .query()
            .unwrap()
            .contains("parentFileId=0"));
        assert!(requests[3].url().query().unwrap().contains("Page=2"));
        assert!(requests[0].url().query_pairs().any(|(key, value)| {
            !key.is_empty()
                && key.len() <= 10
                && key.bytes().all(|byte| byte.is_ascii_digit())
                && value.split('-').count() == 3
                && value
                    .split('-')
                    .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
        }));
        assert!(!format!("{client:?}").contains("tok-fresh"));
        assert!(!format!("{client:?}").contains("shh-password"));

        // Resolve the second file using its sealed token, then the scripted
        // download_info + redirect replies.
        let link = client.download_link(&entries[1].remote_key).unwrap();
        assert_eq!(
            link.url().as_str(),
            "https://cdn.fixture.invalid/redirect?x=1"
        );
        assert_eq!(
            link.headers().get("Referer").unwrap(),
            "https://cdn.fixture.invalid/"
        );
        let requests = transport.requests();
        assert_eq!(requests.len(), 6);
        let download_info: Value =
            serde_json::from_slice(requests[4].body_bytes().unwrap()).unwrap();
        assert_eq!(download_info["fileId"], 20);
        assert_eq!(download_info["s3keyFlag"], "flag-20");
        assert_eq!(download_info["etag"], "etag-20");
        assert_eq!(
            requests[5].url().as_str(),
            "https://cdn.fixture.invalid/redirect?x=1"
        );
        assert_eq!(
            requests[5]
                .headers()
                .iter()
                .find(|(k, _)| k == "Referer")
                .unwrap()
                .1,
            "https://yun.123pan.com/"
        );
    }

    #[test]
    fn missing_credentials_and_unaligned_directory_tokens_are_typed() {
        let err =
            Pan123Client::new(MockTransport::empty(), config(), &BTreeMap::new()).unwrap_err();
        assert!(err.auth_required());
        assert_eq!(err.code(), "pan123_missing_credentials");
        assert!(Pan123Client::directory_id("p1231:not-a-dir").is_err());
        assert_eq!(Pan123Client::directory_id("p123d:42").unwrap(), "42");
    }

    #[test]
    fn relogins_once_on_empty_body_401() {
        let responses = Arc::new(ParkingMutex::new(VecDeque::from([
            MockResponse::bytes(Vec::new(), "text/plain").with_status(401),
            MockResponse::json(json!({"code":200,"data":{"token":"tok-fresh"}})),
            MockResponse::json(json!({"code":0,"data":{"Next":"-1","Total":1,"InfoList":[
                {"FileName":"Track.flac","FileId":30,"Type":0,"Size":123,"Etag":"etag-30","S3KeyFlag":"flag-30"}
            ]}})),
        ])));
        let queue = responses.clone();
        let transport = MockTransport::dynamic(move |_request| {
            queue.lock().pop_front().expect("scripted 123 response")
        });
        let client = Pan123Client::new(transport.clone(), config(), &secrets()).unwrap();
        let entries = client.list("", "/").unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].name, "Track.flac");
        let requests = transport.requests();
        assert_eq!(requests.len(), 3);
        assert_eq!(
            requests[2]
                .headers()
                .iter()
                .find(|(k, _)| k == "authorization")
                .unwrap()
                .1,
            "Bearer tok-fresh"
        );
    }
}
