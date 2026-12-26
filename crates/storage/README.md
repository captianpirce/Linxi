# Sonora storage

Rust-native, read-only storage drivers plus an encrypted credential vault. No
Go runtime, OpenList binary, FFmpeg, or native OpenSSL is used.

## Integration API

Root exports from `sonora_storage`:

```rust
pub fn descriptors() -> Vec<DriverDescriptor>;
pub fn descriptor(subtype: ProviderSubtype) -> DriverDescriptor;

pub fn list_entries(
    provider: &ProviderConfig,
    secrets: &BTreeMap<String, String>,
    remote_key: &str, // directory key; "" or "/" means the root
) -> Result<Vec<RemoteEntry>, StorageError>;

pub fn test_connection(
    provider: &ProviderConfig,
    secrets: &BTreeMap<String, String>,
) -> Result<ConnectionReport, StorageError>;

pub fn open_reader(
    provider: &ProviderConfig,
    secrets: &BTreeMap<String, String>,
    remote_key: &str,
    remote_path: &str,
    size_hint: Option<u64>,
) -> Result<Box<dyn AudioSourceReader>, StorageError>;

pub fn link_resolver(
    provider: &ProviderConfig,
    secrets: &BTreeMap<String, String>,
    remote_key: &str,
    remote_path: &str,
    size_hint: Option<u64>,
) -> Result<Arc<dyn LinkResolver>, StorageError>;
```

`RemoteEntry` is serializable: `remote_key`, `remote_path`, `name`, `is_dir`,
`size: Option<u64>`, `modified_ms: Option<i64>`, `etag`, `content_type`, and
`provider_file_id`. Treat `remote_key` as opaque and persist it. For local and
WebDAV it is a relative slash path; for cloud providers it is a folder/file ID
or provider-specific key:

| Driver | Directory `remote_key` | File `remote_key` |
|---|---|---|
| Local / SMB mounted / WebDAV | slash path relative to configured root | slash path relative to configured root |
| 115 | folder `cid` | PickCode (`pc`), needed by the download API |
| Quark | folder `fid` | file `fid` |
| Google Drive | folder ID (`root` by default) | file ID; shortcuts use target ID |
| 123 | `p123d:<folderId>` | `p1231:<Base64URL(JSON metadata)>`, sealed because `/file/download_info` requires listing metadata |

For ID-based cloud drivers, `remote_path` on a listed entry is relative to `/`.
A scanner that needs a full library path can join its traversal parent path
with the entry name. `list_entries` takes an optional hidden `page_size`
setting from `ProviderConfig.config` for 115/Quark/123 (defaults 1000/100/100).

All credentials are supplied only through `secrets: BTreeMap<String, String>`.
Descriptor `field.key` values match the runtime config/secret keys. Important
secret keys: `password`, `bearer_token`, `cookie`, `qrcode_token`,
`access_token`, `refresh_token`, `client_secret`, `authorization`.

`StorageError::code()` is a stable non-secret code; `auth_required()` and
`unsupported()` classify recoverable setup states. Descriptor-derived
metadata is in `descriptors.rs`; every entry carries an OpenList source link.

### Vault

```rust
let vault = CredentialVault::open_with_key(path, injected_32_byte_key)?;
// or CredentialVault::open(path) using Windows Credential Manager
let revision = vault.put("provider-id", "provider_secrets", &values)?;
let values: Option<BTreeMap<String, String>> = vault.get("provider-id", "provider_secrets")?;
let removed: bool = vault.delete("provider-id", "provider_secrets")?;
let encrypted: Vec<u8> = vault.export_encrypted(sync_passphrase)?;
let report: VaultImportReport = vault.import_with_passphrase(&encrypted, sync_passphrase)?;
let rotated_export = CredentialVault::rewrap(&encrypted, old_passphrase, new_passphrase)?;
vault.rewrap_local_key(new_32_byte_key)?;
```

`put` encrypts the serialized JSON payload (`T: Serialize`) and returns the
monotonic revision. `get` requires `T: DeserializeOwned`. A credential ID is
global to one vault; using it with another purpose is a typed error on
`put`/`delete` and returns `None` on `get`.

Envelope design:

- active payload: AES-256-GCM under a fresh random 256-bit DEK; random 12-byte
  nonce; AAD binds format version 1, `payload`, purpose, and ID;
