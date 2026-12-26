//! AES-256-GCM credential vault with local device-key wrapping and Argon2id
//! passphrase-wrapped encrypted exports for sync.
//!
//! Every active credential is a JSON envelope encrypted under a fresh random
//! 256-bit DEK. The DEK is wrapped independently by:
//! * the local device key (OS keyring or an injected key in tests), and
//! * an Argon2id-derived key in an encrypted export for sync.
//!
//! Each AES-GCM operation uses a fresh random 96-bit nonce. AAD binds envelope
//! version 1, operation kind, credential ID and purpose. Secrets are kept in
//! zeroizing buffers inside this module, `Debug` is redacted, and files are
//! replaced atomically. IDs, purposes and revisions are visible metadata.

use crate::error::{StorageError, StorageResult};
use aes_gcm::aead::rand_core::RngCore;
use aes_gcm::aead::{Aead, KeyInit, OsRng, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use argon2::{Algorithm, Argon2, Params, Version};
use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use parking_lot::Mutex;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use zeroize::Zeroizing;

const VAULT_FORMAT: &str = "sonora.vault";
const EXPORT_FORMAT: &str = "sonora.vault.export";
const ENVELOPE_VERSION: u32 = 1;
const KEY_LEN: usize = 32;
const NONCE_LEN: usize = 12;
const TAG_LEN: usize = 16;
const SALT_LEN: usize = 16;
const DEFAULT_MEMORY_KIB: u32 = 19_456;
const DEFAULT_ITERATIONS: u32 = 2;
const DEFAULT_PARALLELISM: u32 = 1;
const MIN_MEMORY_KIB: u32 = 8 * DEFAULT_PARALLELISM;
const MAX_MEMORY_KIB: u32 = 1_048_576;
const MAX_ITERATIONS: u32 = 16;
const MAX_PARALLELISM: u32 = 8;
const MAX_ID_BYTES: usize = 256;
const MAX_PURPOSE_BYTES: usize = 128;
const ALGORITHM_AES_GCM: &str = "AES-256-GCM";
const KDF_ALGORITHM: &str = "Argon2id";

#[derive(Clone, Serialize, Deserialize)]
struct KeyWrap {
    alg: String,
    nonce: String,
    ciphertext: String,
}

#[derive(Clone, Serialize, Deserialize)]
struct VaultEntry {
    id: String,
    purpose: String,
    revision: u64,
    updated_at_ms: i64,
    #[serde(default)]
    deleted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    payload_nonce: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    payload_ciphertext: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    local_wrap: Option<KeyWrap>,
}

#[derive(Clone, Serialize, Deserialize)]
struct VaultFile {
    format: String,
    version: u32,
    entries: BTreeMap<String, VaultEntry>,
}

impl VaultFile {
    fn empty() -> Self {
        Self {
            format: VAULT_FORMAT.into(),
            version: ENVELOPE_VERSION,
            entries: BTreeMap::new(),
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
struct KdfDescriptor {
    algorithm: String,
    salt: String,
    memory_kib: u32,
    iterations: u32,
    parallelism: u32,
    key_len: u32,
}

#[derive(Clone, Serialize, Deserialize)]
struct ExportEntry {
    id: String,
    purpose: String,
    revision: u64,
    updated_at_ms: i64,
    #[serde(default)]
    deleted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    payload_nonce: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    payload_ciphertext: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    wrapped_dek: Option<KeyWrap>,
}

#[derive(Clone, Serialize, Deserialize)]
struct VaultExport {
    format: String,
    version: u32,
    kdf: KdfDescriptor,
    entries: Vec<ExportEntry>,
}

/// Report returned by a passphrase import.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VaultImportReport {
    pub inserted: usize,
    pub updated: usize,
    pub unchanged: usize,
    pub deletions_applied: usize,
    /// Always zero for a successful import; retained for a stable report shape.
    pub conflicts: usize,
}

/// File-backed encrypted credential vault. Debug never prints the path,
/// device key, credential IDs, ciphertexts, or plaintext.
pub struct CredentialVault {
    path: PathBuf,
    device_key: Zeroizing<[u8; KEY_LEN]>,
    document: Mutex<VaultFile>,
}

impl fmt::Debug for CredentialVault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CredentialVault")
            .field("path", &"<redacted>")
            .field("device_key", &"<redacted>")
            .field("document", &"<encrypted>")
            .finish()
    }
}

fn vault_error(code: &str, message: &str) -> StorageError {
    StorageError::vault(code, message)
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0)
}

fn random_array<const N: usize>() -> [u8; N] {
    let mut out = [0u8; N];
    OsRng.fill_bytes(&mut out);
    out
}

fn random_u64() -> u64 {
    let mut bytes = [0u8; 8];
    OsRng.fill_bytes(&mut bytes);
    u64::from_le_bytes(bytes)
}

fn b64(bytes: &[u8]) -> String {
    STANDARD.encode(bytes)
}

fn unb64(text: &str) -> Option<Vec<u8>> {
    STANDARD.decode(text.as_bytes()).ok()
}

fn decode_array<const N: usize>(text: &str) -> Option<[u8; N]> {
    let bytes = unb64(text)?;
    bytes.try_into().ok()
}

fn decode_ciphertext(text: &str) -> Option<Vec<u8>> {
    let bytes = unb64(text)?;
    (bytes.len() >= TAG_LEN).then_some(bytes)
}

fn validate_labels(id: &str, purpose: &str) -> StorageResult<()> {
    if id.is_empty()
        || id.len() > MAX_ID_BYTES
        || id.chars().any(char::is_control)
        || purpose.is_empty()
        || purpose.len() > MAX_PURPOSE_BYTES
        || purpose.chars().any(char::is_control)
    {
        return Err(vault_error(
            "vault_label_invalid",
            "credential ID and purpose must be non-empty printable labels within their limits",
        ));
    }
    Ok(())
}

fn validate_passphrase(passphrase: &str) -> StorageResult<()> {
    if passphrase.is_empty() {
        return Err(vault_error(
            "vault_passphrase_empty",
            "a non-empty sync passphrase is required",
        ));
    }
    Ok(())
}

/// Domain-separated AAD. Length prefixes make purpose/ID boundaries unambiguous.
fn aad(kind: &str, purpose: &str, id: &str) -> Vec<u8> {
    format!(
        "sonora-vault:v{ENVELOPE_VERSION}:{kind}:{}:{purpose}:{}:{id}",
        purpose.len(),
        id.len()
    )
    .into_bytes()
}

fn encrypt_with_key(
    key: &[u8; KEY_LEN],
    nonce: &[u8; NONCE_LEN],
    plaintext: &[u8],
    aad_bytes: &[u8],
) -> StorageResult<Vec<u8>> {
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|_| {
        vault_error(
            "vault_cipher_init_failed",
            "vault cipher could not be initialized",
        )
    })?;
    cipher
        .encrypt(
            Nonce::from_slice(nonce),
            Payload {
                msg: plaintext,
                aad: aad_bytes,
            },
        )
        .map_err(|_| vault_error("vault_encrypt_failed", "vault encryption failed"))
}

