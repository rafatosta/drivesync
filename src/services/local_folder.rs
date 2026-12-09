//! Resolve document-portal paths without treating a grant as native watch support.
use adw::gtk::{gio, glib};
use gio::prelude::*;
use std::{
    os::unix::ffi::OsStringExt,
    path::{Path, PathBuf},
};
const HOST_PATH: &str = "xattr::document-portal.host-path";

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
    let path = file.path().ok_or_else(|| {
        glib::Error::new(
            gio::IOErrorEnum::InvalidArgument,
            "A local file is required",
        )
    })?;
    if let Some(portal_path) = flatpak_document_path(&path, &glib::user_runtime_dir()) {
        return Ok(portal_path);
    }
    if std::fs::metadata(&path).is_ok() {
        return Ok(path);
    }
    let mut roots = vec![
        glib::user_runtime_dir().join("doc"),
        PathBuf::from("/run/flatpak/doc"),
    ];
    roots.dedup();
    for root in roots {
        let Ok(entries) = std::fs::read_dir(root) else {
            continue;
        };
        for entry in entries.flatten() {
            let candidate = entry.path();
            let portal_file = gio::File::for_path(&candidate);
            let host = portal_file
                .query_info(
                    HOST_PATH,
                    gio::FileQueryInfoFlags::NOFOLLOW_SYMLINKS,
                    None::<&gio::Cancellable>,
                )
                .ok()
                .and_then(|info| {
                    info.attribute_string(HOST_PATH)
                        .and_then(|s| decode_path(&s))
                });
            if let Some(host) = host {
                if let Ok(relative) = path.strip_prefix(host) {
                    let resolved = candidate.join(relative);
                    if std::fs::metadata(&resolved).is_ok() {
                        return Ok(flatpak_document_path(&resolved, &glib::user_runtime_dir())
                            .unwrap_or(resolved));
                    }
                }
            }
        }
    }
    Err(glib::Error::new(
        gio::IOErrorEnum::PermissionDenied,
        "The selected folder is not available through the document portal",
    ))
}

/// Resolves a saved URI without converting a portal path back to a host path.
pub(crate) async fn operational_uri(uri: &str) -> Result<String, glib::Error> {
    let file = gio::File::for_uri(uri);
    Ok(gio::File::for_path(operational_path(&file).await?)
        .uri()
        .to_string())
}

/// Resolves an activated item to the same sandbox-visible path used by the Engine.
pub(crate) async fn activation_path(file: &gio::File) -> Result<PathBuf, glib::Error> {
    operational_path(file).await
}

#[cfg(test)]
mod tests {
    use super::*;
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
