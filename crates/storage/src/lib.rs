//! Sonora's Rust-native, read-only storage layer and encrypted vault.

pub mod descriptors;
pub mod error;
pub mod http_range;
pub mod local;
pub mod providers;
pub mod transport;
pub mod types;
pub mod vault;
pub mod webdav;

pub use descriptors::{descriptor, descriptors};
pub use error::{StorageError, StorageResult};
pub use http_range::{LinkResolver, RangeOptions, RangeReader, RefreshReason, ResolvedLink};
pub use providers::{
    link_resolver, link_resolver_with_callback, list_entries, list_entries_with_callback,
    open_reader, open_reader_with_callback, pan115_open_auth_device_code,
    pan115_open_exchange_device_code, pan115_open_refresh_token, pan115_qr_status, pan115_qr_token,
    test_connection, test_connection_with_callback, Pan115Client, Pan115Config, Pan115Endpoints,
    Pan115OpenClient, Pan115OpenQrSession, Pan115OpenTokens, Pan115QrStatus, Pan115QrToken,
    SecretUpdateCallback,
};
pub use transport::{
    default_transport, HttpRequest, HttpResponse, HttpTransport, ReqwestTransport,
};
pub use types::{ConnectionReport, RemoteEntry};
pub use vault::{CredentialVault, VaultImportReport};
pub use webdav::{WebDavClient, WebDavHead, WebDavOptions, WebDavPrecondition};