fn decrypt_with_key(
    key: &[u8; KEY_LEN],
    nonce: &[u8; NONCE_LEN],
    ciphertext: &[u8],
    aad_bytes: &[u8],
    failure_code: &str,
    failure_message: &str,
) -> StorageResult<Zeroizing<Vec<u8>>> {
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|_| {
        vault_error(
            "vault_cipher_init_failed",
            "vault cipher could not be initialized",
        )
    })?;
    cipher
        .decrypt(
            Nonce::from_slice(nonce),
            Payload {
                msg: ciphertext,
                aad: aad_bytes,
            },
        )
        .map(Zeroizing::new)
        .map_err(|_| vault_error(failure_code, failure_message))
}

fn derive_passphrase_key(
    passphrase: &str,
    kdf: &KdfDescriptor,
    salt: &[u8],
) -> StorageResult<Zeroizing<[u8; KEY_LEN]>> {
    if kdf.algorithm != KDF_ALGORITHM
        || kdf.key_len as usize != KEY_LEN
        || !(MIN_MEMORY_KIB..=MAX_MEMORY_KIB).contains(&kdf.memory_kib)
        || kdf.iterations == 0
        || kdf.iterations > MAX_ITERATIONS
        || kdf.parallelism == 0
        || kdf.parallelism > MAX_PARALLELISM
        || kdf.memory_kib < 8 * kdf.parallelism
        || salt.len() < SALT_LEN
        || salt.len() > 64
    {
        return Err(vault_error(
            "vault_export_kdf_invalid",
            "encrypted export has unsupported or unsafe Argon2id parameters",
        ));
    }
    let params = Params::new(
        kdf.memory_kib,
        kdf.iterations,
        kdf.parallelism,
        Some(KEY_LEN),
    )
    .map_err(|_| {
        vault_error(
            "vault_export_kdf_invalid",
            "Argon2id parameters are invalid",
        )
    })?;
    let argon2 = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let mut key = Zeroizing::new([0u8; KEY_LEN]);
    argon2
        .hash_password_into(passphrase.as_bytes(), salt, &mut key[..])
        .map_err(|_| vault_error("vault_kdf_failed", "Argon2id key derivation failed"))?;
    Ok(key)
}

fn default_kdf(salt: [u8; SALT_LEN]) -> KdfDescriptor {
    KdfDescriptor {
        algorithm: KDF_ALGORITHM.into(),
        salt: b64(&salt),
        memory_kib: DEFAULT_MEMORY_KIB,
        iterations: DEFAULT_ITERATIONS,
        parallelism: DEFAULT_PARALLELISM,
        key_len: KEY_LEN as u32,
    }
}

fn make_local_wrap(
    dek: &[u8; KEY_LEN],
    device_key: &[u8; KEY_LEN],
    purpose: &str,
    id: &str,
) -> StorageResult<KeyWrap> {
    let nonce = random_array::<NONCE_LEN>();
    let wrapped = encrypt_with_key(device_key, &nonce, dek, &aad("local-wrap", purpose, id))?;
    Ok(KeyWrap {
        alg: ALGORITHM_AES_GCM.into(),
        nonce: b64(&nonce),
        ciphertext: b64(&wrapped),
    })
}

fn make_sync_wrap(
    dek: &[u8; KEY_LEN],
    passphrase_key: &[u8; KEY_LEN],
    purpose: &str,
    id: &str,
) -> StorageResult<KeyWrap> {
    let nonce = random_array::<NONCE_LEN>();
    let wrapped = encrypt_with_key(passphrase_key, &nonce, dek, &aad("sync-wrap", purpose, id))?;
    Ok(KeyWrap {
        alg: ALGORITHM_AES_GCM.into(),
        nonce: b64(&nonce),
        ciphertext: b64(&wrapped),
    })
}

fn parse_wrap(wrap: &KeyWrap, kind: &str) -> StorageResult<([u8; NONCE_LEN], Vec<u8>)> {
    if wrap.alg != ALGORITHM_AES_GCM {
        return Err(vault_error(
            "vault_wrap_algorithm_invalid",
            "vault key wrapper uses an unsupported algorithm",
        ));
    }
    let nonce = decode_array::<NONCE_LEN>(&wrap.nonce)
        .ok_or_else(|| vault_error("vault_wrap_corrupt", "vault key wrapper nonce is invalid"))?;
    let ciphertext = decode_ciphertext(&wrap.ciphertext).ok_or_else(|| {
        vault_error(
            "vault_wrap_corrupt",
            "vault key wrapper ciphertext is invalid",
        )
    })?;
    let _ = kind;
    Ok((nonce, ciphertext))
}

fn unwrap_local_dek(
    entry: &VaultEntry,
    device_key: &[u8; KEY_LEN],
) -> StorageResult<Zeroizing<[u8; KEY_LEN]>> {
    if entry.deleted {
        return Err(vault_error(
            "vault_entry_deleted",
            "credential entry is a deletion tombstone",
        ));
    }
    let wrap = entry.local_wrap.as_ref().ok_or_else(|| {
        vault_error(
            "vault_wrap_missing",
            "credential entry has no local key wrapper",
        )
    })?;
    let (nonce, ciphertext) = parse_wrap(wrap, "local")?;
    let plaintext = decrypt_with_key(
        device_key,
        &nonce,
        &ciphertext,
        &aad("local-wrap", &entry.purpose, &entry.id),
        "vault_entry_key_unwrap_failed",
        "local device key could not unwrap this credential (wrong key or tampered wrapper)",
    )?;
    let bytes: [u8; KEY_LEN] = plaintext.as_slice().try_into().map_err(|_| {
        vault_error(
            "vault_entry_key_unwrap_failed",
            "unwrapped credential key has an invalid size",
        )
    })?;
    Ok(Zeroizing::new(bytes))
}

fn active_entry(
    id: &str,
    purpose: &str,
    revision: u64,
    updated_at_ms: i64,
    payload: &[u8],
    device_key: &[u8; KEY_LEN],
) -> StorageResult<VaultEntry> {
    let dek = Zeroizing::new(random_array::<KEY_LEN>());
    let nonce = random_array::<NONCE_LEN>();
    let ciphertext = encrypt_with_key(&dek, &nonce, payload, &aad("payload", purpose, id))?;
    let local_wrap = make_local_wrap(&dek, device_key, purpose, id)?;
    Ok(VaultEntry {
        id: id.to_string(),
        purpose: purpose.to_string(),
        revision,
        updated_at_ms,
        deleted: false,
        payload_nonce: Some(b64(&nonce)),
        payload_ciphertext: Some(b64(&ciphertext)),
        local_wrap: Some(local_wrap),
    })
}

