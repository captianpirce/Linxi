//! Direct local-file and mounted-SMB reader/listing.

use crate::error::{StorageError, StorageResult};
use crate::types::{normalize_relative_key, RemoteEntry};
use sonora_core::{AudioSourceReader, ProviderConfig, ProviderSubtype};
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

/// Platform file reader with a cheap version token for decoder caches.
#[derive(Debug)]
pub struct LocalReader {
    file: File,
    len: u64,
    version: String,
}

impl LocalReader {
    pub fn open(path: &Path) -> StorageResult<Self> {
        let metadata = fs::metadata(path).map_err(map_io_error)?;
        if !metadata.is_file() {
            return Err(StorageError::NotFound {
                code: "local_not_a_file".into(),
                message: "the selected local path is not a regular file".into(),
            });
        }
        let file = File::open(path).map_err(map_io_error)?;
        let len = metadata.len();
        let modified_ms = metadata
            .modified()
            .ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map(|duration| duration.as_millis())
            .unwrap_or(0);
        Ok(Self {
            file,
            len,
            version: format!("local:{modified_ms}:{len}"),
        })
    }
}

impl Read for LocalReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.file.read(buf)
    }
}

impl Seek for LocalReader {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.file.seek(pos)
    }
}

impl AudioSourceReader for LocalReader {
    fn byte_len(&self) -> u64 {
        self.len
    }

    fn version(&self) -> Option<&str> {
        Some(self.version.as_str())
    }
}

fn map_io_error(error: io::Error) -> StorageError {
    let code = match error.kind() {
        io::ErrorKind::NotFound => "local_not_found",
        io::ErrorKind::PermissionDenied => "local_permission_denied",
        io::ErrorKind::InvalidInput => "local_invalid_path",
        _ => "local_io_failed",
    };
    if code == "local_not_found" {
        StorageError::NotFound {
            code: code.into(),
            message: "local path does not exist".into(),
        }
    } else if code == "local_permission_denied" {
        StorageError::PermissionDenied {
            code: code.into(),
            message: "operating system denied access to the local path".into(),
        }
    } else {
        StorageError::Io {
            code: code.into(),
            message: "local filesystem operation failed".into(),
        }
    }
}

/// Normalise user-supplied local or NAS paths. Accepts Windows mapped drives
/// (`Z:\`), UNC paths (`\\nas\music`), and `smb://[user:pass@]host/share/dir`
/// URIs (converted to UNC paths on Windows).
pub fn normalize_local_or_smb_path(raw: &str) -> String {
    let trimmed = raw.trim().trim_matches('"').trim_matches('\'');
    if let Some(rest) = trimmed
        .strip_prefix("smb://")
        .or_else(|| trimmed.strip_prefix("SMB://"))
    {
        let without_auth = match rest.find('@') {
            Some(at) => &rest[at + 1..],
            None => rest,
        };
        let cleaned = without_auth.trim_matches('/');
        #[cfg(target_os = "windows")]
        {
            return format!(r"\\{}", cleaned.replace('/', r"\"));
        }
        #[cfg(not(target_os = "windows"))]
        {
            return format!("//{cleaned}");
        }
    }
    trimmed.to_string()
}

fn configured_root(provider: &ProviderConfig) -> StorageResult<PathBuf> {
    let field = match provider.subtype {
        ProviderSubtype::Local => "path",
        ProviderSubtype::SmbMounted => "mount_path",
        _ => {
            return Err(StorageError::unsupported_capability(
                "not_local_driver",
                "this provider is not a local or mounted-SMB driver",
            ))
        }
    };
    let value = provider
        .config
        .get(field)
        .and_then(|value| value.as_str())
        .map(normalize_local_or_smb_path)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| {
            StorageError::invalid_config(
                "local_root_missing",
                format!("provider config requires a non-empty '{field}' path"),
            )
        })?;
    Ok(PathBuf::from(value))
}

/// Resolve a remote key below a local root without accepting absolute paths,
/// drive prefixes, UNC prefixes, or `..` components.
pub(crate) fn resolve_local_path(
    root: &Path,
    remote_key: &str,
) -> StorageResult<(PathBuf, String)> {
    let key = normalize_relative_key(remote_key)
        .map_err(|message| StorageError::invalid_config("local_path_invalid", message))?;
    let mut path = root.to_path_buf();
    for part in key.split('/').filter(|part| !part.is_empty()) {
        path.push(part);
    }
    Ok((path, key))
}

pub(crate) fn open_local_reader(
    provider: &ProviderConfig,
    remote_key: &str,
) -> StorageResult<LocalReader> {
    let root = configured_root(provider)?;
    let (path, _) = resolve_local_path(&root, remote_key)?;
    LocalReader::open(&path)
}

/// Enumerate a local directory. File-type filtering belongs to the scanner.
pub(crate) fn list_local(
    provider: &ProviderConfig,
    remote_key: &str,
) -> StorageResult<Vec<RemoteEntry>> {
    let root = configured_root(provider)?;
    let (directory, key) = resolve_local_path(&root, remote_key)?;
    let read_dir = fs::read_dir(&directory).map_err(|error| {
        if error.kind() == io::ErrorKind::NotFound {
            StorageError::NotFound {
                code: "local_directory_not_found".into(),
                message: "local directory does not exist".into(),
            }
        } else {
            map_io_error(error)
        }
    })?;
    let mut entries = Vec::new();
    for item in read_dir {
        let item = item.map_err(map_io_error)?;
        let name = item.file_name().to_string_lossy().into_owned();
        let metadata = match item.metadata() {
            Ok(metadata) => metadata,
            Err(_) => continue,
        };
        let child_key = if key.is_empty() {
            name.clone()
        } else {
            format!("{key}/{name}")
        };
        let remote_path = format!("/{child_key}");
        let modified_ms = metadata
            .modified()
            .ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map(|duration| duration.as_millis() as i64);
        if metadata.is_dir() {
            entries.push(RemoteEntry::directory(
                child_key,
                remote_path,
                name,
                modified_ms,
            ));
        } else {
            entries.push(RemoteEntry {
                remote_key: child_key,
                remote_path,
                name,
                is_dir: false,
                size: Some(metadata.len()),
                modified_ms,
                etag: None,
                content_type: None,
                provider_file_id: None,
            });
        }
    }
    entries.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then_with(|| a.name.cmp(&b.name))
    });
    Ok(entries)
}

