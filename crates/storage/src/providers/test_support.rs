//! Offline scripted transport and provider builders for storage unit tests.

use crate::transport::{HttpRequest, HttpResponse, HttpTransport};
use crate::StorageError;
use parking_lot::Mutex;
use serde_json::Value;
use sonora_core::{OnlineState, ProviderCategory, ProviderConfig, ProviderSubtype};
use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;

pub(crate) fn provider(subtype: ProviderSubtype, setting: Option<(&str, &str)>) -> ProviderConfig {
    let mut config = BTreeMap::new();
    if let Some((key, value)) = setting {
        config.insert(key.to_string(), Value::String(value.to_string()));
    }
    ProviderConfig {
        id: "fixture-provider".into(),
        category: if subtype == ProviderSubtype::Local {
            ProviderCategory::Local
        } else if subtype == ProviderSubtype::Smb
            || subtype == ProviderSubtype::SmbMounted
            || subtype == ProviderSubtype::WebdavNas
        {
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

/// Builder for a scripted response.
pub(crate) struct MockResponse {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl MockResponse {
    pub(crate) fn json(value: Value) -> Self {
        Self {
            status: 200,
            headers: vec![("Content-Type".into(), "application/json".into())],
            body: serde_json::to_vec(&value).unwrap_or_default(),
        }
    }

    pub(crate) fn bytes(body: Vec<u8>, content_type: &str) -> Self {
        Self {
            status: 200,
            headers: vec![("Content-Type".into(), content_type.into())],
            body,
        }
    }

    pub(crate) fn with_status(mut self, status: u16) -> Self {
        self.status = status;
        self
    }

    pub(crate) fn with_header(mut self, name: &str, value: &str) -> Self {
        self.headers.push((name.to_string(), value.to_string()));
        self
    }
}

enum Mode {
    Script(Mutex<VecDeque<(String, MockResponse)>>),
    Dynamic(Arc<dyn Fn(&HttpRequest) -> MockResponse + Send + Sync>),
}

/// Transport double that records every request and replays exact-URL scripts
/// or a dynamic closure (useful for protocols with time-dependent signatures).
#[derive(Clone)]
pub(crate) struct MockTransport {
    mode: Arc<Mode>,
    requests: Arc<Mutex<Vec<HttpRequest>>>,
}

impl MockTransport {
    pub(crate) fn script<I, S>(responses: I) -> Self
    where
        I: IntoIterator<Item = (S, MockResponse)>,
        S: Into<String>,
    {
        let queue = responses
            .into_iter()
            .map(|(expected, response)| (expected.into(), response))
            .collect::<VecDeque<_>>();
        Self {
            mode: Arc::new(Mode::Script(Mutex::new(queue))),
            requests: Arc::new(Mutex::new(Vec::new())),
        }
    }

    pub(crate) fn empty() -> Self {
        Self::script(Vec::<(&str, MockResponse)>::new())
    }

    pub(crate) fn dynamic<F>(handler: F) -> Self
    where
        F: Fn(&HttpRequest) -> MockResponse + Send + Sync + 'static,
    {
        Self {
            mode: Arc::new(Mode::Dynamic(Arc::new(handler))),
            requests: Arc::new(Mutex::new(Vec::new())),
        }
    }

    pub(crate) fn requests(&self) -> Vec<HttpRequest> {
        self.requests.lock().clone()
    }
}

impl HttpTransport for MockTransport {
    fn execute(&self, request: HttpRequest) -> Result<HttpResponse, StorageError> {
        let response = match self.mode.as_ref() {
            Mode::Script(queue) => {
                let mut queue = queue.lock();
                let Some((expected, response)) = queue.pop_front() else {
                    panic!(
                        "unexpected request {} {} (script exhausted)",
                        request.method(),
                        request.url()
                    );
                };
                let actual = format!("{} {}", request.method(), request.url());
                let url_only = request.url().as_str();
                assert!(
                    actual == expected || url_only == expected,
                    "scripted request mismatch: actual={actual:?}, expected={expected:?}"
                );
                response
            }
            Mode::Dynamic(handler) => handler(&request),
        };
        self.requests.lock().push(request);
        Ok(HttpResponse {
            status: response.status,
            headers: response.headers,
            body: response.body,
        })
    }
}
