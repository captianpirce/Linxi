//! Cloud and network provider drivers, plus the top-level dispatch used by
//! `app-core`.
//!
//! Verified drivers run without live accounts in the unit tests: Local and
//! mounted SMB directly, WebDAV via an in-process HTTP fixture, plus mock
//! transports for 115, Quark, 123, and Google Drive. Native SMB, Tianyi 189 PC
//! and Mobile 139 (139) currently return structured `AuthRequired` or
//! `UnsupportedCapability` errors.

pub(crate) mod common;
pub mod gdrive;
pub(crate) mod m115;
pub mod pan115;
pub mod pan115_open;
pub mod pan123;
pub mod quark;
#[cfg(test)]
pub(crate) mod test_support;

pub use gdrive::{GoogleDriveClient, GoogleDriveConfig};
pub use pan115::{
    pan115_qr_status, pan115_qr_token, Pan115Client, Pan115Config, Pan115Endpoints,
    Pan115QrStatus, Pan115QrToken,
};
pub use pan115_open::{
    pan115_open_auth_device_code, pan115_open_exchange_device_code, pan115_open_refresh_token,
    Pan115OpenClient, Pan115OpenQrSession, Pan115OpenResolver, Pan115OpenTokens,
};
pub use pan123::{Pan123Client, Pan123Config};
pub use quark::{QuarkClient, QuarkConfig};

use crate::error::{StorageError, StorageResult};
use crate::http_range::{LinkResolver, RangeOptions, RangeReader};
use crate::local::{list_local, open_local_reader, test_local};
use crate::transport::{default_transport, HttpTransport};
use crate::types::{ConnectionReport, RemoteEntry};
use crate::webdav::{WebDavClient, WebDavOptions, WebDavResolver};
use gdrive::GoogleDriveResolver;
use pan115::Pan115Resolver;
use pan123::Pan123Resolver;
use quark::QuarkResolver;
use sonora_core::{AudioSourceReader, ProviderConfig, ProviderSubtype};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Instant;

/// Callback invoked by cloud drivers whenever a token refresh or `Set-Cookie`
/// rotation yields updated credentials that should be persisted to the vault.
pub type SecretUpdateCallback = Arc<dyn Fn(BTreeMap<String, String>) + Send + Sync>;

fn production_transport() -> StorageResult<Arc<dyn HttpTransport>> {
    Ok(Arc::new(default_transport()?.clone()))
}

fn incomplete_driver(subtype: ProviderSubtype, secrets: &BTreeMap<String, String>) -> StorageError {
    let configured = |name: &str| {
        secrets
            .get(name)
            .is_some_and(|value| !value.trim().is_empty())
    };
    match subtype {
        ProviderSubtype::Tianyi => {
            if !(configured("access_token")
                || configured("refresh_token")
                || configured("password"))
            {
                StorageError::auth(
                    "tianyi_credentials_missing",
                    "Tianyi 189 PC needs a session; the signing/session flow is not implemented in this build",
                )
            } else {
                StorageError::unsupported_capability(
                    "tianyi_protocol_incomplete",
                    "Tianyi 189 PC session signing, refresh, listing and download are not implemented; credentials were not sent anywhere",
                )
            }
        }
        ProviderSubtype::MobileCloud => {
            if !(configured("authorization")
                || configured("password")
                || configured("mail_cookies"))
            {
                StorageError::auth(
                    "mobile_cloud_credentials_missing",
                    "Mobile Cloud 139 needs a session; the signing/login flow is not implemented in this build",
                )
            } else {
                StorageError::unsupported_capability(
                    "mobile_cloud_protocol_incomplete",
                    "Mobile Cloud 139 signed requests, route selection, listing and download are not implemented; credentials were not sent anywhere",
                )
            }
        }
        _ => StorageError::unsupported_capability(
            "driver_not_implemented",
            "this driver is not implemented",
        ),
    }
}