fn validate_cipher_fields(entry: &VaultEntry) -> StorageResult<()> {
    validate_labels(&entry.id, &entry.purpose)?;
    if entry.revision == 0 {
        return Err(vault_error(
            "vault_entry_corrupt",
            "credential entry has revision zero",
        ));
    }
    if entry.deleted {
        if entry.payload_nonce.is_some()
            || entry.payload_ciphertext.is_some()
            || entry.local_wrap.is_some()
        {
            return Err(vault_error(
                "vault_entry_corrupt",
                "deletion tombstone unexpectedly contains encrypted payload fields",
            ));
        }
    } else {
        let nonce = entry
            .payload_nonce
            .as_deref()
            .and_then(decode_array::<NONCE_LEN>);
        let ciphertext = entry
            .payload_ciphertext
            .as_deref()
            .and_then(decode_ciphertext);
        if nonce.is_none() || ciphertext.is_none() || entry.local_wrap.is_none() {
            return Err(vault_error(
                "vault_entry_corrupt",
                "active credential entry has missing or malformed encrypted fields",
            ));
        }
        if let Some(wrap) = &entry.local_wrap {
            parse_wrap(wrap, "local")?;
        }
    }
    Ok(())
}

fn validate_document(document: &VaultFile) -> StorageResult<()> {
    if document.format != VAULT_FORMAT || document.version != ENVELOPE_VERSION {
        return Err(vault_error(
            "vault_format_unsupported",
            "file is not a supported Sonora credential vault",
        ));
    }
    for (key, entry) in &document.entries {
        if key != &entry.id {
            return Err(vault_error(
                "vault_entry_corrupt",
                "credential entry key does not match its envelope ID",
            ));
        }
        validate_cipher_fields(entry)?;
    }
    Ok(())
}

fn load_document(path: &Path) -> StorageResult<VaultFile> {
    match fs::read(path) {
        Ok(bytes) => {
            let text =
                Zeroizing::new(String::from_utf8(bytes).map_err(|_| {
                    vault_error("vault_corrupt_file", "vault file is not valid UTF-8")
                })?);
            let document: VaultFile = serde_json::from_str(&text).map_err(|_| {
                vault_error(
                    "vault_corrupt_file",
                    "vault file is not valid encrypted-envelope JSON",
                )
            })?;
            validate_document(&document)?;
            Ok(document)
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(VaultFile::empty()),
        Err(_) => Err(vault_error(
            "vault_read_failed",
            "vault file could not be read",
        )),
    }
}

fn atomic_write(path: &Path, bytes: &[u8]) -> StorageResult<()> {
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::create_dir_all(parent).map_err(|_| {
            vault_error(
                "vault_directory_failed",
                "vault directory could not be created",
            )
        })?;
    }
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("vault.json");
    let temp_path = path.with_file_name(format!(
        ".{file_name}.{}.{}.tmp",
        std::process::id(),
        random_u64()
    ));
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let write_result = (|| -> std::io::Result<()> {
        let mut file = options.open(&temp_path)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        Ok(())
    })();
    if write_result.is_err() {
        let _ = fs::remove_file(&temp_path);
        return Err(vault_error(
            "vault_write_failed",
            "vault temporary file could not be written",
        ));
    }
    if fs::rename(&temp_path, path).is_err() {
        let _ = fs::remove_file(&temp_path);
        return Err(vault_error(
            "vault_write_failed",
            "vault file could not be replaced atomically",
        ));
    }
    Ok(())
}

fn serialize_document(document: &VaultFile) -> StorageResult<Vec<u8>> {
    serde_json::to_vec_pretty(document).map_err(|_| {
        vault_error(
            "vault_serialize_failed",
            "vault envelope could not be serialized",
        )
    })
}

fn serialize_export(export: &VaultExport) -> StorageResult<Vec<u8>> {
    serde_json::to_vec_pretty(export).map_err(|_| {
        vault_error(
            "vault_serialize_failed",
            "encrypted export could not be serialized",
        )
    })
}

fn parse_export(bytes: &[u8]) -> StorageResult<VaultExport> {
    let export: VaultExport = serde_json::from_slice(bytes)
        .map_err(|_| vault_error("vault_export_invalid", "encrypted export is not valid JSON"))?;
    if export.format != EXPORT_FORMAT || export.version != ENVELOPE_VERSION {
        return Err(vault_error(
            "vault_format_unsupported",
            "data is not a supported Sonora encrypted credential export",
        ));
    }
    let salt = unb64(&export.kdf.salt).ok_or_else(|| {
        vault_error(
            "vault_export_kdf_invalid",
            "encrypted export salt is not valid Base64",
        )
    })?;
    if export.kdf.algorithm != KDF_ALGORITHM
        || export.kdf.key_len as usize != KEY_LEN
        || !(MIN_MEMORY_KIB..=MAX_MEMORY_KIB).contains(&export.kdf.memory_kib)
        || export.kdf.iterations == 0
        || export.kdf.iterations > MAX_ITERATIONS
        || export.kdf.parallelism == 0
        || export.kdf.parallelism > MAX_PARALLELISM
        || export.kdf.memory_kib < 8 * export.kdf.parallelism
        || !(SALT_LEN..=64).contains(&salt.len())
    {
        return Err(vault_error(
            "vault_export_kdf_invalid",
            "encrypted export has unsupported or unsafe Argon2id parameters",
        ));
    }
    let mut ids = BTreeSet::new();
    for entry in &export.entries {
        validate_labels(&entry.id, &entry.purpose)?;
        if entry.revision == 0 {
            return Err(vault_error(
                "vault_export_invalid",
                "export entry has revision zero",
            ));
        }
        if !ids.insert(entry.id.clone()) {
            return Err(vault_error(
                "vault_export_invalid",
                "export contains a duplicate credential ID",
            ));
        }
        if entry.deleted {
            if entry.payload_nonce.is_some()
                || entry.payload_ciphertext.is_some()
                || entry.wrapped_dek.is_some()
            {
                return Err(vault_error(
                    "vault_export_invalid",
                    "exported tombstone unexpectedly contains encrypted payload fields",
                ));
            }
        } else {
            let nonce_ok = entry
                .payload_nonce
                .as_deref()
                .and_then(decode_array::<NONCE_LEN>)
                .is_some();
            let cipher_ok = entry
                .payload_ciphertext
                .as_deref()
                .and_then(decode_ciphertext)
                .is_some();
            let wrap_ok = entry
                .wrapped_dek
                .as_ref()
                .map(|wrap| parse_wrap(wrap, "sync"))
                .transpose()?
                .is_some();
            if !nonce_ok || !cipher_ok || !wrap_ok {
                return Err(vault_error(
                    "vault_export_invalid",
                    "active export entry has missing or malformed encrypted fields",
                ));
            }
        }
    }
    Ok(export)
}

struct DecryptedExport<'a> {
    entry: &'a ExportEntry,
    dek: Option<Zeroizing<[u8; KEY_LEN]>>,
}

