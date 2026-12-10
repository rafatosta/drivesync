//! Persistent admission proof, independent of the runtime identity held by the writer lease.
use super::{directory, directory_handle, unavailable};
use crate::{
    connection::{synchronization, EngineResult},
    models::{LocalIdentity, SyncRootId},
    SynchronizationErrorKind,
};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    os::{
        fd::AsRawFd,
        unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt},
    },
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Identity {
    Btrfs {
        filesystem: [u8; 16],
        subvolume: u64,
        inode: u64,
        birth_ns: u128,
    },
    /// Durable authorization identity. `transient_inode` is used only for the
    /// one-time native-to-portal migration and is never written to the marker.
    DocumentPortal {
        document: Vec<u8>,
        subpath: Vec<Vec<u8>>,
        #[serde(default, rename = "inode", skip_serializing)]
        transient_inode: u64,
    },
    Native(LocalIdentity),
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Binding {
    scope: String,
    token: [u8; 32],
    identity: Identity,
}

#[repr(C)]
struct FilesystemInfo {
    max_id: u64,
    num_devices: u64,
    fsid: [u8; 16],
    remaining: [u8; 992],
}

#[repr(C)]
struct InodeLookup {
    tree_id: u64,
    object_id: u64,
    name: [u8; 4080],
}

fn identity(root: &File, runtime: &LocalIdentity, admitted_path: &Path) -> EngineResult<Identity> {
    // FUSE may expose a disconnected dentry as " (deleted)" via /proc/self/fd
    // even while the admitted name still resolves to this inode. Use the path
    // opened component-by-component by WriterLease, never the diagnostic fd link.
    let mut stat = std::mem::MaybeUninit::<libc::statfs>::uninit();
    // A successful fstatfs initializes the output buffer.
    if unsafe { libc::fstatfs(root.as_raw_fd(), stat.as_mut_ptr()) } != 0 {
        return Err(unavailable());
    }
    let filesystem = unsafe { stat.assume_init() }.f_type;
    if filesystem == libc::FUSE_SUPER_MAGIC {
        if let Some((document, subpath)) = document_portal_path(admitted_path) {
            return Ok(Identity::DocumentPortal {
                document,
                subpath,
                transient_inode: runtime.inode,
            });
        }
    }
    if filesystem != libc::BTRFS_SUPER_MAGIC {
        return Ok(Identity::Native(runtime.clone()));
    }

    // Linux UAPI: FS_INFO returns the filesystem UUID. INO_LOOKUP with tree 0
    // and object BTRFS_FIRST_FREE_OBJECTID returns the descriptor's subvolume.
    let mut fs_info = FilesystemInfo {
        max_id: 0,
        num_devices: 0,
        fsid: [0; 16],
        remaining: [0; 992],
    };
    let mut lookup = InodeLookup {
        tree_id: 0,
        object_id: 256,
        name: [0; 4080],
    };
    let fd = root.as_raw_fd();
    if unsafe { libc::ioctl(fd, libc::_IOR::<FilesystemInfo>(0x94, 31), &mut fs_info) } != 0
        || unsafe { libc::ioctl(fd, libc::_IOWR::<InodeLookup>(0x94, 18), &mut lookup) } != 0
        || fs_info.fsid == [0; 16]
        || lookup.tree_id == 0
    {
        return Err(unavailable());
    }
    Ok(Identity::Btrfs {
        filesystem: fs_info.fsid,
        subvolume: lookup.tree_id,
        inode: runtime.inode,
        birth_ns: runtime.birth_ns.ok_or_else(unavailable)?,
    })
}

fn document_portal_path(path: &Path) -> Option<(Vec<u8>, Vec<Vec<u8>>)> {
    use std::os::unix::ffi::OsStrExt;
    let mut mounts = vec![PathBuf::from("/run/flatpak/doc")];
    if let Some(runtime) = std::env::var_os("XDG_RUNTIME_DIR") {
        mounts.push(PathBuf::from(runtime).join("doc"));
    }
    for mount in mounts {
        let Ok(relative) = path.strip_prefix(mount) else {
            continue;
        };
        let parts: Vec<_> = relative
            .components()
            .filter_map(|part| match part {
                std::path::Component::Normal(name) => Some(name.as_bytes().to_vec()),
                _ => None,
            })
            .collect();
        if let Some((document, subpath)) = parts.split_first() {
            if !document.is_empty() {
                return Some((document.clone(), subpath.to_vec()));
            }
        }
    }
    None
}

pub(super) fn supports_missing_birth_time(root: &File, admitted_path: &Path) -> bool {
    let mut stat = std::mem::MaybeUninit::<libc::statfs>::uninit();
    (unsafe { libc::fstatfs(root.as_raw_fd(), stat.as_mut_ptr()) }) == 0
        && unsafe { stat.assume_init() }.f_type == libc::FUSE_SUPER_MAGIC
        && document_portal_path(admitted_path).is_some()
}

pub(super) fn is_document_portal_identity(root: &File, admitted_path: &Path) -> bool {
    let mut stat = std::mem::MaybeUninit::<libc::statfs>::uninit();
    (unsafe { libc::fstatfs(root.as_raw_fd(), stat.as_mut_ptr()) }) == 0
        && unsafe { stat.assume_init() }.f_type == libc::FUSE_SUPER_MAGIC
        && document_portal_path(admitted_path).is_some()
}

fn changed() -> crate::EngineError {
    synchronization::error(SynchronizationErrorKind::LocalRootIdentityChanged)
}

fn saved_identity_matches(saved: &Identity, current: &Identity) -> bool {
    saved == current
        || matches!(
            (saved, current),
            (
                Identity::Native(native),
                Identity::DocumentPortal { transient_inode, .. }
            ) if native.inode == *transient_inode
        )
        || matches!(
            (saved, current),
            (
                Identity::DocumentPortal { document: old_document, subpath: old_subpath, .. },
                Identity::DocumentPortal { document, subpath, .. }
            ) if old_document == document && old_subpath == subpath
        )
}

fn fd_path(directory: &File, name: &str) -> PathBuf {
    PathBuf::from(format!("/proc/self/fd/{}", directory.as_raw_fd())).join(name)
}

fn read(path: &Path) -> EngineResult<Option<Vec<u8>>> {
    let mut file = match OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
    {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(changed()),
    };
    let meta = file.metadata().map_err(|_| changed())?;
    if !meta.is_file()
        || meta.uid() != unsafe { libc::geteuid() }
        || meta.mode() & 0o077 != 0
        || meta.nlink() != 1
    {
        return Err(changed());
    }
    let mut bytes = Vec::new();
    (&mut file)
        .take(4097)
        .read_to_end(&mut bytes)
        .map_err(|_| changed())?;
    if bytes.len() > 4096 {
        return Err(changed());
    }
    Ok(Some(bytes))
}

fn random() -> io::Result<[u8; 32]> {
    let mut token = [0; 32];
    File::open("/dev/urandom")?.read_exact(&mut token)?;
    Ok(token)
}

fn publish(directory: &File, target: &Path, binding: &Binding) -> EngineResult<()> {
    let bytes = serde_json::to_vec(binding).map_err(|_| unavailable())?;
    let random = random().map_err(|_| unavailable())?;
    let name: String = random.iter().map(|byte| format!("{byte:02x}")).collect();
    let temp = fd_path(directory, &format!(".binding-{name}"));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&temp)
        .map_err(|_| unavailable())?;
    let result = (|| -> io::Result<()> {
        file.write_all(&bytes)?;
        file.sync_all()?;
        use std::{ffi::CString, os::unix::ffi::OsStrExt};
        let from = CString::new(temp.as_os_str().as_bytes())?;
        let to = CString::new(target.as_os_str().as_bytes())?;
        if unsafe {
            libc::renameat2(
                libc::AT_FDCWD,
                from.as_ptr(),
                libc::AT_FDCWD,
                to.as_ptr(),
                libc::RENAME_NOREPLACE,
            )
        } != 0
        {
            return Err(io::Error::last_os_error());
        }
        directory.sync_all()
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result.map_err(|_| unavailable())
}

pub(super) fn verify(
    root: &File,
    runtime: &LocalIdentity,
    admitted_path: &Path,
    storage: &Path,
    scope: &SyncRootId,
    has_inventory: bool,
) -> EngineResult<()> {
    if !storage.exists() {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(storage)
            .map_err(|_| unavailable())?;
    }
    let storage = directory_handle(storage)?;
    let saved_path = fd_path(&storage, &format!("scope-{}.json", scope.0));
    let saved: Option<Binding> = read(&saved_path)?
        .map(|bytes| serde_json::from_slice(&bytes).map_err(|_| changed()))
        .transpose()?;
    if saved.is_none() && has_inventory {
        return Err(unavailable());
    }
    let identity = identity(root, runtime, admitted_path)?;
    if saved.as_ref().is_some_and(|binding| {
        binding.scope != scope.0 || !saved_identity_matches(&binding.identity, &identity)
    }) {
        return Err(changed());
    }

    let metadata = fd_path(root, ".drivesync");
    if saved.is_none() {
        match fs::DirBuilder::new().mode(0o700).create(&metadata) {
            Ok(()) => root.sync_all().map_err(|_| unavailable())?,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(_) => return Err(unavailable()),
        }
    }
    let metadata = directory(&metadata).map_err(|_| changed())?;
    let attributes = metadata.metadata().map_err(|_| changed())?;
    if attributes.uid() != unsafe { libc::geteuid() } || attributes.mode() & 0o077 != 0 {
        return Err(changed());
    }
    let marker_path = fd_path(&metadata, &format!("root-{}.json", scope.0));
    let marker: Option<Binding> = read(&marker_path)?
        .map(|bytes| serde_json::from_slice(&bytes).map_err(|_| changed()))
        .transpose()?;
    if let Some(binding) = saved {
        return if marker.as_ref() == Some(&binding) {
            Ok(())
        } else {
            Err(changed())
        };
    }

    let marker = match marker {
        Some(marker) if marker.scope == scope.0 && marker.identity == identity => marker,
        Some(_) => return Err(changed()),
        None => {
            let marker = Binding {
                scope: scope.0.clone(),
                token: random().map_err(|_| unavailable())?,
                identity,
            };
            publish(&metadata, &marker_path, &marker)?;
            marker
        }
    };
    publish(&storage, &saved_path, &marker)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portal_identity_uses_document_id_and_relative_root() {
        assert_eq!(
            document_portal_path(Path::new("/run/flatpak/doc/ab12/folder")),
            Some((b"ab12".to_vec(), vec![b"folder".to_vec()]))
        );
        assert_eq!(
            document_portal_path(Path::new("/run/flatpak/doc/ab12")),
            Some((b"ab12".to_vec(), Vec::new()))
        );
        assert_eq!(document_portal_path(Path::new("/home/user/folder")), None);
    }

    #[test]
    fn prior_native_binding_transitions_only_for_the_same_inode() {
        let native = Identity::Native(LocalIdentity {
            device_id: 1,
            inode: 42,
            mount_id: Some(1),
            birth_ns: Some(123),
        });
        let portal = Identity::DocumentPortal {
            document: b"ab12".to_vec(),
            subpath: Vec::new(),
            transient_inode: 42,
        };
        assert!(saved_identity_matches(&native, &portal));
        let replacement = Identity::DocumentPortal {
            document: b"ab12".to_vec(),
            subpath: Vec::new(),
            transient_inode: 43,
        };
        assert!(!saved_identity_matches(&native, &replacement));
    }

    #[test]
    fn portal_reference_survives_transient_inode_changes_but_not_reference_changes() {
        let portal = Identity::DocumentPortal {
            document: b"persistent-document".to_vec(),
            subpath: vec![b"selected".to_vec(), b"folder".to_vec()],
            transient_inode: 501,
        };
        let remounted = Identity::DocumentPortal {
            document: b"persistent-document".to_vec(),
            subpath: vec![b"selected".to_vec(), b"folder".to_vec()],
            transient_inode: 9001,
        };
        // Reproduces the old exact-equality rejection at binding::verify.
        assert_ne!(portal, remounted);
        assert!(saved_identity_matches(&portal, &remounted));

        let replaced_document = Identity::DocumentPortal {
            document: b"different-document".to_vec(),
            subpath: vec![b"selected".to_vec(), b"folder".to_vec()],
            transient_inode: 9001,
        };
        let replaced_subpath = Identity::DocumentPortal {
            document: b"persistent-document".to_vec(),
            subpath: vec![b"selected".to_vec(), b"other".to_vec()],
            transient_inode: 9001,
        };
        assert!(!saved_identity_matches(&portal, &replaced_document));
        assert!(!saved_identity_matches(&portal, &replaced_subpath));

        let serialized = serde_json::to_value(&portal).unwrap();
        assert!(serialized["DocumentPortal"].get("inode").is_none());
        assert!(serialized["DocumentPortal"]
            .get("transient_inode")
            .is_none());
        let legacy = serde_json::json!({
            "DocumentPortal": {
                "document": [112, 101, 114, 115, 105, 115, 116, 101, 110, 116, 45, 100, 111, 99, 117, 109, 101, 110, 116],
                "subpath": [[115, 101, 108, 101, 99, 116, 101, 100], [102, 111, 108, 100, 101, 114]],
                "inode": 501
            }
        });
        let decoded: Identity = serde_json::from_value(legacy).unwrap();
        assert!(saved_identity_matches(&portal, &decoded));
    }
}
