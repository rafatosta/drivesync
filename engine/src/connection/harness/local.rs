//! Real-filesystem helpers for the local side of a scenario.
use super::drive::{sha256_hex, Entry};
use std::{
    collections::HashMap,
    os::unix::{ffi::OsStrExt, fs::MetadataExt},
    path::{Path, PathBuf},
};

/// Content digests keyed by path, size, mtime and inode, so unchanged files are hashed once.
type DigestCache = HashMap<(PathBuf, u64, i64, u64), String>;

/// A synchronized local root inside the harness' private temporary directory.
#[derive(Clone)]
pub(crate) struct Local {
    pub root: PathBuf,
    digests: std::sync::Arc<std::sync::Mutex<DigestCache>>,
}

/// A private filesystem entry observed with the metadata needed to classify recovery staging.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PrivateEntry {
    pub path: PathBuf,
    pub directory: bool,
    pub size: Option<u64>,
    pub identity: crate::models::LocalIdentity,
    pub checksum: Option<crate::models::Checksum>,
}

/// Entries the Engine creates for its own bookkeeping; they are not user content.
fn private(name: &std::ffi::OsStr) -> bool {
    let bytes = name.as_bytes();
    bytes == b".drivesync" || bytes.starts_with(b".drivesync-")
}

impl Local {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            digests: Default::default(),
        }
    }
    pub fn path(&self, rel: &str) -> PathBuf {
        self.root.join(rel)
    }
    pub fn mkdir(&self, rel: &str) {
        std::fs::create_dir_all(self.path(rel)).unwrap();
    }
    pub fn write(&self, rel: &str, bytes: &[u8]) {
        let path = self.path(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }
    /// Writes through a sibling temporary name and an atomic rename, as most editors do.
    pub fn write_atomic(&self, rel: &str, bytes: &[u8]) {
        let path = self.path(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let temporary = path.with_extension("harness-tmp");
        std::fs::write(&temporary, bytes).unwrap();
        std::fs::rename(temporary, path).unwrap();
    }
    pub fn append(&self, rel: &str, bytes: &[u8]) {
        use std::io::Write;
        std::fs::OpenOptions::new()
            .append(true)
            .open(self.path(rel))
            .unwrap()
            .write_all(bytes)
            .unwrap();
    }
    pub fn rename(&self, from: &str, to: &str) {
        let target = self.path(to);
        std::fs::create_dir_all(target.parent().unwrap()).unwrap();
        std::fs::rename(self.path(from), target).unwrap();
    }
    /// Simulates an external permanent removal; the Engine must propagate scope absence using provider trash.
    pub fn remove(&self, rel: &str) {
        let path = self.path(rel);
        if path.is_dir() {
            std::fs::remove_dir_all(path).unwrap();
        } else {
            std::fs::remove_file(path).unwrap();
        }
    }
    /// Moves an entry to the freedesktop trash as a file manager would: same inode, with a
    /// `.trashinfo` recording the original path. Its destination is irrelevant to the Engine’s local-absence decision.
    pub fn trash(&self, rel: &str) {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let trash = super::trash_files().parent().unwrap().to_path_buf();
        // The Engine accepts only owner-private trash directories, as a desktop creates them.
        use std::os::unix::fs::DirBuilderExt;
        for dir in [trash.clone(), trash.join("files"), trash.join("info")] {
            std::fs::DirBuilder::new()
                .mode(0o700)
                .recursive(true)
                .create(dir)
                .unwrap();
        }
        let name = format!(
            "{}.{}",
            Path::new(rel).file_name().unwrap().to_string_lossy(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        );
        let original = self.path(rel);
        let encoded: String = original
            .as_os_str()
            .as_bytes()
            .iter()
            .map(|b| {
                if b.is_ascii_alphanumeric() || b"/-_.~".contains(b) {
                    (*b as char).to_string()
                } else {
                    format!("%{b:02X}")
                }
            })
            .collect();
        std::fs::write(
            trash.join("info").join(format!("{name}.trashinfo")),
            format!("[Trash Info]\nPath={encoded}\nDeletionDate=2026-01-01T00:00:00\n"),
        )
        .unwrap();
        std::fs::rename(original, trash.join("files").join(name)).unwrap();
    }
    pub fn read(&self, rel: &str) -> Vec<u8> {
        std::fs::read(self.path(rel)).unwrap()
    }
    pub fn exists(&self, rel: &str) -> bool {
        self.path(rel).symlink_metadata().is_ok()
    }
    /// Inode of an existing entry, to prove that a rename or move preserved identity.
    pub fn inode(&self, rel: &str) -> u64 {
        use std::os::unix::fs::MetadataExt;
        std::fs::metadata(self.path(rel)).unwrap().ino()
    }
    pub fn identity(&self, rel: &str) -> crate::models::LocalIdentity {
        let metadata = std::fs::symlink_metadata(self.path(rel)).unwrap();
        crate::models::LocalIdentity {
            device_id: metadata.dev(),
            inode: metadata.ino(),
            mount_id: None,
            birth_ns: crate::models::birth_ns(&metadata),
        }
    }
    /// User-visible tree rendered like the remote one; Engine bookkeeping is excluded.
    pub fn tree(&self) -> Vec<Entry> {
        let mut out = Vec::new();
        walk(self, &self.root, "", &mut out);
        out.sort();
        out
    }
    /// Names of Engine bookkeeping entries currently present inside the root.
    pub fn private_entries(&self) -> Vec<PrivateEntry> {
        let mut entries = Vec::new();
        collect_private(self, &self.root, &mut entries);
        entries.sort_by(|a, b| a.path.cmp(&b.path));
        entries
    }
}

fn collect_private(local: &Local, directory: &Path, out: &mut Vec<PrivateEntry>) {
    let Ok(entries) = std::fs::read_dir(directory) else {
        return;
    };
    for entry in entries.filter_map(Result::ok) {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        let relative = path
            .strip_prefix(&local.root)
            .unwrap_or(&path)
            .to_path_buf();
        if private(&entry.file_name()) {
            let Ok(metadata) = std::fs::symlink_metadata(&path) else {
                continue;
            };
            let checksum = if file_type.is_file() && !file_type.is_symlink() {
                let key = (
                    path.clone(),
                    metadata.len(),
                    metadata.mtime_nsec() + metadata.mtime() * 1_000_000_000,
                    metadata.ino(),
                );
                let cached = local.digests.lock().unwrap().get(&key).cloned();
                cached
                    .or_else(|| {
                        let digest = sha256_hex(&std::fs::read(&path).ok()?);
                        local.digests.lock().unwrap().insert(key, digest.clone());
                        Some(digest)
                    })
                    .map(|value| crate::models::Checksum {
                        algorithm: "sha256".into(),
                        value,
                    })
            } else {
                None
            };
            out.push(PrivateEntry {
                path: relative,
                directory: file_type.is_dir(),
                size: file_type.is_file().then_some(metadata.len()),
                identity: crate::models::LocalIdentity {
                    device_id: metadata.dev(),
                    inode: metadata.ino(),
                    mount_id: None,
                    birth_ns: crate::models::birth_ns(&metadata),
                },
                checksum,
            });
            // `.drivesync` is an internal database tree. A transfer directory, if present,
            // remains visible as one private artifact and is not traversed as user content.
            continue;
        }
        if file_type.is_dir() {
            collect_private(local, &path, out);
        }
    }
}

fn walk(local: &Local, directory: &Path, prefix: &str, out: &mut Vec<Entry>) {
    let Ok(entries) = std::fs::read_dir(directory) else {
        return;
    };
    for entry in entries.filter_map(Result::ok) {
        if private(&entry.file_name()) {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        let path = if prefix.is_empty() {
            name
        } else {
            format!("{prefix}/{name}")
        };
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() {
            out.push(Entry {
                path: path.clone(),
                directory: true,
                sha256: None,
                size: None,
            });
            walk(local, &entry.path(), &path, out);
        } else if kind.is_file() {
            let Ok(meta) = entry.metadata() else { continue };
            let key = (
                entry.path(),
                meta.len(),
                meta.mtime_nsec() + meta.mtime() * 1_000_000_000,
                meta.ino(),
            );
            let cached = local.digests.lock().unwrap().get(&key).cloned();
            let sha = cached.unwrap_or_else(|| {
                let digest = sha256_hex(&std::fs::read(entry.path()).unwrap_or_default());
                local.digests.lock().unwrap().insert(key, digest.clone());
                digest
            });
            out.push(Entry {
                path,
                directory: false,
                sha256: Some(sha),
                size: Some(meta.len()),
            });
        }
    }
}