fn decrypt_export<'a>(
    export: &'a VaultExport,
    passphrase: &str,
) -> StorageResult<(Zeroizing<[u8; KEY_LEN]>, Vec<DecryptedExport<'a>>)> {
    let salt = unb64(&export.kdf.salt).ok_or_else(|| {
        vault_error(
            "vault_export_kdf_invalid",
            "encrypted export salt is not valid Base64",
        )
    })?;
    let passphrase_key = derive_passphrase_key(passphrase, &export.kdf, &salt)?;
    let mut decrypted = Vec::with_capacity(export.entries.len());
    for entry in &export.entries {
        if entry.deleted {
            decrypted.push(DecryptedExport { entry, dek: None });
            continue;
        }
        let wrap = entry.wrapped_dek.as_ref().ok_or_else(|| {
            vault_error(
                "vault_export_invalid",
                "active export entry has no wrapped DEK",
            )
        })?;
        let (wrap_nonce, wrap_cipher) = parse_wrap(wrap, "sync")?;
        let dek_plain = decrypt_with_key(
            &passphrase_key,
            &wrap_nonce,
            &wrap_cipher,
            &aad("sync-wrap", &entry.purpose, &entry.id),
            "vault_sync_passphrase_invalid",
            "sync passphrase is wrong or the encrypted export was tampered with",
        )?;
        let dek_bytes: [u8; KEY_LEN] = dek_plain.as_slice().try_into().map_err(|_| {
            vault_error(
                "vault_sync_passphrase_invalid",
                "unwrapped sync DEK has an invalid size",
            )
        })?;
        let dek = Zeroizing::new(dek_bytes);
        let payload_nonce = entry
            .payload_nonce
            .as_deref()
            .and_then(decode_array::<NONCE_LEN>)
            .ok_or_else(|| {
                vault_error("vault_export_invalid", "export payload nonce is invalid")
            })?;
        let payload_cipher = entry
            .payload_ciphertext
            .as_deref()
            .and_then(decode_ciphertext)
            .ok_or_else(|| {
                vault_error(
                    "vault_export_invalid",
                    "export payload ciphertext is invalid",
                )
            })?;
        // Authenticate the payload too, before any entry can be applied.
        let _plain = decrypt_with_key(
            &dek,
            &payload_nonce,
            &payload_cipher,
            &aad("payload", &entry.purpose, &entry.id),
            "vault_sync_passphrase_invalid",
            "sync passphrase is wrong or the encrypted export was tampered with",
        )?;
        decrypted.push(DecryptedExport {
            entry,
            dek: Some(dek),
        });
    }
    Ok((passphrase_key, decrypted))
}

fn local_entry_from_export(
    export_entry: &ExportEntry,
    dek: Option<&[u8; KEY_LEN]>,
    device_key: &[u8; KEY_LEN],
) -> StorageResult<VaultEntry> {
    if export_entry.deleted {
        return Ok(VaultEntry {
            id: export_entry.id.clone(),
            purpose: export_entry.purpose.clone(),
            revision: export_entry.revision,
            updated_at_ms: export_entry.updated_at_ms,
            deleted: true,
            payload_nonce: None,
            payload_ciphertext: None,
            local_wrap: None,
        });
    }
    let dek =
        dek.ok_or_else(|| vault_error("vault_export_invalid", "active export entry has no DEK"))?;
    let local_wrap = make_local_wrap(dek, device_key, &export_entry.purpose, &export_entry.id)?;
    Ok(VaultEntry {
        id: export_entry.id.clone(),
        purpose: export_entry.purpose.clone(),
        revision: export_entry.revision,
        updated_at_ms: export_entry.updated_at_ms,
        deleted: false,
        payload_nonce: export_entry.payload_nonce.clone(),
        payload_ciphertext: export_entry.payload_ciphertext.clone(),
        local_wrap: Some(local_wrap),
    })
}

fn rewrap_sync_dek(
    export_entry: &ExportEntry,
    dek: &[u8; KEY_LEN],
    new_key: &[u8; KEY_LEN],
) -> StorageResult<ExportEntry> {
    if export_entry.deleted {
        return Ok(ExportEntry {
            id: export_entry.id.clone(),
            purpose: export_entry.purpose.clone(),
            revision: export_entry.revision,
            updated_at_ms: export_entry.updated_at_ms,
            deleted: true,
            payload_nonce: None,
            payload_ciphertext: None,
            wrapped_dek: None,
        });
    }
    let wrapped_dek = make_sync_wrap(dek, new_key, &export_entry.purpose, &export_entry.id)?;
    Ok(ExportEntry {
        id: export_entry.id.clone(),
        purpose: export_entry.purpose.clone(),
        revision: export_entry.revision,
        updated_at_ms: export_entry.updated_at_ms,
        deleted: false,
        payload_nonce: export_entry.payload_nonce.clone(),
        payload_ciphertext: export_entry.payload_ciphertext.clone(),
        wrapped_dek: Some(wrapped_dek),
    })
}

fn same_encrypted_state(local: &VaultEntry, incoming: &VaultEntry) -> bool {
    if local.deleted != incoming.deleted {
        return false;
    }
    if local.deleted {
        return true;
    }
    local.payload_nonce == incoming.payload_nonce
        && local.payload_ciphertext == incoming.payload_ciphertext
}

impl CredentialVault {
    /// Open a vault using a random 256-bit device key stored in the Windows
    /// Credential Manager (service `Sonora`, account
    /// `credential-vault-device-key`). The key is generated on first use.
    /// Other platforms/feature-disabled builds return `device_key_unavailable`.
    pub fn open(path: impl Into<PathBuf>) -> StorageResult<Self> {
        let key = load_or_create_os_key()?;
        Self::open_with_key(path, *key)
    }

    /// Open a vault using an injected 32-byte device key. Tests, portable
    /// builds, and embedders with their own unlocked key source use this.
    pub fn open_with_key(
        path: impl Into<PathBuf>,
        device_key: [u8; KEY_LEN],
    ) -> StorageResult<Self> {
        let path = path.into();
        let document = load_document(&path)?;
        Ok(Self {
            path,
            device_key: Zeroizing::new(device_key),
            document: Mutex::new(document),
        })
    }

    /// Encrypt and upsert a credential envelope. The payload can be any
    /// serializable JSON value, for example `BTreeMap<String,String>` provider
    /// secrets. Returns the new monotonic revision for this credential ID.
    pub fn put<T: Serialize + ?Sized>(
        &self,
        id: &str,
        purpose: &str,
        payload: &T,
    ) -> StorageResult<u64> {
        validate_labels(id, purpose)?;
        let plaintext = Zeroizing::new(serde_json::to_vec(payload).map_err(|_| {
            vault_error(
                "vault_payload_serialize_failed",
                "credential payload could not be serialized as JSON",
            )
        })?);
        let mut document = self.document.lock();
        let (revision, updated_at_ms) = match document.entries.get(id) {
            Some(existing) => {
                if existing.purpose != purpose {
                    return Err(vault_error(
                        "vault_purpose_mismatch",
                        "credential ID already belongs to a different purpose",
                    ));
                }
                let revision = existing.revision.checked_add(1).ok_or_else(|| {
                    vault_error(
                        "vault_revision_overflow",
                        "credential revision reached its limit",
                    )
                })?;
                (
                    revision,
                    now_ms().max(existing.updated_at_ms.saturating_add(1)),
                )
            }
            None => (1, now_ms()),
        };
        let entry = active_entry(
            id,
            purpose,
            revision,
            updated_at_ms,
            &plaintext,
            &self.device_key,
        )?;
        let previous = document.entries.insert(id.to_string(), entry);
        if let Err(error) =
            serialize_document(&document).and_then(|bytes| atomic_write(&self.path, &bytes))
        {
            match previous {
                Some(old) => {
                    document.entries.insert(id.to_string(), old);
                }
                None => {
                    document.entries.remove(id);
                }
            }
            return Err(error);
        }
        Ok(revision)
    }

