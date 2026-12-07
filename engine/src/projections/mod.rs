//! Pure Linux projection policy. Workspace links are derived artifacts, never binary replicas.
use crate::providers::google::workspace;
use crate::providers::{kind, RemoteKind};
use crate::{
    inventory::models::{LocalState, RemoteState},
    models::*,
};

pub(crate) const PRIVATE_TRASH_PREFIX: &str = ".drivesync-trash-";

/// Return the first available deterministic sibling name for a remote name collision.
///
/// Recognized compound extensions are kept intact. A name that already ends in a numeric
/// collision suffix reuses its original stem so repeated rounds do not chain suffixes.
pub(crate) fn collision_name(
    name: &str,
    occupied: &std::collections::BTreeSet<String>,
) -> Option<String> {
    if !valid_name(name) {
        return None;
    }
    let (stem, extension) = split_collision_extension(name);
    let stem = strip_collision_suffix(stem);
    for number in 1u64.. {
        let candidate = format!("{stem} ({number}){extension}");
        if !valid_name(&candidate) {
            return None;
        }
        if !occupied.contains(&candidate) {
            return Some(candidate);
        }
    }
    None
}

fn split_collision_extension(name: &str) -> (&str, &str) {
    const COMPOUND: &[&str] = &[".tar.gz", ".tar.bz2", ".tar.xz", ".tar.zst", ".user.js"];
    if let Some(extension) = COMPOUND
        .iter()
        .find(|extension| name.len() > extension.len() && name.ends_with(**extension))
    {
        return name.split_at(name.len() - extension.len());
    }
    match name.rfind('.') {
        Some(0) | None => (name, ""),
        Some(index) => name.split_at(index),
    }
}

fn strip_collision_suffix(stem: &str) -> &str {
    let Some(open) = stem.rfind(" (") else {
        return stem;
    };
    let suffix = &stem[open + 2..];
    if !suffix.is_empty()
        && suffix.ends_with(')')
        && suffix[..suffix.len() - 1]
            .bytes()
            .all(|byte| byte.is_ascii_digit())
    {
        &stem[..open]
    } else {
        stem
    }
}

pub(crate) fn private_trash_name(name: &std::ffi::OsStr) -> bool {
    name.to_str()
        .and_then(|name| name.strip_prefix(PRIVATE_TRASH_PREFIX))
        .is_some_and(|key| key.len() == 32 && key.bytes().all(|byte| byte.is_ascii_hexdigit()))
}

pub(crate) fn libreoffice_lock_name(name: &std::ffi::OsStr) -> bool {
    use std::os::unix::ffi::OsStrExt;

    let bytes = name.as_bytes();
    bytes.len() > b".~lock.#".len() && bytes.starts_with(b".~lock.") && bytes.ends_with(b"#")
}

pub(crate) fn libreoffice_lock_path(path: &std::path::Path) -> bool {
    path.components()
        .any(|part| libreoffice_lock_name(part.as_os_str()))
}

pub(crate) fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && name != ".drivesync"
        && !private_trash_name(name.as_ref())
        && !libreoffice_lock_name(name.as_ref())
        && !name.starts_with(".drivesync-transfer-")
        && !name.contains('/')
        && !name.chars().any(char::is_control)
        && name.len() <= 255
}
pub(crate) fn local_name(name: &str, mime: &str) -> Option<String> {
    if !valid_name(name) {
        return None;
    }
    let name = if kind(mime) == RemoteKind::Workspace {
        workspace::link_name(name, mime)?
    } else {
        name.to_owned()
    };
    valid_name(&name).then_some(name)
}
pub(crate) fn workspace(remote: &RemoteState) -> bool {
    matches!(&remote.mime_type,Evidence::Known(mime) if kind(mime)==RemoteKind::Workspace)
}
/// Checks derived bytes and projected name; remote document hashes are not local link hashes.
pub(crate) fn equivalent(local: &LocalState, remote: &RemoteState) -> bool {
    let (Some(id), Evidence::Known(name), Evidence::Known(mime)) =
        (&remote.id, &remote.name, &remote.mime_type)
    else {
        return false;
    };
    workspace(remote)
        && remote.state == FileState::Present
        && remote.trashed == Evidence::Known(false)
        && matches!(local.identity, Evidence::Known(_))
        && local_name(name, mime).map(Evidence::Known) == Some(local.name.clone())
        && local.path.as_ref().is_some_and(|p| {
            !p.is_absolute()
                && p.file_name()
                    .and_then(|s| s.to_str())
                    .map(|s| Evidence::Known(s.to_owned()))
                    == Some(local.name.clone())
        })
        && content_matches(local, id)
        && matches!((&local.representation, &remote.mime_type),
            (Evidence::Known(crate::placeholder::LocalRepresentation::NativeReference(d)), Evidence::Known(m))
            if d.source() == &crate::placeholder::ContentSource::OpenRemote { mime_type: m.clone() })
}

