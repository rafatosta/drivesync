//! Admission policy. Consent is bounded, session-local and tied to exact current evidence.
use super::*;
use crate::models::Operation;
use sha2::{Digest, Sha256};
use std::sync::Mutex;

#[derive(Default)]
pub(crate) struct Consent(Mutex<BTreeMap<SynchronizationItem, Entry>>);
struct Entry {
    proof: String,
    refusal_proof: String,
    request: DeletionRequest,
    answer: Option<bool>,
}
impl Consent {
    fn proof(file: &File) -> String {
        let value =
            serde_json::to_vec(&(&file.identity, &file.local, &file.remote, &file.baseline))
                .expect("serializable file evidence");
        format!("{:x}", Sha256::digest(value))
    }
    fn refusal_proof(file: &File) -> String {
        let value = serde_json::to_vec(&(&file.identity, &file.local.path, &file.baseline))
            .expect("serializable refusal scope");
        format!("{:x}", Sha256::digest(value))
    }
    /// A refusal also protects the ancestors required to restore the selected item.
    pub(super) fn restores(&self, file: &File) -> Option<crate::models::Id> {
        let path = file.local.path.as_ref()?;
        let item = key(&SynchronizationItem {
            item_id: file.identity.item_id.clone(),
            remote_id: file.identity.remote_id.clone(),
            local_path: file.local.path.clone(),
            display_name: None,
        });
        self.0
            .lock()
            .unwrap()
            .iter()
            .find(|(owner, entry)| {
                entry.answer == Some(false)
                    && ((entry.request.path == *path && **owner == item)
                        || (file.local.kind == Evidence::Known(crate::models::FileKind::Directory)
                            && entry.request.path.starts_with(path))
                        || (entry.request.is_directory && path.starts_with(&entry.request.path)))
            })
            .map(|(_, entry)| crate::models::Id(entry.request.id.clone()))
    }
    pub(super) fn observe(&self, file: &File) {
        let item = key(&SynchronizationItem {
            item_id: file.identity.item_id.clone(),
            remote_id: file.identity.remote_id.clone(),
            local_path: file.local.path.clone(),
            display_name: None,
        });
        let mut entries = self.0.lock().unwrap();
        if entries.get(&item).is_some_and(|entry| {
            entry.proof != Self::proof(file)
                && !(entry.answer == Some(false)
                    && entry.refusal_proof == Self::refusal_proof(file))
        }) {
            entries.remove(&item);
        }
    }
    pub(super) fn permits(&self, file: &File, action: OperationAction) -> bool {
        let mut entries = self.0.lock().unwrap();
        let item = key(&SynchronizationItem {
            item_id: file.identity.item_id.clone(),
            remote_id: file.identity.remote_id.clone(),
            local_path: file.local.path.clone(),
            display_name: None,
        });
        let target = if action == OperationAction::TrashRemote {
            DeletionTarget::Remote
        } else {
            DeletionTarget::Computer
        };
        if entries
            .get(&item)
            .is_some_and(|entry| entry.request.target != target)
        {
            entries.remove(&item);
        }
        if !entries.contains_key(&item) {
            if entries.len() >= 100_000 {
                return false;
            }
            let Ok(id) = execution_id() else {
                return false;
            };
            entries.insert(
                item.clone(),
                Entry {
                    proof: Self::proof(file),
                    refusal_proof: Self::refusal_proof(file),
                    request: DeletionRequest {
                        id: id.0,
                        path: file.local.path.clone().unwrap_or_default(),
                        target,
                        display_name: match &file.remote.name {
                            Evidence::Known(name) => name.clone(),
                            _ => file
                                .local
                                .path
                                .as_ref()
                                .and_then(|path| path.file_name())
                                .map(|name| name.to_string_lossy().into_owned())
                                .unwrap_or_default(),
                        },
                        is_directory: file.local.kind
                            == Evidence::Known(crate::models::FileKind::Directory),
                    },
                    answer: None,
                },
            );
        }
        entries[&item].answer == Some(true)
    }
    pub(super) fn declined(&self, file: &File) -> bool {
        let item = key(&SynchronizationItem {
            item_id: file.identity.item_id.clone(),
            remote_id: file.identity.remote_id.clone(),
            local_path: file.local.path.clone(),
            display_name: None,
        });
        self.0
            .lock()
            .unwrap()
            .get(&item)
            .is_some_and(|entry| entry.answer == Some(false))
    }
    pub(crate) fn pending(&self) -> Vec<DeletionRequest> {
        self.0
            .lock()
            .unwrap()
            .values()
            .filter(|entry| entry.answer.is_none())
            .map(|entry| entry.request.clone())
            .collect()
    }
    pub(crate) fn answer(&self, ids: &[String], allow: bool) -> bool {
        let mut entries = self.0.lock().unwrap();
        let requested: BTreeSet<_> = ids.iter().collect();
        if requested.is_empty()
            || requested.len() != ids.len()
            || requested.len() > 10_000
            || entries
                .values()
                .filter(|entry| entry.answer.is_none() && requested.contains(&entry.request.id))
                .count()
                != requested.len()
        {
            return false;
        }
        for entry in entries.values_mut() {
            if requested.contains(&entry.request.id) {
                entry.answer = Some(allow);
            }
        }
        true
    }
}

