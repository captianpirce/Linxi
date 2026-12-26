//! Helpers shared by protocol drivers. Nothing here logs or formats secrets.

use crate::error::{truncate_message, StorageError, StorageResult};
use crate::transport::HttpResponse;
use parking_lot::Mutex;
use serde_json::Value;
use sonora_core::ProviderConfig;
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

pub(crate) fn config_str<'a>(provider: &'a ProviderConfig, key: &str) -> Option<&'a str> {
    provider
        .config
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
}

pub(crate) fn config_u64(provider: &ProviderConfig, key: &str, default: u64) -> u64 {
    match provider.config.get(key) {
        Some(Value::Number(number)) => number
            .as_u64()
            .or_else(|| number.as_f64().filter(|v| *v >= 0.0).map(|v| v as u64))
            .unwrap_or(default),
        Some(Value::String(text)) => text.trim().parse().unwrap_or(default),
        _ => default,
    }
}

pub(crate) fn config_f64(provider: &ProviderConfig, key: &str, default: f64) -> f64 {
    match provider.config.get(key) {
        Some(Value::Number(number)) => number.as_f64().unwrap_or(default),
        Some(Value::String(text)) => text.trim().parse().unwrap_or(default),
        _ => default,
    }
}

pub(crate) fn secret_value(
    secrets: &BTreeMap<String, String>,
    key: &str,
) -> Option<Zeroizing<String>> {
    secrets
        .get(key)
        .filter(|value| !value.trim().is_empty())
        .map(|value| Zeroizing::new(value.clone()))
}

/// Trim a display-safe API message and remove control characters.
pub(crate) fn safe_api_message(value: Option<&Value>, fallback: &str) -> String {
    let text = match value {
        Some(Value::String(text)) => text.as_str(),
        _ => fallback,
    };
    let sanitized = truncate_message(text, 160);
    if sanitized.is_empty() {
        fallback.into()
    } else {
        sanitized
    }
}

/// Serialize a JSON body; a failure here means the request cannot be formed.
pub(crate) fn json_body(value: &Value) -> StorageResult<Vec<u8>> {
    serde_json::to_vec(value).map_err(|_| {
        StorageError::invalid_config(
            "request_json_failed",
            "request body could not be serialized",
        )
    })
}

pub(crate) fn parse_json_response(response: &HttpResponse, code: &str) -> StorageResult<Value> {
    serde_json::from_slice(&response.body)
        .map_err(|_| StorageError::protocol(code, "remote service returned invalid JSON"))
}

/// Parse numbers encoded as either JSON numbers or decimal strings.
pub(crate) fn value_i64(value: Option<&Value>) -> Option<i64> {
    match value? {
        Value::Number(number) => number
            .as_i64()
            .or_else(|| number.as_f64().map(|v| v as i64)),
        Value::String(text) => text.trim().parse::<i64>().ok().or_else(|| {
            text.trim()
                .parse::<f64>()
                .ok()
                .filter(|v| v.is_finite())
                .map(|v| v as i64)
        }),
        _ => None,
    }
}

pub(crate) fn value_u64(value: Option<&Value>) -> Option<u64> {
    value_i64(value).and_then(|v| u64::try_from(v).ok())
}

pub(crate) fn value_string(value: Option<&Value>) -> Option<String> {
    match value? {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        _ => None,
    }
}

/// Update selected cookie keys from `Set-Cookie` response headers, preserving
/// unrelated cookies. Quark uses this for rotating `__puus`/`__pus` values.
pub(crate) fn update_cookie_from_headers(
    cookie: &mut String,
    response: &HttpResponse,
    names: &[&str],
) {
    for header in response.headers_all("set-cookie") {
        let first = header.split(';').next().unwrap_or("").trim();
        let Some((name, value)) = first.split_once('=') else {
            continue;
        };
        if !names
            .iter()
            .any(|wanted| wanted.eq_ignore_ascii_case(name.trim()))
        {
            continue;
        }
        replace_cookie(cookie, name.trim(), value.trim());
    }
}

/// Apply every `Set-Cookie` value's first `name=value` pair to a cookie header.
pub(crate) fn apply_all_response_cookies(cookie: &mut String, response: &HttpResponse) {
    for header in response.headers_all("set-cookie") {
        let first = header.split(';').next().unwrap_or("").trim();
        if let Some((name, value)) = first.split_once('=') {
            if !name.trim().is_empty() {
                replace_cookie(cookie, name.trim(), value.trim());
            }
        }
    }
}