fn is_pan115_open(provider: &ProviderConfig, secrets: &BTreeMap<String, String>) -> bool {
    let has = |k: &str| secrets.get(k).is_some_and(|v| !v.trim().is_empty());
    let mode = common::config_str(provider, "auth_mode").unwrap_or("");
    if matches!(mode, "cookie" | "qr_login" | "qr_token")
        && (has("cookie") || has("qrcode_token"))
    {
        return false;
    }
    if matches!(mode, "open_qr" | "open_token")
        && (has("access_token") || has("refresh_token"))
    {
        return true;
    }
    if has("access_token") || has("refresh_token") {
        return true;
    }
    if has("cookie") || has("qrcode_token") {
        return false;
    }
    mode.starts_with("open_")
}

fn webdav_options(provider: &ProviderConfig) -> WebDavOptions {
    WebDavOptions {
        base_url: common::config_str(provider, "base_url")
            .unwrap_or("")
            .to_string(),
        root_path: common::config_str(provider, "root_path")
            .unwrap_or("/")
            .to_string(),
        username: common::config_str(provider, "username").map(str::to_string),
    }
}

/// Build a provider-aware link resolver. `RangeReader` calls it again when a
/// link expires or is rejected, so 115/Quark/123/Drive can mint a fresh URL.
/// `remote_path` and `size_hint` are intentionally unused: signed-link APIs
/// are keyed by IDs/PickCodes and the reader validates total length itself.
pub fn link_resolver(
    provider: &ProviderConfig,
    secrets: &BTreeMap<String, String>,
    remote_key: &str,
    remote_path: &str,
    size_hint: Option<u64>,
) -> StorageResult<Arc<dyn LinkResolver>> {
    link_resolver_with_callback(provider, secrets, remote_key, remote_path, size_hint, None)
}

/// Callback-aware variant of [`link_resolver`] that persists rotated tokens/cookies.
pub fn link_resolver_with_callback(
    provider: &ProviderConfig,
    secrets: &BTreeMap<String, String>,
    remote_key: &str,
    _remote_path: &str,
    _size_hint: Option<u64>,
    on_secret_update: Option<SecretUpdateCallback>,
) -> StorageResult<Arc<dyn LinkResolver>> {
    let transport = production_transport()?;
    match provider.subtype {
        ProviderSubtype::WebdavNas | ProviderSubtype::WebdavCloud => {
            let options = webdav_options(provider);
            let client = Arc::new(WebDavClient::new(transport, &options, secrets)?);
            Ok(Arc::new(WebDavResolver {
                client,
                remote_key: remote_key.to_string(),
            }))
        }
        ProviderSubtype::Pan115 => {
            if is_pan115_open(provider, secrets) {
                let mut client = Pan115OpenClient::new(
                    transport,
                    Pan115Config::from_provider(provider),
                    secrets,
                )?;
                if let Some(cb) = on_secret_update {
                    client = client.with_secret_callback(cb);
                }
                Ok(Arc::new(Pan115OpenResolver {
                    client: Arc::new(client),
                    pick_code: remote_key.to_string(),
                }))
            } else {
                let mut client = Pan115Client::new(
                    transport,
                    Pan115Config::from_provider(provider),
                    secrets,
                )?;
                if let Some(cb) = on_secret_update {
                    client = client.with_secret_callback(cb);
                }
                Ok(Arc::new(Pan115Resolver {
                    client: Arc::new(client),
                    pick_code: remote_key.to_string(),
                }))
            }
        }
        ProviderSubtype::Quark => {
            let mut client = QuarkClient::new(
                transport,
                QuarkConfig::from_provider(provider),
                secrets,
            )?;
            if let Some(cb) = on_secret_update {
                client = client.with_secret_callback(cb);
            }
            Ok(Arc::new(QuarkResolver {
                client: Arc::new(client),
                fid: remote_key.to_string(),
            }))
        }
        ProviderSubtype::Pan123 => {
            let mut client = Pan123Client::new(
                transport,
                Pan123Config::from_provider(provider),
                secrets,
            )?;
            if let Some(cb) = on_secret_update {
                client = client.with_secret_callback(cb);
            }
            Ok(Arc::new(Pan123Resolver {
                client: Arc::new(client),
                remote_key: remote_key.to_string(),
            }))
        }
        ProviderSubtype::GoogleDrive => {
            let mut client = GoogleDriveClient::new(
                transport,
                GoogleDriveConfig::from_provider(provider),
                secrets,
            )?;
            if let Some(cb) = on_secret_update {
                client = client.with_secret_callback(cb);
            }
            Ok(Arc::new(GoogleDriveResolver {
                client: Arc::new(client),
                file_id: remote_key.to_string(),
            }))
        }
        ProviderSubtype::Tianyi | ProviderSubtype::MobileCloud => {
            Err(incomplete_driver(provider.subtype, secrets))
        }
        ProviderSubtype::Smb => Err(StorageError::unsupported_capability(
            "smb_native_not_implemented",
            "native SMB2/3 transport is not implemented; configure an OS-mounted SMB path with subtype smb_mounted",
        )),
        ProviderSubtype::Local | ProviderSubtype::SmbMounted => Err(StorageError::invalid_config(
            "local_driver_has_no_link_resolver",
            "local and mounted-SMB sources are opened directly as files",
        )),
    }
}