    /// Decrypt and deserialize a credential envelope. Returns `None` when the
    /// ID is absent, deleted, or stored under a different purpose.
    pub fn get<T: DeserializeOwned>(&self, id: &str, purpose: &str) -> StorageResult<Option<T>> {
        validate_labels(id, purpose)?;
        let entry = {
            let document = self.document.lock();
            match document.entries.get(id) {
                Some(entry) if !entry.deleted && entry.purpose == purpose => entry.clone(),
                _ => return Ok(None),
            }
        };
        validate_cipher_fields(&entry)?;
        let dek = unwrap_local_dek(&entry, &self.device_key)?;
        let nonce = entry
            .payload_nonce
            .as_deref()
            .and_then(decode_array::<NONCE_LEN>)
            .ok_or_else(|| vault_error("vault_entry_corrupt", "vault payload nonce is invalid"))?;
        let ciphertext = entry
            .payload_ciphertext
            .as_deref()
            .and_then(decode_ciphertext)
            .ok_or_else(|| {
                vault_error("vault_entry_corrupt", "vault payload ciphertext is invalid")
            })?;
        let plaintext = decrypt_with_key(
            &dek,
            &nonce,
            &ciphertext,
            &aad("payload", &entry.purpose, &entry.id),
            "vault_decryption_failed",
            "credential payload failed authentication (tampered ciphertext or metadata)",
        )?;
        serde_json::from_slice(&plaintext).map(Some).map_err(|_| {
            vault_error(
                "vault_payload_decode_failed",
                "decrypted credential payload could not be decoded as JSON",
            )
        })
    }

    /// Delete a credential. A revisioned tombstone is retained so encrypted
    /// sync exports propagate the deletion instead of resurrecting old data.
    /// Returns whether an active credential was actually removed.
    pub fn delete(&self, id: &str, purpose: &str) -> StorageResult<bool> {
        validate_labels(id, purpose)?;
        let mut document = self.document.lock();
        let Some(existing) = document.entries.get(id) else {
            return Ok(false);
        };
        if existing.purpose != purpose {
            return Err(vault_error(
                "vault_purpose_mismatch",
                "credential ID already belongs to a different purpose",
            ));
        }
        if existing.deleted {
            return Ok(false);
        }
        let revision = existing.revision.checked_add(1).ok_or_else(|| {
            vault_error(
                "vault_revision_overflow",
                "credential revision reached its limit",
            )
        })?;
        let updated_at_ms = now_ms().max(existing.updated_at_ms.saturating_add(1));
        let previous = document.entries.get(id).cloned();
        document.entries.insert(
            id.to_string(),
            VaultEntry {
                id: id.to_string(),
                purpose: purpose.to_string(),
                revision,
                updated_at_ms,
                deleted: true,
                payload_nonce: None,
                payload_ciphertext: None,
                local_wrap: None,
            },
        );
        if let Err(error) =
            serialize_document(&document).and_then(|bytes| atomic_write(&self.path, &bytes))
        {
            if let Some(old) = previous {
                document.entries.insert(id.to_string(), old);
            }
            return Err(error);
        }
        Ok(true)
    }

    /// Number of active credentials (deleted tombstones excluded).
    pub fn active_count(&self) -> usize {
        self.document
            .lock()
            .entries
            .values()
            .filter(|entry| !entry.deleted)
            .count()
    }

    /// Export all credentials and deletion tombstones as encrypted JSON bytes.
    ///
    /// A fresh 16-byte salt and Argon2id parameters wrap each DEK under a KEK
    /// derived from `passphrase`. The local device wrapping is not included.
    /// No plaintext or unwrapped DEK is serialized.
    pub fn export_encrypted(&self, passphrase: &str) -> StorageResult<Vec<u8>> {
        validate_passphrase(passphrase)?;
        let document = self.document.lock();
        let salt = random_array::<SALT_LEN>();
        let kdf = default_kdf(salt);
        let passphrase_key = derive_passphrase_key(passphrase, &kdf, &salt)?;
        let mut entries = Vec::with_capacity(document.entries.len());
        for entry in document.entries.values() {
            if entry.deleted {
                entries.push(ExportEntry {
                    id: entry.id.clone(),
                    purpose: entry.purpose.clone(),
                    revision: entry.revision,
                    updated_at_ms: entry.updated_at_ms,
                    deleted: true,
                    payload_nonce: None,
                    payload_ciphertext: None,
                    wrapped_dek: None,
                });
            } else {
                let dek = unwrap_local_dek(entry, &self.device_key)?;
                let wrapped_dek = make_sync_wrap(&dek, &passphrase_key, &entry.purpose, &entry.id)?;
                entries.push(ExportEntry {
                    id: entry.id.clone(),
                    purpose: entry.purpose.clone(),
                    revision: entry.revision,
                    updated_at_ms: entry.updated_at_ms,
                    deleted: false,
                    payload_nonce: entry.payload_nonce.clone(),
                    payload_ciphertext: entry.payload_ciphertext.clone(),
                    wrapped_dek: Some(wrapped_dek),
                });
            }
        }
        serialize_export(&VaultExport {
            format: EXPORT_FORMAT.into(),
            version: ENVELOPE_VERSION,
            kdf,
            entries,
        })
    }