- local key wrap: the DEK under the device key with a fresh nonce and
  domain-separated AAD; the device key is generated and stored in the Windows
  Credential Manager (`Sonora` / `credential-vault-device-key`) or injected;
- sync export: JSON containing encrypted payloads, tombstones, and DEKs wrapped
  by an Argon2id-derived key (19,456 KiB, 2 iterations, parallelism 1 by
  default; fresh 16-byte salt per export), with fresh wrap nonces and AAD
  binding version/type/purpose/ID. Import bounds KDF parameters before
  deriving a key;
- tombstone: `delete` writes a revisioned tombstone so stale exports do not
  resurrect credentials; `export`/`import` carry tombstones;
- merge: higher revision wins. At equal revision, identical encrypted state is
  idempotent; a different state with the same `updated_at_ms`, or a purpose
  mismatch, is `vault_sync_conflict`; otherwise the higher timestamp is the
  tie-breaker;
- persistence: adjacent temporary file, `sync_all`, atomic rename; no plaintext
  secret or unwrapped DEK is written. Debug output redacts path, labels, keys,
  ciphertext, and headers. Keys/plaintext buffers use `zeroize::Zeroizing`.

`import_with_passphrase` authenticates every entry and builds the complete
merge before replacing the file. The vault does not implement a network sync
transport and does not lock the file across processes; use one vault handle
per process. IDs, purposes, revisions, timestamps, and deletion state remain
visible metadata. Empty passphrases are rejected; strength checking is left to
the UI.

## HTTP random access

`RangeReader` implements `Read + Seek + Send + AudioSourceReader`.
`RangeOptions` controls one internal read-ahead window (default 256 KiB,
maximum 1 MiB), up to eight network retries, and up to four link refreshes per
window fetch. Defaults are one retry and one refresh. There is no UI/shared
cache.

- Sends `Range: bytes=start-end`, required User-Agent/Referer/Cookie/Bearer
  headers from `ResolvedLink`, and validates `206` against a complete
  `Content-Range` (matching start, bounded end, contiguous body length).
- Validates the server total against `size_hint` and keeps it stable across
  fetches; ETag/Last-Modified changes are rejected.
- A `401`/`403` asks `LinkResolver::resolve(Rejected)` once; an expired local
  link asks `resolve(Expired)` before any network request. `ResolvedLink` expiry
  is optional Unix milliseconds. Without a resolver, expiry is `LinkExpired`
  and rejection is `AuthRequired("remote_link_rejected")`.
- A server that ignores `Range` with `200` uses a bounded sliding fallback:
  bytes before the requested offset are discarded through an 8 KiB scratch
  buffer and only the window is retained. Length must come from
  `Content-Length`/`size_hint`; otherwise the result is
  `Protocol("length_missing_for_200")`. Long seeks can re-transfer data.
- A `416` with `Content-Range: bytes */0` represents an empty resource.
- There is no cancellation token or shared backoff. The range client has a
  300-second total request timeout and does not keep idle pooled connections.

Signed-link headers and URLs are never included in errors or Debug.

## Driver status

| Subtype | Implemented transport | Offline verification | Live-account verification |
|---|---|---|---|
| `local` | direct `File` reader + directory listing | unit + integration | n/a |
| `smb_mounted` | direct `File` reader on `mount_path` | integration | n/a |
| `smb` | none; typed `UnsupportedCapability("smb_native_not_implemented")` | integration | n/a |
| `webdav_nas`, `webdav_cloud` | PROPFIND Depth 1, HEAD, full GET, PUT with If-Match/If-None-Match, Basic/Bearer; playback through RangeReader | loopback HTTP fixture for every method and refresh path | not tested against a live NAS/cloud |
| `pan115` | cookie/QR-token exchange, cookie header, paginated `/files`, rate limiter, `m115` encoded PickCode `/downurl`, refresh resolver; base URLs overridable | mock transport: QR exchange, two-page list, request encoding, rate-independent; `m115` request encoder and synthetic decoder blocks | **not verified live**; especially `m115` response decryption against 115's private key |
| `quark` | cookie listing `/file/sort` pages, `__puus`/`__pus` rotation, `/file/download` links, Cookie/Referer/UA headers | mock transport + full loopback list/health/Range playback with 403→refresh→206 | not tested against a live account |
| `google_drive` | OAuth refresh-token POST, 401 refresh/retry, files.list pagination/query/shortcuts, bearer media URL | mock transport for refresh/list/shortcut/401 retry/link; Debug redaction | not tested against Google |
| `pan123` | password/access-token login, 401 re-login, signed query, `/file/list/new` pages, sealed keys, `/file/download_info`, `params` URL decode, signed redirect | mock transport for login/list/token metadata/redirect; signature vector cross-checked with Python `zlib.crc32` | not tested against a live account |
| `tianyi` | no proprietary signing/session implementation; missing session → `AuthRequired("tianyi_credentials_missing")`, supplied session → `UnsupportedCapability("tianyi_protocol_incomplete")` | integration | not implemented |
| `mobile_cloud` | no proprietary AES/signing/login implementation; missing session → `AuthRequired("mobile_cloud_credentials_missing")`, supplied session → `UnsupportedCapability("mobile_cloud_protocol_incomplete")` | integration | not implemented |

