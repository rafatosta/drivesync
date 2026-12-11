//! Resolve document-portal paths without treating a grant as native watch support.
use adw::gtk::{gio, glib};
use gio::prelude::*;
use std::{
    os::unix::ffi::OsStringExt,
    path::{Path, PathBuf},
};
const HOST_PATH: &str = "xattr::document-portal.host-path";

struct PortalTiming(&'static str, Option<std::time::Instant>);

impl PortalTiming {
    fn begin(phase: &'static str) -> Self {
        Self(
            phase,
            std::env::var_os("DRIVESYNC_MEASURE_SYNC")
                .is_some_and(|value| value == "1")
                .then(std::time::Instant::now),
        )
    }
}

impl Drop for PortalTiming {
    fn drop(&mut self) {
        if let Some(start) = self.1 {
            eprintln!(
                "drivesync-portal {} {} main_context_owner={}",
                self.0,
                start.elapsed().as_nanos(),
                glib::MainContext::default().is_owner()
            );
        }
    }
}

fn is_portal(path: &Path) -> bool {
    path.starts_with(glib::user_runtime_dir().join("doc")) || path.starts_with("/run/flatpak/doc")
}

/// Rewrites only Flatpak's known runtime symlink to the sandbox's direct portal mount.
fn flatpak_document_path(path: &Path, runtime: &Path) -> Option<PathBuf> {
    let mount = Path::new("/run/flatpak/doc");
    if path.starts_with(mount) {
        return Some(path.to_path_buf());
    }
    path.strip_prefix(runtime.join("doc"))
        .ok()
        .map(|relative| mount.join(relative))
}

/// Distinguishes session startup, revocation, and a missing path under a live grant.
/// An empty portal mount is treated as not-yet-ready because autostart may race the
/// first portal enumeration after login.
fn validate_portal_target(path: &Path) -> Result<(), glib::Error> {
    validate_portal_target_at(path, Path::new("/run/flatpak/doc"))
}

fn validate_portal_target_at(path: &Path, mount: &Path) -> Result<(), glib::Error> {
    match std::fs::metadata(path) {
        Ok(_) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => {
            Err(glib::Error::new(
                gio::IOErrorEnum::PermissionDenied,
                "The Document Portal authorization was denied or revoked",
            ))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            let document_id = path
                .strip_prefix(mount)
                .ok()
                .and_then(|p| p.components().next());
            let Ok(entries) = std::fs::read_dir(mount) else {
                return Err(glib::Error::new(
                    gio::IOErrorEnum::Failed,
                    "The Document Portal mount is temporarily unavailable",
                ));
            };
            let visible: Vec<_> = entries.flatten().collect();
            if visible.is_empty() {
                return Err(glib::Error::new(
                    gio::IOErrorEnum::Failed,
                    "The Document Portal is still initializing for this session",
                ));
            }
            let granted = document_id.is_some_and(|id| {
                visible
                    .iter()
                    .any(|entry| entry.file_name() == id.as_os_str())
            });
            if !granted {
                return Err(glib::Error::new(
                    gio::IOErrorEnum::PermissionDenied,
                    "The saved Document Portal authorization is no longer available",
                ));
            }
            Err(glib::Error::new(
                gio::IOErrorEnum::NotFound,
                "The selected directory no longer exists inside its Document Portal grant",
            ))
        }
        Err(_) => Err(glib::Error::new(
            gio::IOErrorEnum::Failed,
            "The Document Portal directory could not be checked",
        )),
    }
}
// GIO exposes xattr byte values using \xNN escaping, including literal backslashes.
fn decode_path(value: &str) -> Option<PathBuf> {
    let mut bytes = Vec::new();
    let mut input = value.as_bytes();
    while !input.is_empty() {
        if input.starts_with(b"\\x") {
            let pair = std::str::from_utf8(input.get(2..4)?).ok()?;
            bytes.push(u8::from_str_radix(pair, 16).ok()?);
            input = &input[4..];
        } else {
            bytes.push(input[0]);
            input = &input[1..];
        }
    }
    if bytes.contains(&0) {
        return None;
    }
    let path = PathBuf::from(std::ffi::OsString::from_vec(bytes));
    (path.is_absolute()
        && !path
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir)))
    .then_some(path)
}
/// Resolves the host namespace independently of presentation text and Engine access.
/// Portal metadata is authoritative; unavailable metadata must never expose a mount path.
pub(crate) fn native_path(uri: &str) -> Option<PathBuf> {
    let _timing = PortalTiming::begin("native_path");
    let path = gio::File::for_uri(uri).path()?;
    resolve_native_path(&path, |ancestor| {
        gio::File::for_path(ancestor)
            .query_info(
                HOST_PATH,
                gio::FileQueryInfoFlags::NOFOLLOW_SYMLINKS,
                None::<&gio::Cancellable>,
            )
            .ok()
            .and_then(|info| info.attribute_string(HOST_PATH))
            .and_then(|value| decode_path(&value))
    })
}