    /// Decrypt an export using its passphrase, wrap each DEK under this
    /// vault's local device key, and merge by revision. All entries are
    /// authenticated before any local change; a conflict leaves the vault
    /// untouched. Higher revisions win, equal revisions with equal timestamps
    /// and different states are a conflict, and equal states are idempotent.
    pub fn import_with_passphrase(
        &self,
        encrypted: &[u8],
        passphrase: &str,
    ) -> StorageResult<VaultImportReport> {
        validate_passphrase(passphrase)?;
        let export = parse_export(encrypted)?;
        let (_passphrase_key, decrypted) = decrypt_export(&export, passphrase)?;
        let mut incoming = Vec::with_capacity(decrypted.len());
        for item in &decrypted {
            let local = local_entry_from_export(item.entry, item.dek.as_deref(), &self.device_key)?;
            validate_cipher_fields(&local)?;
            incoming.push(local);
        }
        let mut document = self.document.lock();
        let mut working = document.clone();
        let mut report = VaultImportReport::default();
        for candidate in incoming {
            let existing = working.entries.get(&candidate.id);
            let apply = match existing {
                None => true,
                Some(local) => {
                    if local.purpose != candidate.purpose {
                        return Err(vault_error(
                            "vault_sync_conflict",
                            "a credential ID in the import belongs to a different purpose (sync conflict)",
                        ));
                    }
                    if candidate.revision > local.revision {
                        true
                    } else if candidate.revision < local.revision {
                        false
                    } else if same_encrypted_state(local, &candidate) {
                        report.unchanged += 1;
                        continue;
                    } else if candidate.updated_at_ms == local.updated_at_ms {
                        return Err(vault_error(
                            "vault_sync_conflict",
                            "two different modifications share the same credential revision and timestamp",
                        ));
                    } else {
                        candidate.updated_at_ms > local.updated_at_ms
                    }
                }
            };
            if !apply {
                report.unchanged += 1;
                continue;
            }
            let existing = working.entries.get(&candidate.id).cloned();
            match (&existing, candidate.deleted) {
                (None, false) => report.inserted += 1,
                (None, true) => {
                    // Keeping a new tombstone prevents a later stale export
                    // from resurrecting an ID that was never active locally.
                    report.deletions_applied += 1;
                }
                (Some(_), true) if existing.as_ref().is_some_and(|entry| entry.deleted) => {
                    report.unchanged += 1;
                }
                (Some(_), true) => report.deletions_applied += 1,
                (Some(_), false) => report.updated += 1,
            }
            working.entries.insert(candidate.id.clone(), candidate);
        }
        if report.inserted + report.updated + report.deletions_applied > 0 {
            let bytes = serialize_document(&working)?;
            atomic_write(&self.path, &bytes)?;
            *document = working;
        }
        Ok(report)
    }

    /// Rotate the sync passphrase of an encrypted export without touching the
    /// vault file. A new salt and fresh AES-GCM nonces wrap each DEK under the
    /// new passphrase. Returns encrypted JSON bytes suitable for sync.
    pub fn rewrap(
        encrypted: &[u8],
        old_passphrase: &str,
        new_passphrase: &str,
    ) -> StorageResult<Vec<u8>> {
        validate_passphrase(old_passphrase)?;
        validate_passphrase(new_passphrase)?;
        let export = parse_export(encrypted)?;
        let (_old_key, decrypted) = decrypt_export(&export, old_passphrase)?;
        let salt = random_array::<SALT_LEN>();
        let kdf = default_kdf(salt);
        let new_key = derive_passphrase_key(new_passphrase, &kdf, &salt)?;
        let mut entries = Vec::with_capacity(decrypted.len());
        for item in decrypted {
            if item.entry.deleted {
                entries.push(rewrap_sync_dek(item.entry, &[0u8; KEY_LEN], &new_key)?);
            } else {
                let dek = item.dek.as_ref().ok_or_else(|| {
                    vault_error("vault_export_invalid", "active export entry has no DEK")
                })?;
                entries.push(rewrap_sync_dek(item.entry, dek, &new_key)?);
            }
        }
        serialize_export(&VaultExport {
            format: EXPORT_FORMAT.into(),
            version: ENVELOPE_VERSION,
            kdf,
            entries,
        })
    }

    /// Re-wrap every active DEK under a new local device key, atomically
    /// replacing the vault file. The old key stops working after this returns.
    pub fn rewrap_local_key(&mut self, new_device_key: [u8; KEY_LEN]) -> StorageResult<()> {
        let mut document = self.document.lock();
        let mut working = document.clone();
        for entry in working.entries.values_mut() {
            if entry.deleted {
                continue;
            }
            let dek = unwrap_local_dek(entry, &self.device_key)?;
            entry.local_wrap = Some(make_local_wrap(
                &dek,
                &new_device_key,
                &entry.purpose,
                &entry.id,
            )?);
        }
        validate_document(&working)?;
        let bytes = serialize_document(&working)?;
        atomic_write(&self.path, &bytes)?;
        *document = working;
        self.device_key = Zeroizing::new(new_device_key);
        Ok(())
    }
}

#[cfg(all(feature = "os-keyring", target_os = "windows"))]
fn load_or_create_os_key() -> StorageResult<Zeroizing<[u8; KEY_LEN]>> {
    use keyring::{Entry, Error};
const SERVICE: &str = "Sonora";
// Compatibility decision: keep the original OS keyring service name. Existing
// installs already stored their device key under `Sonora`; renaming the service
// would strand that key even if a new name were tried first, so both old and
// new branding deliberately resolve to this single keyring entry.
    const ACCOUNT: &str = "credential-vault-device-key";
    let entry = Entry::new(SERVICE, ACCOUNT).map_err(|_| {
        vault_error(
            "device_key_unavailable",
            "Windows Credential Manager entry could not be opened",
        )
    })?;
    match entry.get_password() {
        Ok(encoded) => {
            let encoded = Zeroizing::new(encoded);
            let key = decode_array::<KEY_LEN>(&encoded).ok_or_else(|| {
                vault_error(
                    "device_key_corrupt",
                    "stored vault device key has an invalid format",
                )
            })?;
            Ok(Zeroizing::new(key))
        }
        Err(Error::NoEntry) => {
            let key = Zeroizing::new(random_array::<KEY_LEN>());
            let encoded = Zeroizing::new(b64(&key[..]));
            entry.set_password(&encoded).map_err(|_| {
                vault_error(
                    "device_key_unavailable",
                    "vault device key could not be stored in Windows Credential Manager",
                )
            })?;
            Ok(key)
        }
        Err(_) => Err(vault_error(
            "device_key_unavailable",
            "vault device key could not be read from Windows Credential Manager",
        )),
    }
}