pub(crate) fn test_local(provider: &ProviderConfig) -> StorageResult<String> {
    let root = configured_root(provider)?;
    let metadata = fs::metadata(&root).map_err(map_io_error)?;
    if !metadata.is_dir() {
        return Err(StorageError::invalid_config(
            "local_root_not_directory",
            "configured local root is not a directory",
        ));
    }
    fs::read_dir(&root).map_err(map_io_error)?;
    Ok(if provider.subtype == ProviderSubtype::SmbMounted {
        "mounted directory is readable".into()
    } else {
        "local directory is readable".into()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::providers::test_support::provider;
    use std::collections::BTreeMap;
    use tempfile::tempdir;

    #[test]
    fn local_reader_is_random_access_and_limited_to_root() {
        let dir = tempdir().unwrap();
        fs::create_dir_all(dir.path().join("Music")).unwrap();
        fs::write(dir.path().join("Music/a.bin"), b"0123456789").unwrap();
        let mut config = provider(
            ProviderSubtype::Local,
            Some(("path", dir.path().to_str().unwrap())),
        );
        config.display_name = "fixture".into();
        let mut reader = open_local_reader(&config, "Music/a.bin").unwrap();
        assert_eq!(reader.byte_len(), 10);
        let mut head = [0u8; 4];
        reader.read_exact(&mut head).unwrap();
        assert_eq!(&head, b"0123");
        reader.seek(SeekFrom::Start(7)).unwrap();
        let mut tail = [0u8; 3];
        reader.read_exact(&mut tail).unwrap();
        assert_eq!(&tail, b"789");
        let entries = list_local(&config, "").unwrap();
        assert_eq!(entries.len(), 1);
        assert!(entries[0].is_dir);
        assert_eq!(entries[0].remote_key, "Music");
        let children = list_local(&config, &entries[0].remote_key).unwrap();
        assert_eq!(children[0].size, Some(10));
        let err = open_local_reader(&config, "../outside.bin").unwrap_err();
        assert!(matches!(err, StorageError::InvalidConfig { .. }));
        // Compile-time check that the reader can cross a decoder thread.
        fn assert_send<T: Send>() {}
        assert_send::<LocalReader>();
        let _ = BTreeMap::<String, String>::new();
    }

    #[test]
    fn local_health_check_rejects_missing_and_non_directory_roots() {
        let dir = tempdir().unwrap();
        let file = dir.path().join("file.bin");
        fs::write(&file, b"x").unwrap();
        let file_cfg = provider(
            ProviderSubtype::Local,
            Some(("path", file.to_str().unwrap())),
        );
        let err = test_local(&file_cfg).unwrap_err();
        assert_eq!(err.code(), "local_root_not_directory");
        let missing_cfg = provider(
            ProviderSubtype::SmbMounted,
            Some(("mount_path", "Z:\\definitely-missing-sonora-fixture")),
        );
        let err = test_local(&missing_cfg).unwrap_err();
        assert!(matches!(
            err,
            StorageError::NotFound { .. } | StorageError::Io { .. }
        ));
    }

    #[test]
    fn normalizes_local_unc_and_smb_paths() {
        assert_eq!(normalize_local_or_smb_path(r"  Z:\Music  "), r"Z:\Music");
        assert_eq!(
            normalize_local_or_smb_path(r#""\\192.168.1.100\music""#),
            r"\\192.168.1.100\music"
        );
        #[cfg(target_os = "windows")]
        {
            assert_eq!(
                normalize_local_or_smb_path("smb://192.168.1.100/music/album/"),
                r"\\192.168.1.100\music\album"
            );
            assert_eq!(
                normalize_local_or_smb_path("smb://user:pass@nas.local/share/flac"),
                r"\\nas.local\share\flac"
            );
        }
        #[cfg(not(target_os = "windows"))]
        {
            assert_eq!(
                normalize_local_or_smb_path("smb://user:pass@nas.local/share/flac"),
                "//nas.local/share/flac"
            );
        }
    }
}