fn resolve_native_path(
    path: &Path,
    mut host_path: impl FnMut(&Path) -> Option<PathBuf>,
) -> Option<PathBuf> {
    if !is_portal(path) {
        return validated_native_path(path);
    }
    for ancestor in path.ancestors() {
        if !is_portal(ancestor) {
            break;
        }
        let host = host_path(ancestor);
        if let Some(host) = host {
            return validated_native_path(&host.join(path.strip_prefix(ancestor).ok()?));
        }
    }
    None
}

fn granted_portal_path(
    path: &Path,
    roots: &[PathBuf],
    mut host_path: impl FnMut(&Path) -> Option<PathBuf>,
    mut visible: impl FnMut(&Path) -> bool,
) -> Option<PathBuf> {
    for root in roots {
        let Ok(entries) = std::fs::read_dir(root) else {
            continue;
        };
        for entry in entries.flatten() {
            let candidate = entry.path();
            if let Some(host) = host_path(&candidate) {
                if let Ok(relative) = path.strip_prefix(host) {
                    let resolved = candidate.join(relative);
                    if visible(&resolved) {
                        return Some(resolved);
                    }
                }
            }
        }
    }
    None
}

pub(crate) fn validated_native_path(path: &Path) -> Option<PathBuf> {
    let value = path.to_str()?;
    (path.is_absolute()
        && !value.contains('\0')
        && !value.split('/').any(|part| matches!(part, "." | ".."))
        && !is_portal(path)
        && !path.components().any(|part| {
            matches!(
                part,
                std::path::Component::ParentDir | std::path::Component::CurDir
            )
        }))
    .then(|| path.components().collect())
}

/// Presentation only; this does not grant access or select a watcher root.
pub(crate) fn display(uri: &str) -> String {
    let _timing = PortalTiming::begin("display");
    let file = gio::File::for_uri(uri);
    let Some(path) = file.path() else {
        return uri.into();
    };
    if is_portal(&path) {
        if let Ok(info) = file.query_info(
            HOST_PATH,
            gio::FileQueryInfoFlags::NOFOLLOW_SYMLINKS,
            None::<&gio::Cancellable>,
        ) {
            if let Some(host) = info
                .attribute_string(HOST_PATH)
                .and_then(|s| decode_path(&s))
            {
                return host.display().to_string();
            }
        }
        return file
            .basename()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "Selected folder".into());
    }
    path.display().to_string()
}

/// Resolves a selected or saved location to the path visible to the sandbox.
/// Native host paths are matched only against document-portal entries explicitly
/// granted to this application; the returned path is the portal mount path.
pub(crate) async fn operational_path(file: &gio::File) -> Result<PathBuf, glib::Error> {
    let _timing = PortalTiming::begin("operational_path");
    let path = file.path().ok_or_else(|| {
        glib::Error::new(
            gio::IOErrorEnum::InvalidArgument,
            "A local file is required",
        )
    })?;
    if let Some(portal_path) = flatpak_document_path(&path, &glib::user_runtime_dir()) {
        validate_portal_target(&portal_path)?;
        return Ok(portal_path);
    }
    let direct_error = std::fs::metadata(&path).err();
    let mut roots = vec![
        glib::user_runtime_dir().join("doc"),
        PathBuf::from("/run/flatpak/doc"),
    ];
    roots.dedup();
    let mut portal_enumeration_ready = false;
    let mut portal_has_documents = false;
    if let Some(resolved) = granted_portal_path(
        &path,
        &roots,
        |candidate| {
            gio::File::for_path(candidate)
                .query_info(
                    HOST_PATH,
                    gio::FileQueryInfoFlags::NOFOLLOW_SYMLINKS,
                    None::<&gio::Cancellable>,
                )
                .ok()
                .and_then(|info| info.attribute_string(HOST_PATH))
                .and_then(|value| decode_path(&value))
        },
        |candidate| std::fs::metadata(candidate).is_ok(),
    ) {
        return Ok(flatpak_document_path(&resolved, &glib::user_runtime_dir()).unwrap_or(resolved));
    }
    for root in &roots {
        if let Ok(entries) = std::fs::read_dir(root) {
            portal_enumeration_ready = true;
            portal_has_documents |= entries.flatten().next().is_some();
        }
    }
    // Prefer an existing portal grant for native saved paths. In production
    // Flatpak this keeps the operational reference authorized by the portal,
    // even when extra filesystem permissions happen to expose the host path.
    if std::fs::metadata(&path).is_ok() {
        return Ok(path);
    }
    if !portal_enumeration_ready || !portal_has_documents {
        Err(glib::Error::new(
            gio::IOErrorEnum::Failed,
            "The Document Portal is temporarily unavailable or still initializing",
        ))
    } else if direct_error.is_some_and(|error| error.kind() == std::io::ErrorKind::NotFound) {
        Err(glib::Error::new(
            gio::IOErrorEnum::NotFound,
            "The selected directory no longer exists",
        ))
    } else {
        Err(glib::Error::new(
            gio::IOErrorEnum::PermissionDenied,
            "The selected folder is not available through the Document Portal",
        ))
    }
}