/// Open any readable source as a blocking, seekable `AudioSourceReader`.
///
/// Local/mounted sources return a platform file reader. WebDAV and supported
/// cloud drivers use `RangeReader` with a provider-aware resolver. Errors are
/// structured; no unsupported driver reports a fake success.
pub fn open_reader(
    provider: &ProviderConfig,
    secrets: &BTreeMap<String, String>,
    remote_key: &str,
    remote_path: &str,
    size_hint: Option<u64>,
) -> StorageResult<Box<dyn AudioSourceReader>> {
    open_reader_with_callback(provider, secrets, remote_key, remote_path, size_hint, None)
}

/// Callback-aware variant of [`open_reader`] that persists rotated tokens/cookies.
pub fn open_reader_with_callback(
    provider: &ProviderConfig,
    secrets: &BTreeMap<String, String>,
    remote_key: &str,
    remote_path: &str,
    size_hint: Option<u64>,
    on_secret_update: Option<SecretUpdateCallback>,
) -> StorageResult<Box<dyn AudioSourceReader>> {
    match provider.subtype {
        ProviderSubtype::Local | ProviderSubtype::SmbMounted => {
            Ok(Box::new(open_local_reader(provider, remote_key)?))
        }
        ProviderSubtype::Smb => Err(StorageError::unsupported_capability(
            "smb_native_not_implemented",
            "native SMB2/3 transport is not implemented; mount the share in the OS and use subtype smb_mounted",
        )),
        ProviderSubtype::Tianyi | ProviderSubtype::MobileCloud => {
            Err(incomplete_driver(provider.subtype, secrets))
        }
        _ => {
            let resolver = link_resolver_with_callback(
                provider,
                secrets,
                remote_key,
                remote_path,
                size_hint,
                on_secret_update,
            )?;
            let reader = RangeReader::open(resolver, size_hint, RangeOptions::default())?;
            Ok(Box::new(reader))
        }
    }
}

fn directory_display_path(remote_key: &str) -> &str {
    if remote_key.starts_with('/') {
        remote_key
    } else {
        "/"
    }
}

/// Enumerate one directory. `remote_key` is the directory key returned by the
/// preceding listing; empty or `/` means the provider root. For ID-based cloud
/// providers the returned entries' `remote_path` is relative to `/`; a scanner
/// may join its traversal parent display path for the final library path.
pub fn list_entries(
    provider: &ProviderConfig,
    secrets: &BTreeMap<String, String>,
    remote_key: &str,
) -> StorageResult<Vec<RemoteEntry>> {
    list_entries_with_callback(provider, secrets, remote_key, None)
}