#[cfg(not(all(feature = "os-keyring", target_os = "windows")))]
fn load_or_create_os_key() -> StorageResult<Zeroizing<[u8; KEY_LEN]>> {
    Err(vault_error(
        "device_key_unavailable",
        "OS keyring is only wired for Windows in this build; use CredentialVault::open_with_key with an injected key",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use tempfile::tempdir;

    fn test_key(byte: u8) -> [u8; KEY_LEN] {
        [byte; KEY_LEN]
    }

    fn payload() -> BTreeMap<String, String> {
        BTreeMap::from([
            ("cookie".into(), "super-secret-cookie-value".into()),
            ("password".into(), "super-secret-password-value".into()),
        ])
    }

    #[test]
    fn round_trip_random_nonces_delete_and_redacted_debug() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("vault.json");
        let vault = CredentialVault::open_with_key(&path, test_key(7)).unwrap();
        assert_eq!(
            vault
                .put("provider-a", "provider_secrets", &payload())
                .unwrap(),
            1
        );
        let first: BTreeMap<String, String> = vault
            .get("provider-a", "provider_secrets")
            .unwrap()
            .unwrap();
        assert_eq!(first, payload());
        let first_file = fs::read_to_string(&path).unwrap();
        assert!(!first_file.contains("super-secret-cookie-value"));
        assert!(!first_file.contains("super-secret-password-value"));
        let first_doc: VaultFile = serde_json::from_str(&first_file).unwrap();
        let first_nonce = first_doc.entries["provider-a"]
            .payload_nonce
            .clone()
            .unwrap();
        let first_cipher = first_doc.entries["provider-a"]
            .payload_ciphertext
            .clone()
            .unwrap();

        assert_eq!(
            vault
                .put("provider-a", "provider_secrets", &payload())
                .unwrap(),
            2
        );
        let second_doc: VaultFile =
            serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_ne!(
            first_nonce,
            second_doc.entries["provider-a"]
                .payload_nonce
                .clone()
                .unwrap()
        );
        assert_ne!(
            first_cipher,
            second_doc.entries["provider-a"]
                .payload_ciphertext
                .clone()
                .unwrap()
        );
        assert!(vault
            .get::<BTreeMap<String, String>>("provider-a", "other_purpose")
            .unwrap()
            .is_none());
        assert!(vault
            .put("provider-a", "other_purpose", &payload())
            .is_err());
        assert_eq!(vault.active_count(), 1);
        let debug = format!("{vault:?}");
        assert!(debug.contains("redacted"));
        assert!(!debug.contains("provider-a"));
        assert!(!debug.contains(&path.display().to_string()));
        assert!(!debug.contains("super-secret"));

        assert!(vault.delete("provider-a", "provider_secrets").unwrap());
        assert!(vault
            .get::<BTreeMap<String, String>>("provider-a", "provider_secrets")
            .unwrap()
            .is_none());
        assert!(!vault.delete("provider-a", "provider_secrets").unwrap());
        assert_eq!(vault.active_count(), 0);
        // Reopen from disk and verify persistence.
        let reopened = CredentialVault::open_with_key(&path, test_key(7)).unwrap();
        assert!(reopened
            .get::<BTreeMap<String, String>>("provider-a", "provider_secrets")
            .unwrap()
            .is_none());
    }

    #[test]
    fn wrong_device_key_and_tampered_payload_or_wrapper_fail_closed() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("vault.json");
        let vault = CredentialVault::open_with_key(&path, test_key(1)).unwrap();
        vault
            .put("p", "provider_secrets", &json!({"secret":"must-not-leak"}))
            .unwrap();
        let wrong = CredentialVault::open_with_key(&path, test_key(2)).unwrap();
        let error = wrong.get::<Value>("p", "provider_secrets").unwrap_err();
        assert_eq!(error.code(), "vault_entry_key_unwrap_failed");

        let original = fs::read_to_string(&path).unwrap();

        let mut cipher_doc: VaultFile = serde_json::from_str(&original).unwrap();
        let cipher = cipher_doc
            .entries
            .get_mut("p")
            .unwrap()
            .payload_ciphertext
            .as_mut()
            .unwrap();
        let mut raw = unb64(cipher).unwrap();
        raw[0] ^= 0x40;
        *cipher = b64(&raw);
        fs::write(&path, serde_json::to_vec(&cipher_doc).unwrap()).unwrap();
        let vault = CredentialVault::open_with_key(&path, test_key(1)).unwrap();
        let error = vault.get::<Value>("p", "provider_secrets").unwrap_err();
        assert_eq!(error.code(), "vault_decryption_failed");

        let mut wrap_doc: VaultFile = serde_json::from_str(&original).unwrap();
        let wrap = wrap_doc
            .entries
            .get_mut("p")
            .unwrap()
            .local_wrap
            .as_mut()
            .unwrap();
        let mut raw = unb64(&wrap.ciphertext).unwrap();
        raw[0] ^= 0x20;
        wrap.ciphertext = b64(&raw);
        fs::write(&path, serde_json::to_vec(&wrap_doc).unwrap()).unwrap();
        let vault = CredentialVault::open_with_key(&path, test_key(1)).unwrap();
        let error = vault.get::<Value>("p", "provider_secrets").unwrap_err();
        assert_eq!(error.code(), "vault_entry_key_unwrap_failed");

        wrap_doc.entries.get_mut("p").unwrap().purpose = "changed-purpose".into();
        fs::write(&path, serde_json::to_vec(&wrap_doc).unwrap()).unwrap();
        let vault = CredentialVault::open_with_key(&path, test_key(1)).unwrap();
        let error = vault.get::<Value>("p", "changed-purpose").unwrap_err();
        assert_eq!(error.code(), "vault_entry_key_unwrap_failed");
    }

    use serde_json::Value;

    #[test]
    fn export_import_wrong_passphrase_tamper_rewrap_and_no_plaintext() {
        let dir = tempdir().unwrap();
        let source_path = dir.path().join("source.json");
        let target_path = dir.path().join("target.json");
        let source = CredentialVault::open_with_key(&source_path, test_key(3)).unwrap();
        source
            .put("provider-a", "provider_secrets", &payload())
            .unwrap();
        source
            .put(
                "provider-b",
                "provider_secrets",
                &json!({"token":"second-secret-token"}),
            )
            .unwrap();
        let export = source
            .export_encrypted("old correct horse passphrase")
            .unwrap();
        let export_text = String::from_utf8(export.clone()).unwrap();
        assert!(!export_text.contains("super-secret"));
        assert!(!export_text.contains("second-secret-token"));
        assert!(!export_text.contains("local_wrap"));
        let parsed: VaultExport = serde_json::from_slice(&export).unwrap();
        assert_eq!(parsed.kdf.algorithm, "Argon2id");
        assert_eq!(parsed.kdf.memory_kib, 19456);
        let second_export = source
            .export_encrypted("old correct horse passphrase")
            .unwrap();
        let parsed_second: VaultExport = serde_json::from_slice(&second_export).unwrap();
        assert_ne!(parsed.kdf.salt, parsed_second.kdf.salt);
        assert_ne!(
            parsed.entries[0].wrapped_dek.as_ref().unwrap().nonce,
            parsed_second.entries[0].wrapped_dek.as_ref().unwrap().nonce
        );

        let target = CredentialVault::open_with_key(&target_path, test_key(9)).unwrap();
        let wrong = target
            .import_with_passphrase(&export, "wrong passphrase")
            .unwrap_err();
        assert_eq!(wrong.code(), "vault_sync_passphrase_invalid");
        assert_eq!(target.active_count(), 0);
        let report = target
            .import_with_passphrase(&export, "old correct horse passphrase")
            .unwrap();
        assert_eq!(report.inserted, 2);
        assert_eq!(
            target
                .get::<BTreeMap<String, String>>("provider-a", "provider_secrets")
                .unwrap()
                .unwrap(),
            payload()
        );
        assert_eq!(
            target
                .get::<Value>("provider-b", "provider_secrets")
                .unwrap()
                .unwrap(),
            json!({"token":"second-secret-token"})
        );
        assert!(!fs::read_to_string(&target_path)
            .unwrap()
            .contains("super-secret"));
        // Re-importing the same export is idempotent.
        let again = target
            .import_with_passphrase(&export, "old correct horse passphrase")
            .unwrap();
        assert_eq!(again.unchanged, 2);

        // Tamper with an exported payload ciphertext: reject before applying.
        let mut tampered = parsed.clone();
        let mut raw = unb64(tampered.entries[0].payload_ciphertext.as_ref().unwrap()).unwrap();
        raw[0] ^= 0x01;
        tampered.entries[0].payload_ciphertext = Some(b64(&raw));
        let tampered_bytes = serde_json::to_vec(&tampered).unwrap();
        let err = target
            .import_with_passphrase(&tampered_bytes, "old correct horse passphrase")
            .unwrap_err();
        assert_eq!(err.code(), "vault_sync_passphrase_invalid");

        // Rotate the sync passphrase; old passphrase stops working, data survives.
        let rotated =
            CredentialVault::rewrap(&export, "old correct horse passphrase", "new passphrase")
                .unwrap();
        assert!(!String::from_utf8(rotated.clone())
            .unwrap()
            .contains("super-secret"));
        assert_eq!(
            target
                .import_with_passphrase(&rotated, "old correct horse passphrase")
                .unwrap_err()
                .code(),
            "vault_sync_passphrase_invalid"
        );
        let third_path = dir.path().join("third.json");
        let third = CredentialVault::open_with_key(&third_path, test_key(11)).unwrap();
        third
            .import_with_passphrase(&rotated, "new passphrase")
            .unwrap();
        assert_eq!(
            third
                .get::<Value>("provider-b", "provider_secrets")
                .unwrap()
                .unwrap(),
            json!({"token":"second-secret-token"})
        );
    }

    #[test]
    fn sync_merges_by_revision_and_propagates_tombstones() {
        let dir = tempdir().unwrap();
        let a_path = dir.path().join("a.json");
        let b_path = dir.path().join("b.json");
        let a = CredentialVault::open_with_key(&a_path, test_key(1)).unwrap();
        let b = CredentialVault::open_with_key(&b_path, test_key(2)).unwrap();
        a.put("shared", "provider_secrets", &json!({"v":1}))
            .unwrap();
        let initial = a.export_encrypted("sync pass").unwrap();
        assert_eq!(
            b.import_with_passphrase(&initial, "sync pass")
                .unwrap()
                .inserted,
            1
        );

        a.put("shared", "provider_secrets", &json!({"v":2}))
            .unwrap();
        let a_export = a.export_encrypted("sync pass").unwrap();
        let report = b.import_with_passphrase(&a_export, "sync pass").unwrap();
        assert_eq!(report.updated, 1);
        assert_eq!(
            b.get::<Value>("shared", "provider_secrets")
                .unwrap()
                .unwrap(),
            json!({"v":2})
        );

        // Stale initial export must not overwrite revision 2.
        let stale = b.import_with_passphrase(&initial, "sync pass").unwrap();
        assert_eq!(stale.unchanged, 1);
        assert_eq!(
            b.get::<Value>("shared", "provider_secrets")
                .unwrap()
                .unwrap(),
            json!({"v":2})
        );

        // Two clones of revision 2 diverge to revision 3 independently.
        let left_path = dir.path().join("left.json");
        let right_path = dir.path().join("right.json");
        let left = CredentialVault::open_with_key(&left_path, test_key(3)).unwrap();
        let right = CredentialVault::open_with_key(&right_path, test_key(4)).unwrap();
        left.import_with_passphrase(&a_export, "sync pass").unwrap();
        right
            .import_with_passphrase(&a_export, "sync pass")
            .unwrap();
        left.put("shared", "provider_secrets", &json!({"v":3}))
            .unwrap();
        right
            .put("shared", "provider_secrets", &json!({"v":"other"}))
            .unwrap();
        let mut left_export: VaultExport =
            serde_json::from_slice(&left.export_encrypted("sync pass").unwrap()).unwrap();
        let right_export: VaultExport =
            serde_json::from_slice(&right.export_encrypted("sync pass").unwrap()).unwrap();
        assert_eq!(left_export.entries[0].revision, 3);
        assert_eq!(right_export.entries[0].revision, 3);
        // Give the divergent edits identical revision and timestamp.
        left_export.entries[0].updated_at_ms = right_export.entries[0].updated_at_ms;
        let conflict_export = serde_json::to_vec(&left_export).unwrap();
        let err = right
            .import_with_passphrase(&conflict_export, "sync pass")
            .unwrap_err();
        assert_eq!(err.code(), "vault_sync_conflict");
        assert_eq!(
            right
                .get::<Value>("shared", "provider_secrets")
                .unwrap()
                .unwrap(),
            json!({"v":"other"})
        );

        // Delete on A (revision 3 tombstone), sync to B (revision 2), then
        // verify stale active exports cannot resurrect the credential.
        a.delete("shared", "provider_secrets").unwrap();
        let deleted_export = a.export_encrypted("sync pass").unwrap();
        let report = b
            .import_with_passphrase(&deleted_export, "sync pass")
            .unwrap();
        assert_eq!(report.deletions_applied, 1);
        assert!(b
            .get::<Value>("shared", "provider_secrets")
            .unwrap()
            .is_none());
        assert_eq!(
            b.import_with_passphrase(&a_export, "sync pass")
                .unwrap()
                .unchanged,
            1
        );
        assert!(b
            .get::<Value>("shared", "provider_secrets")
            .unwrap()
            .is_none());
    }

    #[test]
    fn rewrap_local_key_rotates_device_key() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("vault.json");
        let mut vault = CredentialVault::open_with_key(&path, test_key(4)).unwrap();
        vault
            .put("a", "provider_secrets", &json!({"token":"rotate-me"}))
            .unwrap();
        let before: VaultFile = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        vault.rewrap_local_key(test_key(5)).unwrap();
        let after: VaultFile = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_ne!(
            before.entries["a"].local_wrap.as_ref().unwrap().nonce,
            after.entries["a"].local_wrap.as_ref().unwrap().nonce
        );
        assert_eq!(
            before.entries["a"].payload_ciphertext,
            after.entries["a"].payload_ciphertext
        );
        assert_eq!(
            vault
                .get::<Value>("a", "provider_secrets")
                .unwrap()
                .unwrap(),
            json!({"token":"rotate-me"})
        );
        let old = CredentialVault::open_with_key(&path, test_key(4)).unwrap();
        assert_eq!(
            old.get::<Value>("a", "provider_secrets")
                .unwrap_err()
                .code(),
            "vault_entry_key_unwrap_failed"
        );
        let new = CredentialVault::open_with_key(&path, test_key(5)).unwrap();
        assert_eq!(
            new.get::<Value>("a", "provider_secrets").unwrap().unwrap(),
            json!({"token":"rotate-me"})
        );
    }
}