/// A reviewed undo is an explicit recovery command, independent of automatic sync direction.
pub(super) fn allowed_operation(policy: SynchronizationPreferences, operation: &Operation) -> bool {
    if operation.deletion_refusal.is_some() {
        return matches!(
            operation.action,
            OperationAction::RestoreRemote
                | OperationAction::Download
                | OperationAction::CreateLocalDirectory
                | OperationAction::CreateLocalShortcut
                | OperationAction::CreatePlaceholder
                | OperationAction::ConfirmBaseline
        );
    }
    operation.action != OperationAction::RestoreRemote && allowed(policy, operation.action)
}

pub(super) fn allowed(policy: SynchronizationPreferences, action: OperationAction) -> bool {
    use OperationAction::*;
    let direction = match action {
        Upload
        | UpdateRemoteContent
        | RenameRemote
        | MoveRemote
        | TrashRemote
        | RestoreRemote
        | CreateRemoteDirectory => SynchronizationDirection::UploadOnly,
        Download
        | UpdateLocalContent
        | RenameLocal
        | MoveLocal
        | RemoveLocal
        | CreateLocalDirectory
        | CreateLocalShortcut
        | CreatePlaceholder
        | Materialize
        | MigrateNativeReference => SynchronizationDirection::DownloadOnly,
        RegisterIdentity | Adopt | ConfirmBaseline => return true,
    };
    (policy.direction == SynchronizationDirection::Bidirectional || policy.direction == direction)
        && (policy.propagate_deletions || !matches!(action, TrashRemote | RemoveLocal))
}

/// A disabled deletion policy deliberately preserves an otherwise unchanged replica.
pub(super) fn preserves_deletion(file: &File) -> bool {
    if file.baseline.state != crate::inventory::models::BaselineState::Synced
        || file.observations.local_coverage != ObservationCoverage::Complete
        || file.observations.remote_coverage != ObservationCoverage::Complete
    {
        return false;
    }
    let (Some(local), Some(remote)) = (&file.baseline.local, &file.baseline.remote) else {
        return false;
    };
    (file.local.state == crate::models::FileState::Absent
        && crate::evidence::trash_source_matches(&file.remote, remote))
        || (file.remote.state == crate::models::FileState::Absent
            && file.remote.trashed == Evidence::Known(true)
            && crate::evidence::trash_local_matches(&file.local, local))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn consent_expires_when_evidence_changes_and_never_covers_an_unlisted_item() {
        let consent = Consent::default();
        let mut file = analyzer::tests::fixture();
        consent.observe(&file);
        assert!(!consent.permits(&file, OperationAction::RemoveLocal));
        let id = consent.pending()[0].id.clone();
        assert!(!consent.answer(&[id.clone(), "unknown".into()], true));
        assert!(!consent.permits(&file, OperationAction::RemoveLocal));
        assert!(consent.answer(std::slice::from_ref(&id), true));
        assert!(consent.permits(&file, OperationAction::RemoveLocal));
        file.remote.version = Evidence::Known(999);
        consent.observe(&file);
        assert!(!consent.answer(&[id], true));
        assert!(!consent.permits(&file, OperationAction::RemoveLocal));
    }
    #[test]
    fn consent_cannot_be_reused_for_the_opposite_destination() {
        let consent = Consent::default();
        let file = analyzer::tests::fixture();
        assert!(!consent.permits(&file, OperationAction::RemoveLocal));
        let id = consent.pending()[0].id.clone();
        assert!(consent.answer(std::slice::from_ref(&id), true));
        assert!(consent.permits(&file, OperationAction::RemoveLocal));
        assert!(!consent.permits(&file, OperationAction::TrashRemote));
        assert_ne!(consent.pending()[0].id, id);
        assert!(!consent.answer(&[id], true));
    }
    #[test]
    fn keeping_each_destination_does_not_request_consent_again_on_unchanged_rounds() {
        for action in [OperationAction::RemoveLocal, OperationAction::TrashRemote] {
            let consent = Consent::default();
            let file = analyzer::tests::fixture();
            assert!(!consent.permits(&file, action));
            let id = consent.pending()[0].id.clone();
            assert!(consent.answer(&[id], false));
            for _ in 0..5 {
                consent.observe(&file);
                assert!(!consent.permits(&file, action));
                assert!(consent.declined(&file));
                assert!(consent.pending().is_empty());
            }
        }
    }
    #[test]
    fn direction_and_deletion_switch_both_restrict_effects() {
        let policy = SynchronizationPreferences {
            direction: SynchronizationDirection::DownloadOnly,
            ..Default::default()
        };
        assert!(allowed(policy, OperationAction::Download));
        assert!(allowed(policy, OperationAction::RemoveLocal));
        assert!(!allowed(policy, OperationAction::Upload));
        assert!(!allowed(policy, OperationAction::TrashRemote));
        assert!(!allowed(
            SynchronizationPreferences {
                propagate_deletions: false,
                ..policy
            },
            OperationAction::RemoveLocal
        ));
        let policy = SynchronizationPreferences {
            direction: SynchronizationDirection::UploadOnly,
            ..Default::default()
        };
        assert!(allowed(policy, OperationAction::Upload));
        assert!(!allowed(policy, OperationAction::Download));
        assert!(!allowed(policy, OperationAction::Materialize));
    }
}