/// Resolves a saved URI without converting a portal path back to a host path.
pub(crate) async fn operational_uri(uri: &str) -> Result<String, glib::Error> {
    let file = gio::File::for_uri(uri);
    Ok(gio::File::for_path(operational_path(&file).await?)
        .uri()
        .to_string())
}

/// Resolves an activated item to the same sandbox-visible path used by the Engine.
pub(crate) async fn activation_path(
    file: &gio::File,
    configured_roots: &[String],
) -> Result<PathBuf, glib::Error> {
    let native = native_path(file.uri().as_str());
    if let Some(native) = native {
        for uri in configured_roots {
            let Some(host_root) = native_path(uri) else {
                continue;
            };
            let Some(root) = gio::File::for_uri(uri).path() else {
                continue;
            };
            if let Some(path) = activation_in_root(&native, &host_root, &root) {
                return Ok(path);
            }
        }
    }
    operational_path(file).await
}

// A per-file desktop grant selects the item, never a new synchronization scope.
// Engine association and descriptor verification still authorize the requested action.
fn activation_in_root(native: &Path, host_root: &Path, root: &Path) -> Option<PathBuf> {
    let native = validated_native_path(native)?;
    let host_root = validated_native_path(host_root)?;
    let relative = native.strip_prefix(host_root).ok()?;
    Some(root.join(relative))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires isolated directory and file grants in the production Flatpak"]
    fn installed_portal_file_activation_uses_directory_grant() {
        let root = std::env::var("DRIVESYNC_ACTIVATION_ROOT").unwrap();
        assert!(root.starts_with("/run/flatpak/doc/"));
        let paths = std::env::var("DRIVESYNC_ACTIVATION_FILES").unwrap();
        let context = glib::MainContext::new();
        context
            .with_thread_default(|| {
                context.block_on(async {
                    for path in paths.split(':') {
                        assert!(path.starts_with("/run/flatpak/doc/"));
                        assert!(!Path::new(path).starts_with(&root));
                        let file = gio::File::for_path(path);
                        let resolved =
                            activation_path(&file, &[gio::File::for_path(&root).uri().to_string()])
                                .await
                                .unwrap();
                        assert_eq!(resolved, Path::new(&root).join(file.basename().unwrap()));
                        assert_eq!(
                            std::fs::read(path).unwrap(),
                            std::fs::read(resolved).unwrap()
                        );
                    }
                });
            })
            .unwrap();
    }

    #[test]
    fn desktop_file_grants_resolve_inside_the_configured_scope() {
        let root = Path::new("/run/flatpak/doc/account-grant/Drive");
        let host = Path::new("/home/user/Drive");
        for name in ["Fotos/photo.png.dsync", "Docs/document.gdoc"] {
            assert_eq!(
                activation_in_root(&host.join(name), host, root),
                Some(root.join(name))
            );
        }
        for path in [
            "/home/user/Drive-other/file.dsync",
            "/home/user/Drive/../other/file.dsync",
        ] {
            assert!(activation_in_root(Path::new(path), host, root).is_none());
        }
    }

    #[test]
    fn portal_roots_resolve_from_authoritative_ancestor_metadata() {
        for mount in [
            glib::user_runtime_dir().join("doc"),
            PathBuf::from("/run/flatpak/doc"),
        ] {
            let granted = mount.join("grant/Folder");
            let selected = granted.join("nested folder");
            let native = resolve_native_path(&selected, |path| {
                (path == granted).then(|| PathBuf::from("/home/user/Drive"))
            });
            assert_eq!(
                native,
                Some(PathBuf::from("/home/user/Drive/nested folder"))
            );
            assert!(resolve_native_path(&selected, |_| None).is_none());
            for invalid in [
                "relative",
                "/tmp/../other",
                "/run/flatpak/doc/other",
                "/tmp/./other",
            ] {
                assert!(resolve_native_path(&selected, |_| Some(PathBuf::from(invalid))).is_none());
            }
        }
    }

    #[test]
    fn native_publication_never_uses_presentation_or_portal_paths() {
        assert_eq!(
            validated_native_path(Path::new("/home/user/Drive/")),
            Some(PathBuf::from("/home/user/Drive"))
        );
        let portal = Path::new("/run/flatpak/doc/grant/Drive");
        let root = resolve_native_path(portal, |path| {
            (path == portal).then(|| PathBuf::from("/home/user/Drive"))
        })
        .unwrap();
        assert_eq!(root.to_str(), Some("/home/user/Drive"));

        assert_eq!(
            native_path("file:///home/user/Drive%20folder"),
            Some(PathBuf::from("/home/user/Drive folder"))
        );
        for invalid in [
            "relative",
            "/tmp/../other",
            "/tmp/./other",
            "/run/flatpak/doc/grant/Drive",
        ] {
            assert!(validated_native_path(Path::new(invalid)).is_none());
        }
    }

    #[test]
    fn runtime_document_symlink_uses_the_direct_flatpak_mount_path() {
        let runtime = Path::new("/run/user/1001");
        assert_eq!(
            flatpak_document_path(Path::new("/run/user/1001/doc/ab12/folder"), runtime),
            Some(PathBuf::from("/run/flatpak/doc/ab12/folder"))
        );
        assert_eq!(
            flatpak_document_path(Path::new("/run/flatpak/doc/ab12/folder"), runtime),
            Some(PathBuf::from("/run/flatpak/doc/ab12/folder"))
        );
        assert_eq!(
            flatpak_document_path(Path::new("/home/user/folder"), runtime),
            None
        );
    }

    #[test]
    fn existing_portal_grant_precedes_direct_native_access_for_legacy_uri() {
        let base = std::env::temp_dir().join(format!(
            "drivesync-portal-resolution-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let root = base.join("doc");
        let document = root.join("persistent-document");
        std::fs::create_dir_all(&document).unwrap();
        let legacy_native = Path::new("/home/user/Drive/child");
        let resolved = granted_portal_path(
            legacy_native,
            &[root],
            |candidate| (candidate == document).then(|| PathBuf::from("/home/user/Drive")),
            |candidate| candidate == document.join("child"),
        );
        assert_eq!(resolved, Some(document.join("child")));
        assert!(granted_portal_path(legacy_native, &[], |_| None, |_| true).is_none());
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn portal_resolution_distinguishes_startup_revocation_and_missing_subpath() {
        let base = std::env::temp_dir().join(format!(
            "drivesync-portal-state-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let empty_mount = base.join("empty");
        std::fs::create_dir_all(&empty_mount).unwrap();
        let absent = empty_mount.join("document/folder");
        assert!(validate_portal_target_at(&absent, &empty_mount)
            .unwrap_err()
            .matches(gio::IOErrorEnum::Failed));

        let active_mount = base.join("active");
        std::fs::create_dir_all(active_mount.join("another-document")).unwrap();
        let revoked = active_mount.join("revoked-document/folder");
        assert!(validate_portal_target_at(&revoked, &active_mount)
            .unwrap_err()
            .matches(gio::IOErrorEnum::PermissionDenied));

        let granted = active_mount.join("persistent-document");
        std::fs::create_dir_all(&granted).unwrap();
        let missing = granted.join("deleted-subfolder");
        assert!(validate_portal_target_at(&missing, &active_mount)
            .unwrap_err()
            .matches(gio::IOErrorEnum::NotFound));
        std::fs::remove_dir_all(base).unwrap();
    }
    #[test]
    fn host_path_decoding_preserves_bytes_and_rejects_invalid_paths() {
        use std::os::unix::ffi::OsStrExt;
        assert_eq!(
            decode_path("/tmp/with spaces/\\xff\\x5cname")
                .unwrap()
                .as_os_str()
                .as_bytes(),
            b"/tmp/with spaces/\xff\\name"
        );
        for path in [
            "relative",
            "/tmp/../other",
            "/tmp/\\x00",
            "/tmp/\\x",
            "/tmp/\\xzz",
        ] {
            assert!(decode_path(path).is_none());
        }
    }
    #[test]
    fn direct_folder_keeps_its_display_name() {
        let uri = "file:///tmp/normal%20folder";
        assert_eq!(display(uri), "/tmp/normal folder");
    }
}
