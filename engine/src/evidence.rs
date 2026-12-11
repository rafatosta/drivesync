//! Pure convergence predicates shared by planning and execution verification.
use crate::{
    inventory::models::{LocalState, RemoteState},
    models::*,
};

/// A managed directory slot can be revalidated after verified Portal admission.
/// This proves logical directory structure, never child content or native inode continuity.
pub(crate) fn portal_directory_slot(
    local: &LocalState,
    previous: &LocalState,
    remote: &RemoteState,
    old_remote: &RemoteState,
) -> bool {
    local.state == FileState::Present
        && previous.state == FileState::Present
        && local.kind == Evidence::Known(FileKind::Directory)
        && previous.kind == local.kind
        && local.path.is_some()
        && local.path == previous.path
        && matches!((&local.name, &previous.name), (Evidence::Known(a), Evidence::Known(b)) if a == b)
        && matches!((&local.parent, &previous.parent), (Evidence::Known(a), Evidence::Known(b)) if a == b)
        && remote.state == FileState::Present
        && crate::conflicts::remote_matches(remote, old_remote)
        && equivalent(local, remote)
}

/// Native references carry the account, root, item and remote IDs in canonical bytes.
/// A transient inode change must not discard this stronger, independently verified binding.
pub(crate) fn portal_reference_slot(
    local: &LocalState,
    previous: &LocalState,
    remote: &RemoteState,
    old_remote: &RemoteState,
    identity: &FileIdentity,
) -> bool {
    previous.state == FileState::Present
        && previous.kind == Evidence::Known(FileKind::Regular)
        && local.path.is_some()
        && local.path == previous.path
        && local.name == previous.name
        && local.parent == previous.parent
        && local.representation == previous.representation
        && local.checksum == previous.checksum
        && local.size == previous.size
        && crate::projections::same_representation(remote, old_remote)
        && crate::projections::equivalent(local, remote)
        && matches!((&local.representation, &remote.mime_type),
            (Evidence::Known(crate::placeholder::LocalRepresentation::NativeReference(actual)), Evidence::Known(mime))
            if crate::providers::google::workspace::reference(identity, mime).as_ref() == Some(actual.as_ref()))
}

/// Rebind an unchanged managed placeholder only within its persisted synchronized slot.
/// Callers require verified Portal admission and a complete, unique scope scan.
pub(crate) fn portal_placeholder_slot(
    local: &LocalState,
    previous: &LocalState,
    remote: &RemoteState,
    old_remote: &RemoteState,
    identity: &FileIdentity,
) -> bool {
    previous.state == FileState::Present
        && local.path.is_some()
        && local.path == previous.path
        && local.name == previous.name
        && local.parent == previous.parent
        && local.representation == previous.representation
        && local.checksum == previous.checksum
        && local.size == previous.size
        && crate::conflicts::remote_matches(remote, old_remote)
        && equivalent(local, remote)
        && matches!(&local.representation,
            Evidence::Known(crate::placeholder::LocalRepresentation::Placeholder(descriptor))
            if descriptor.identity().account_id == identity.account_id
                && descriptor.identity().sync_root_id == identity.sync_root_id
                && Some(&descriptor.identity().item_id) == identity.item_id.as_ref()
                && Some(&descriptor.identity().remote_id) == identity.remote_id.as_ref())
}

pub(crate) fn equivalent(local: &LocalState, remote: &RemoteState) -> bool {
    if local.state == FileState::Absent
        && remote.state == FileState::Absent
        && remote.trashed == Evidence::Known(true)
    {
        let mut present_local = local.clone();
        present_local.state = FileState::Present;
        let mut present_remote = remote.clone();
        present_remote.state = FileState::Present;
        present_remote.trashed = Evidence::Known(false);
        return equivalent(&present_local, &present_remote);
    }
    if crate::projections::workspace(remote) {
        return crate::projections::equivalent(local, remote);
    }
    if matches!(
        local.representation,
        Evidence::Known(crate::placeholder::LocalRepresentation::Placeholder(_))
    ) {
        return crate::placeholder::matches(local, remote)
            && matches!((&local.name, &remote.name), (Evidence::Known(a), Evidence::Known(b)) if a == &format!("{b}.dsync"));
    }
    if local.state != FileState::Present
        || remote.state != FileState::Present
        || remote.trashed != Evidence::Known(false)
        || !matches!(local.identity, Evidence::Known(_))
        || !matches!((&local.name,&remote.name),(Evidence::Known(a),Evidence::Known(b)) if a == b)
        || local.path.as_ref().is_none_or(|path| {
            path.is_absolute()
                || path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .map(|name| Evidence::Known(name.to_owned()))
                    != Some(local.name.clone())
        })
    {
        return false;
    }
    match (&local.kind, &remote.mime_type) {
        (Evidence::Known(FileKind::Directory), Evidence::Known(mime))
            if crate::providers::kind(mime) == crate::providers::RemoteKind::Directory =>
        {
            true
        }
        (Evidence::Known(FileKind::Regular), Evidence::Known(mime))
            if crate::providers::kind(mime) == crate::providers::RemoteKind::Binary =>
        {
            matches!((&local.size,&remote.size),(Evidence::Known(a),Evidence::Known(b)) if a == b)
                && matches!((&local.checksum,&remote.checksum),(Evidence::Known(a),Evidence::Known(b)) if a == b && crate::providers::supported_checksum(a) && !a.value.is_empty())
        }
        _ => false,
    }
}