/// Callback-aware variant of [`list_entries`] that persists rotated tokens/cookies.
pub fn list_entries_with_callback(
    provider: &ProviderConfig,
    secrets: &BTreeMap<String, String>,
    remote_key: &str,
    on_secret_update: Option<SecretUpdateCallback>,
) -> StorageResult<Vec<RemoteEntry>> {
    match provider.subtype {
        ProviderSubtype::Local | ProviderSubtype::SmbMounted => list_local(provider, remote_key),
        ProviderSubtype::Smb => Err(StorageError::unsupported_capability(
            "smb_native_not_implemented",
            "native SMB2/3 directory listing is not implemented; use a mounted path",
        )),
        ProviderSubtype::Tianyi | ProviderSubtype::MobileCloud => {
            Err(incomplete_driver(provider.subtype, secrets))
        }
        _ => {
            let transport = production_transport()?;
            let parent_path = directory_display_path(remote_key);
            match provider.subtype {
                ProviderSubtype::WebdavNas | ProviderSubtype::WebdavCloud => {
                    let options = webdav_options(provider);
                    let client = WebDavClient::new(transport, &options, secrets)?;
                    client.list(remote_key)
                }
                ProviderSubtype::Pan115 => {
                    if is_pan115_open(provider, secrets) {
                        let mut client = Pan115OpenClient::new(
                            transport,
                            Pan115Config::from_provider(provider),
                            secrets,
                        )?;
                        if let Some(cb) = on_secret_update {
                            client = client.with_secret_callback(cb);
                        }
                        client.list(remote_key, parent_path)
                    } else {
                        let mut client = Pan115Client::new(
                            transport,
                            Pan115Config::from_provider(provider),
                            secrets,
                        )?;
                        if let Some(cb) = on_secret_update {
                            client = client.with_secret_callback(cb);
                        }
                        client.list(remote_key, parent_path)
                    }
                }
                ProviderSubtype::Quark => {
                    let mut client =
                        QuarkClient::new(transport, QuarkConfig::from_provider(provider), secrets)?;
                    if let Some(cb) = on_secret_update {
                        client = client.with_secret_callback(cb);
                    }
                    client.list(remote_key, parent_path)
                }
                ProviderSubtype::Pan123 => {
                    let mut client = Pan123Client::new(
                        transport,
                        Pan123Config::from_provider(provider),
                        secrets,
                    )?;
                    if let Some(cb) = on_secret_update {
                        client = client.with_secret_callback(cb);
                    }
                    client.list(remote_key, parent_path)
                }
                ProviderSubtype::GoogleDrive => {
                    let mut client = GoogleDriveClient::new(
                        transport,
                        GoogleDriveConfig::from_provider(provider),
                        secrets,
                    )?;
                    if let Some(cb) = on_secret_update {
                        client = client.with_secret_callback(cb);
                    }
                    client.list(remote_key, parent_path)
                }
                _ => Err(StorageError::unsupported_capability(
                    "driver_not_implemented",
                    "this driver does not implement directory listing",
                )),
            }
        }
    }
}

/// Probe credentials and protocol reachability. A successful probe returns a
/// report; authentication and capability failures remain typed errors.
pub fn test_connection(
    provider: &ProviderConfig,
    secrets: &BTreeMap<String, String>,
) -> StorageResult<ConnectionReport> {
    test_connection_with_callback(provider, secrets, None)
}