pub(crate) fn content_matches(local: &LocalState, id: &RemoteId) -> bool {
    local.state == FileState::Present
        && local.kind == Evidence::Known(FileKind::Regular)
        && match &local.representation {
            Evidence::Known(crate::placeholder::LocalRepresentation::NativeReference(
                descriptor,
            )) => {
                &descriptor.identity().remote_id == id
                    && matches!(
                        descriptor.source(),
                        crate::placeholder::ContentSource::OpenRemote { .. }
                    )
                    && descriptor.encode().ok().is_some_and(|bytes| {
                        let mut digest =
                            crate::providers::google::semantics::ContentDigest::start();
                        digest.update(&bytes);
                        local.size == Evidence::Known(bytes.len() as u64)
                            && local.checksum == Evidence::Known(digest.finish())
                    })
            }
            _ => false,
        }
}

/// Legacy migration requires a bound baseline, exact inode and canonical provider bytes.
/// A filename or redirect alone never identifies managed HTML.
pub(crate) fn managed_legacy(file: &crate::detectors::File) -> bool {
    let Some(old) = &file.baseline.local else {
        return false;
    };
    let Some(remote) = &file.baseline.remote else {
        return false;
    };
    let Some(id) = &file.identity.remote_id else {
        return false;
    };
    file.baseline.state == crate::inventory::models::BaselineState::Synced
        && file.baseline.projection
            == Some(crate::inventory::models::ProjectionKind::GoogleWorkspaceShortcut)
        && file.local.state == FileState::Present
        && file.local.identity == old.identity
        && matches!(&old.identity, Evidence::Known(identity) if identity.birth_ns.is_some())
        && file.local.path == old.path
        && file.local.name == old.name
        && file.local.checksum == old.checksum
        && file.local.size == old.size
        && file.local.representation
            == Evidence::Known(crate::placeholder::LocalRepresentation::Content)
        && remote.id.as_ref() == Some(id)
        && workspace::matches_link(id, &file.local.size, &file.local.checksum)
        && matches!((&old.name, &remote.name), (Evidence::Known(local), Evidence::Known(remote)) if local == &format!("{remote}.html"))
}

/// Document revisions do not change link bytes; names, scope and supported representation still must match.
pub(crate) fn same_representation(current: &RemoteState, previous: &RemoteState) -> bool {
    workspace(current)
        && workspace(previous)
        && current.state == FileState::Present
        && current.trashed == Evidence::Known(false)
        && current.id.is_some()
        && current.id == previous.id
        && current.name == previous.name
        && current.parents == previous.parents
        && matches!((&current.version,&previous.version),(Evidence::Known(a),Evidence::Known(b)) if !crate::providers::revision_order(*a,*b).is_lt() && crate::providers::valid_revision(*b))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_names_preserve_logical_extensions_and_strip_one_suffix() {
        for (kind, extension) in [
            ("document", "dsgdoc"),
            ("spreadsheet", "dsgsheet"),
            ("presentation", "dsgslides"),
            ("drawing", "dsgdraw"),
            ("form", "dsgform"),
        ] {
            let mime = format!("application/vnd.google-apps.{kind}");
            let expected = format!("Report.txt.{extension}");
            assert_eq!(local_name("Report.txt", &mime), Some(expected.clone()));
            assert_eq!(
                workspace::logical_name(&expected, &mime),
                Some("Report.txt")
            );
            let renamed = format!("Report.{extension}");
            assert_eq!(workspace::logical_name(&renamed, &mime), Some("Report"));
            assert!(workspace::logical_name("Report", &mime).is_none());
            assert!(local_name(&"a".repeat(255), &mime).is_none());
        }
        for mime in ["text/html", "application/octet-stream"] {
            assert_eq!(local_name("real.html", mime).as_deref(), Some("real.html"));
        }
    }

    #[test]
    fn collision_names_keep_extensions_and_skip_occupied_suffixes() {
        let occupied = [
            "document.pdf".to_owned(),
            "document (1).pdf".to_owned(),
            "document (3).pdf".to_owned(),
        ]
        .into_iter()
        .collect();
        assert_eq!(
            collision_name("document.pdf", &occupied).as_deref(),
            Some("document (2).pdf")
        );
        assert_eq!(
            collision_name("backup.tar.gz", &Default::default()).as_deref(),
            Some("backup (1).tar.gz")
        );
        assert_eq!(
            collision_name(
                "document (1).pdf",
                &["document (1).pdf".to_owned()].into_iter().collect()
            )
            .as_deref(),
            Some("document (2).pdf")
        );
        assert_eq!(
            collision_name(".gitignore", &Default::default()).as_deref(),
            Some(".gitignore (1)")
        );
        assert_eq!(
            collision_name("report", &Default::default()).as_deref(),
            Some("report (1)")
        );
    }
}