/// Trash comparison for an already bound incarnation. Directory timestamps describe
/// child-list changes, not file content. Callers must independently establish an empty,
/// protected tree and recheck it before effects; all identity/location fields remain exact.
/// A regular file restored from desktop trash can have a new ctime with the same
/// incarnation, mtime and verified digest. That metadata change is not a content edit.
pub(crate) fn trash_local_matches(current: &LocalState, previous: &LocalState) -> bool {
    let mut comparable = current.clone();
    if current.kind == Evidence::Known(FileKind::Directory) && current.kind == previous.kind {
        comparable.modified_at = previous.modified_at.clone();
        comparable.changed_at = previous.changed_at.clone();
    } else if current.kind == Evidence::Known(FileKind::Regular)
        && current.kind == previous.kind
        && matches!((&current.checksum, &previous.checksum), (Evidence::Known(a), Evidence::Known(b)) if a == b && crate::providers::supported_checksum(a) && !a.value.is_empty())
    {
        comparable.changed_at = previous.changed_at.clone();
    }
    crate::conflicts::local_matches(&comparable, previous)
}

/// Later metadata-only revisions are safe only with the same proven native representation.
pub(crate) fn trash_source_matches(current: &RemoteState, previous: &RemoteState) -> bool {
    if matches!(current.version, Evidence::Known(version) if crate::providers::valid_revision(version))
        && current.state == FileState::Present
        && current.trashed == Evidence::Known(false)
        && crate::conflicts::remote_matches(current, previous)
    {
        return true;
    }
    if crate::evidence::unchanged_binary(current, previous) {
        return true;
    }
    if current.state != FileState::Present
        || previous.state != FileState::Present
        || current.trashed != Evidence::Known(false)
        || !matches!(&current.mime_type, Evidence::Known(mime) if crate::providers::kind(mime) == crate::providers::RemoteKind::Directory)
        || !matches!((&current.version,&previous.version),(Evidence::Known(a),Evidence::Known(b)) if !crate::providers::revision_order(*a,*b).is_lt() && crate::providers::valid_revision(*b))
    {
        return false;
    }
    let mut comparable = current.clone();
    comparable.version = previous.version.clone();
    crate::conflicts::remote_matches(&comparable, previous)
}

/// Current binary content still matches the baseline; later metadata-only versions are allowed.
/// This is evidence for an already bound slot, never permission to associate new items.
pub(crate) fn unchanged_binary(current: &RemoteState, previous: &RemoteState) -> bool {
    current.id.is_some()
        && current.id == previous.id
        && current.state == FileState::Present
        && previous.state == FileState::Present
        && current.trashed == Evidence::Known(false)
        && current.name == previous.name
        && current.parents == previous.parents
        && current.mime_type == previous.mime_type
        && matches!(&current.mime_type,Evidence::Known(mime) if crate::providers::kind(mime) == crate::providers::RemoteKind::Binary)
        && matches!((&current.version,&previous.version),(Evidence::Known(now),Evidence::Known(before)) if !crate::providers::revision_order(*now,*before).is_lt())
        && matches!((&current.size,&previous.size),(Evidence::Known(now),Evidence::Known(before)) if now == before)
        && matches!((&current.checksum,&previous.checksum),(Evidence::Known(now),Evidence::Known(before)) if now == before && crate::providers::supported_checksum(now) && !now.value.is_empty())
}