/// Callback-aware variant of [`test_connection`] that persists rotated tokens/cookies.
pub fn test_connection_with_callback(
    provider: &ProviderConfig,
    secrets: &BTreeMap<String, String>,
    on_secret_update: Option<SecretUpdateCallback>,
) -> StorageResult<ConnectionReport> {
    let started = Instant::now();
    let detail = match provider.subtype {
        ProviderSubtype::Local | ProviderSubtype::SmbMounted => test_local(provider)?,
        ProviderSubtype::Smb => {
            return Err(StorageError::unsupported_capability(
                "smb_native_not_implemented",
                "native SMB2/3 connectivity testing is not implemented; use an OS-mounted path",
            ))
        }
        ProviderSubtype::Tianyi | ProviderSubtype::MobileCloud => {
            return Err(incomplete_driver(provider.subtype, secrets))
        }
        _ => {
            let transport = production_transport()?;
            match provider.subtype {
                ProviderSubtype::WebdavNas | ProviderSubtype::WebdavCloud => {
                    let options = webdav_options(provider);
                    let client = WebDavClient::new(transport, &options, secrets)?;
                    let count = client.list("")?.len();
                    format!("WebDAV PROPFIND succeeded; root returned {count} entries")
                }
                ProviderSubtype::Pan115 => {
                    if is_pan115_open(provider, secrets) {
                        let mut client = Pan115OpenClient::new(
                            transport,
                            Pan115Config::from_provider(provider),
                            secrets,
                        )?;
                        if let Some(cb) = on_secret_update {
                            client = client.with_secret_callback(cb);
                        }
                        let count = client.check_connection()?;
                        format!("115 Open API connected; root returned {count} entries")
                    } else {
                        let mut client = Pan115Client::new(
                            transport,
                            Pan115Config::from_provider(provider),
                            secrets,
                        )?;
                        if let Some(cb) = on_secret_update {
                            client = client.with_secret_callback(cb);
                        }
                        let count = client.check_connection()?;
                        format!("115 Cookie API connected; root returned {count} entries")
                    }
                }
                ProviderSubtype::Quark => {
                    let mut client =
                        QuarkClient::new(transport, QuarkConfig::from_provider(provider), secrets)?;
                    if let Some(cb) = on_secret_update {
                        client = client.with_secret_callback(cb);
                    }
                    let count = client.check_connection()?;
                    format!("Quark file listing succeeded; probe page returned {count} entries")
                }
                ProviderSubtype::Pan123 => {
                    let mut client = Pan123Client::new(
                        transport,
                        Pan123Config::from_provider(provider),
                        secrets,
                    )?;
                    if let Some(cb) = on_secret_update {
                        client = client.with_secret_callback(cb);
                    }
                    let count = client.check_connection()?;
                    format!("123 file listing succeeded; probe page returned {count} entries")
                }
                ProviderSubtype::GoogleDrive => {
                    let mut client = GoogleDriveClient::new(
                        transport,
                        GoogleDriveConfig::from_provider(provider),
                        secrets,
                    )?;
                    if let Some(cb) = on_secret_update {
                        client = client.with_secret_callback(cb);
                    }
                    let count = client.check_connection()?;
                    format!("Google Drive API succeeded; probe page returned {count} entries")
                }
                _ => {
                    return Err(StorageError::unsupported_capability(
                        "driver_not_implemented",
                        "this driver does not implement connection testing",
                    ))
                }
            }
        }
    };
    Ok(ConnectionReport {
        subtype: provider.subtype,
        online: true,
        checked_at_ms: sonora_core::now_ms(),
        latency_ms: started.elapsed().as_millis() as u64,
        detail,
    })
}

#[cfg(test)]
mod dispatch_tests {
    use super::*;
    use serde_json::json;
    use sonora_core::ProviderCategory;

    fn pan115_provider(auth_mode: &str) -> ProviderConfig {
        let mut config = BTreeMap::new();
        config.insert("auth_mode".to_string(), json!(auth_mode));
        ProviderConfig {
            id: "test-115".into(),
            category: ProviderCategory::Cloud,
            subtype: ProviderSubtype::Pan115,
            display_name: "115".into(),
            config,
            enabled: true,
            online_state: sonora_core::OnlineState::Unknown,
            last_check_at: None,
            last_error_code: None,
            priority: 10,
            has_credentials: true,
            committed_scan_gen: 0,
        }
    }

    #[test]
    fn is_pan115_open_respects_auth_mode_with_mixed_stale_secrets() {
        let both = BTreeMap::from([
            ("access_token".into(), "at".into()),
            ("cookie".into(), "UID=u;CID=c;SEID=s".into()),
        ]);
        assert!(!is_pan115_open(&pan115_provider("cookie"), &both));
        assert!(!is_pan115_open(&pan115_provider("qr_login"), &both));
        assert!(!is_pan115_open(&pan115_provider("qr_token"), &both));
        assert!(is_pan115_open(&pan115_provider("open_qr"), &both));
        assert!(is_pan115_open(&pan115_provider("open_token"), &both));

        let open_only = BTreeMap::from([("access_token".into(), "at".into())]);
        assert!(is_pan115_open(&pan115_provider("cookie"), &open_only));
        let cookie_only = BTreeMap::from([("cookie".into(), "UID=u".into())]);
        assert!(!is_pan115_open(&pan115_provider("open_qr"), &cookie_only));
    }
}