fn replace_cookie(cookie: &mut String, name: &str, value: &str) {
    let mut parts: Vec<String> = cookie
        .split(';')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(str::to_string)
        .collect();
    let mut replaced = false;
    for part in &mut parts {
        if part
            .split_once('=')
            .is_some_and(|(key, _)| key.trim().eq_ignore_ascii_case(name))
        {
            *part = format!("{name}={value}");
            replaced = true;
        }
    }
    if !replaced {
        parts.push(format!("{name}={value}"));
    }
    *cookie = parts.join("; ");
}

/// Reservation-based synchronous rate limiter. The mutex is never held while
/// sleeping, so multiple threads obtain distinct evenly spaced slots.
pub(crate) struct RateLimiter {
    next: Mutex<Option<Instant>>,
    interval: Duration,
}

impl RateLimiter {
    pub(crate) fn new(requests_per_second: f64) -> Option<Arc<Self>> {
        if !requests_per_second.is_finite() || requests_per_second <= 0.0 {
            return None;
        }
        let seconds = 1.0 / requests_per_second;
        let interval = Duration::try_from_secs_f64(seconds).unwrap_or(Duration::from_secs(1));
        Some(Arc::new(Self {
            next: Mutex::new(None),
            interval,
        }))
    }

    pub(crate) fn acquire(&self) {
        if self.interval.is_zero() {
            return;
        }
        let now = Instant::now();
        let slot = {
            let mut next = self.next.lock();
            let slot = match *next {
                Some(existing) if existing > now => existing,
                _ => now,
            };
            *next = Some(slot + self.interval);
            slot
        };
        if slot > now {
            std::thread::sleep(slot - now);
        }
    }
}

/// Return a process-wide rate limiter shared across all short-lived provider
/// client instances for the same `key`, replacing it only if `requests_per_second`
/// changes. Returns `None` when pacing is disabled (`<= 0` or non-finite).
pub(crate) fn shared_rate_limiter(key: &str, requests_per_second: f64) -> Option<Arc<RateLimiter>> {
    if !requests_per_second.is_finite() || requests_per_second <= 0.0 {
        return None;
    }
    let interval = Duration::try_from_secs_f64(1.0 / requests_per_second)
        .unwrap_or(Duration::from_secs(1));
    let interval_nanos = interval.as_nanos();
    type LimiterRegistry = HashMap<String, (u128, Arc<RateLimiter>)>;
    static REGISTRY: OnceLock<Mutex<LimiterRegistry>> = OnceLock::new();
    let mut map = REGISTRY.get_or_init(|| Mutex::new(HashMap::new())).lock();
    if let Some((existing_nanos, limiter)) = map.get(key) {
        if *existing_nanos == interval_nanos {
            return Some(limiter.clone());
        }
    }
    let limiter = Arc::new(RateLimiter {
        next: Mutex::new(None),
        interval,
    });
    map.insert(key.to_string(), (interval_nanos, limiter.clone()));
    Some(limiter)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotating_cookie_replaces_only_named_values() {
        let mut cookie = "foo=1; __puus=old; bar=2".to_string();
        replace_cookie(&mut cookie, "__puus", "new");
        assert_eq!(cookie, "foo=1; __puus=new; bar=2");
    }

    #[test]
    fn numeric_values_tolerate_strings() {
        assert_eq!(value_i64(Some(&Value::String("42".into()))), Some(42));
        assert_eq!(value_u64(Some(&Value::Number(7.into()))), Some(7));
        assert_eq!(value_i64(Some(&Value::String("-".into()))), None);
    }

    #[test]
    fn shared_rate_limiter_reuses_instance_per_key_and_updates_on_rate_change() {
        let a = shared_rate_limiter("test-shared-rl-1", 2.0).unwrap();
        let b = shared_rate_limiter("test-shared-rl-1", 2.0).unwrap();
        assert!(Arc::ptr_eq(&a, &b));
        let c = shared_rate_limiter("test-shared-rl-1", 1.0).unwrap();
        assert!(!Arc::ptr_eq(&a, &c));
        assert!(shared_rate_limiter("test-shared-rl-off", 0.0).is_none());
    }
}