Additional limitations:

- 115 QR login here exchanges an already obtained QR login UID (`qrcode_token`)
  for a cookie. Starting/polling the QR image and persisting the resulting
  cookie to the vault are app-core responsibilities. A resolver's client keeps
  its cookie in memory across link refreshes; separate top-level calls start a
  new in-memory session.
- Google service-account JWT signing is not implemented. Use an OAuth client and
  refresh token. Native Google Docs entries can be listed but are not binary
  audio media.
- 123 sealed file keys mirror listing metadata. If etag/size/S3KeyFlag change
  after scanning, re-list the directory. A redirect endpoint returning neither
  a 3xx `Location` nor a JSON `data.redirect_url` is a typed protocol error.
- WebDAV `get` downloads a whole object for sync documents and has no size cap;
  audio playback uses the bounded `RangeReader`. URI hrefs on another origin
  are excluded. DAV properties are limited to displayname, resourcetype,
  getcontentlength, getlastmodified, getetag, and getcontenttype.
- Native SMB2/3, uploads/deletes for cloud providers, WAF/proxy support, and an
  OpenList-server transport are outside this crate.
- The OS keyring constructor is wired for Windows (`windows-native` feature)
  and is not exercised by automated tests; injected-key vault tests cover the
  cryptography and file behavior.

## OpenList references

Protocols were referenced from the OpenList project at
<https://github.com/OpenListTeam/OpenList/tree/main/drivers>:

- [115](https://github.com/OpenListTeam/OpenList/tree/main/drivers/115) and its
  protocol dependency
  [SheltonZhu/115driver](https://github.com/SheltonZhu/115driver)
- [Quark/UC](https://github.com/OpenListTeam/OpenList/tree/main/drivers/quark_uc)
- [189 PC](https://github.com/OpenListTeam/OpenList/tree/main/drivers/189pc)
- [123](https://github.com/OpenListTeam/OpenList/tree/main/drivers/123)
- [139](https://github.com/OpenListTeam/OpenList/tree/main/drivers/139)
- [Google Drive](https://github.com/OpenListTeam/OpenList/tree/main/drivers/google_drive)
- [WebDAV](https://github.com/OpenListTeam/OpenList/tree/main/drivers/webdav)
- [SMB](https://github.com/OpenListTeam/OpenList/tree/main/drivers/smb)

OpenList is used as a protocol reference only. This crate links no OpenList
or Go code and bundles no OpenList binary.

## Tests

`cargo test -p sonora-storage` runs library unit tests and
`tests/http_fixture.rs`. The fixture uses `std::net::TcpListener` on
`127.0.0.1:0` and the real reqwest/rustls blocking client; no external network
or live provider account is required. Coverage includes local/mounted readers,
206/200/416 range behavior, headers/expiry/refresh, malformed 206 and length
changes, WebDAV listing/HEAD/GET/PUT/ETag/auth, top-level Quark list→playback
with refresh, typed unsupported drivers, 115/Quark/Drive/123 protocol units,
and vault round-trip/tamper/wrong-key/wrong-passphrase/nonces/plaintext/sync
merge/tombstone/passphrase rotation/local key rotation.

`tools/` contains development-only offline helpers used because the build host
had a Schannel cargo-fetch issue. They are not part of the library.
