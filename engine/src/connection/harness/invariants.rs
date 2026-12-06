//! Reusable invariants over the real local tree, the simulated remote and the Inventory.
use super::{
    drive::{Endpoint, Entry},
    local::PrivateEntry,
    Harness,
};
use crate::{
    inventory::models::{InventorySnapshot, OperationState},
    models::{Evidence, FileState, LocalIdentity, OperationAction},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Component, Path},
};

#[derive(Debug, Clone)]
pub(crate) struct Violation {
    pub invariant: &'static str,
    pub detail: String,
}
impl std::fmt::Display for Violation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.invariant, self.detail)
    }
}
fn violation(invariant: &'static str, detail: impl Into<String>) -> Violation {
    Violation {
        invariant,
        detail: detail.into(),
    }
}

/// The newest operation that can still represent an unresolved effect.
/// `Failed` is terminal in the Inventory protocol: it can only follow Pending or Running,
/// while an effect that may have applied must remain AppliedUnconfirmed until verified.
pub(crate) fn unfinished(
    item: &crate::inventory::models::InventorySnapshot,
) -> Option<&crate::inventory::models::PendingOperation> {
    item.pending_operations
        .iter()
        .enumerate()
        .filter(|(_, op)| {
            matches!(
                op.state,
                OperationState::Pending
                    | OperationState::Running
                    | OperationState::AppliedUnconfirmed
            )
        })
        .max_by_key(|(index, op)| (op.created_at.unix_millis, *index))
        .map(|(_, op)| op)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StageDisposition {
    ActiveTransfer,
    RetainedPriorVersion,
    UnownedOrAbandoned,
}

#[derive(Debug, Clone)]
struct StageOwner {
    path: std::path::PathBuf,
    operation_id: crate::models::Id,
    state: OperationState,
    action: OperationAction,
    old_state: FileState,
    old_identity: Evidence<LocalIdentity>,
    old_size: Evidence<u64>,
    old_checksum: Evidence<crate::models::Checksum>,
    stage_checkpointed: bool,
    effect_verified: bool,
}

fn stage_owners(inventory: &[InventorySnapshot]) -> Vec<StageOwner> {
    let mut owners = Vec::new();
    for operation in inventory.iter().flat_map(|item| &item.pending_operations) {
        let Some(record) = &operation.recovery else {
            continue;
        };
        owners.push(StageOwner {
            path: record.stage_path.clone().unwrap_or_default(),
            operation_id: operation.id.clone(),
            state: operation.state,
            action: operation.action,
            old_state: record.local.state,
            old_identity: record.local.identity.clone(),
            old_size: record.local.size.clone(),
            old_checksum: record.local.checksum.clone(),
            stage_checkpointed: record.stage_identity.is_some(),
            effect_verified: operation
                .applied_effect
                .as_ref()
                .is_some_and(|effect| effect.verified),
        });
    }
    owners
}

fn stage_disposition(artifact: &PrivateEntry, owners: &[StageOwner]) -> StageDisposition {
    for owner in owners.iter().filter(|owner| owner.path == artifact.path) {
        if matches!(
            owner.state,
            OperationState::Pending | OperationState::Running | OperationState::AppliedUnconfirmed
        ) {
            return StageDisposition::ActiveTransfer;
        }
        if owner.state == OperationState::Confirmed
            && matches!(
                owner.action,
                OperationAction::UpdateLocalContent | OperationAction::Materialize
            )
            && owner.old_state == FileState::Present
            && owner.effect_verified
            && owner.old_identity == Evidence::Known(artifact.identity.clone())
            && owner.old_size
                == artifact
                    .size
                    .map(Evidence::Known)
                    .unwrap_or(Evidence::Unavailable)
            && owner.old_checksum
                == artifact
                    .checksum
                    .clone()
                    .map(Evidence::Known)
                    .unwrap_or(Evidence::Unavailable)
            && owner.stage_checkpointed
            && !artifact.directory
            && artifact
                .checksum
                .as_ref()
                .is_some_and(|checksum| checksum.algorithm == "sha256")
        {
            return StageDisposition::RetainedPriorVersion;
        }
    }
    StageDisposition::UnownedOrAbandoned
}

fn safe_relative(path: &Path) -> bool {
    path.components().next().is_some()
        && !path.is_absolute()
        && path
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
}

fn matches_expected_tree(actual: &[Entry], expected: &[Entry]) -> bool {
    let mut actual = actual.to_vec();
    let mut expected = expected.to_vec();
    actual.sort();
    expected.sort();
    actual == expected
}

/// Checks exact expected file sets against both independent material worlds.
pub(crate) fn check_expected_files(
    h: &Harness,
    label: &str,
    expected_files: &[(String, Vec<u8>)],
) -> Vec<Violation> {
    let acct = h.acct(label);
    let mut expected: Vec<_> = expected_files
        .iter()
        .map(|(path, bytes)| Entry {
            path: path.clone(),
            directory: false,
            sha256: Some(super::drive::sha256_hex(bytes)),
            size: Some(bytes.len() as u64),
        })
        .collect();
    expected.sort();
    let mut out = Vec::new();
    let local = acct.local.tree();
    if !matches_expected_tree(&local, &expected) {
        out.push(violation(
            "expected-local-tree",
            format!("expected {expected:?}; observed {local:?}"),
        ));
    }
    let remote = acct.remote.tree(&acct.remote_root);
    if !matches_expected_tree(&remote, &expected) {
        out.push(violation(
            "expected-remote-tree",
            format!("expected {expected:?}; observed {remote:?}"),
        ));
    }
    out
}

/// Invariants that must hold once an account has converged and no impediment is expected.
pub(crate) fn check(h: &Harness, label: &str) -> Vec<Violation> {
    check_with_observation_boundary(h, label, || {})
}

// The callback permits deterministic testing of an independent change between observations.
fn check_with_observation_boundary(
    h: &Harness,
    label: &str,
    between: impl FnOnce(),
) -> Vec<Violation> {
    let observation_started_at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis())
        .unwrap_or_default();
    let acct = h.acct(label);
    let mut out = Vec::new();

    // Content integrity and absence of silent loss or unplanned duplication.
    let local = acct.local.tree();
    let remote = acct.remote.tree(&acct.remote_root);
    let inventory = match h.observe_inventory(label) {
        Ok(inventory) => inventory,
        Err(error) => {
            out.push(violation("inventory-observation-unavailable", error));
            return out;
        }
    };
    let expected = h.projected_remote_tree(label, &inventory);
    if local != expected {
        let l: BTreeSet<_> = local.iter().collect();
        let r: BTreeSet<_> = expected.iter().collect();
        out.push(violation(
            "tree-equality",
            format!(
                "only local: {:?}; only remote: {:?}",
                l.difference(&r)
                    .map(|e| (&e.path, e.size))
                    .collect::<Vec<_>>(),
                r.difference(&l)
                    .map(|e| (&e.path, e.size))
                    .collect::<Vec<_>>()
            ),
        ));
    }
    let mut seen = BTreeSet::new();
    for entry in &remote {
        if !seen.insert(&entry.path) {
            out.push(violation(
                "no-duplicates",
                format!("remote path {} appears twice", entry.path),
            ));
        }
    }
    // Inventory: every durable fact agrees with the two real worlds.

    let root = acct.local.root.clone();
    let private_before = acct.local.private_entries();
    let owners = stage_owners(&inventory);
    for artifact in private_before.iter().filter(|entry| {
        entry
            .path
            .file_name()
            .is_some_and(|name| name.to_string_lossy().starts_with(".drivesync-transfer-"))
    }) {
        if stage_disposition(artifact, &owners) == StageDisposition::UnownedOrAbandoned {
            let observed_at = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|elapsed| elapsed.as_millis())
                .unwrap_or_default();
            out.push(violation(
                "no-staging-leftovers",
                format!(
                    "path={:?} directory={} size={:?} identity={:?} sha256={:?} observed_at_unix_ms={observed_at} matching_inventory_operations={:?}",
                    artifact.path,
                    artifact.directory,
                    artifact.size,
                    artifact.identity,
                    artifact.checksum,
                    owners.iter().filter(|owner| owner.path == artifact.path).map(|owner| (&owner.operation_id, owner.state, owner.action)).collect::<Vec<_>>()
                ),
            ));
        }
    }
    let relative = |path: &std::path::Path| -> String {
        path.strip_prefix(&root)
            .unwrap_or(path)
            .to_string_lossy()
            .into_owned()
    };
    let mut by_remote: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for item in &inventory {
        if let Some(op) = unfinished(item) {
            out.push(violation(
                "no-unconfirmed-operations",
                format!(
                    "{:?} is {:?} for {:?}",
                    op.action, op.state, item.local_path
                ),
            ));
        }
        if item.prior_conflict.as_ref().is_some_and(|c| !c.resolved) {
            out.push(violation(
                "no-unresolved-conflict",
                format!("{:?}", item.local_path),
            ));
        }
        if let Some(path) = &item.local_path {
            if !safe_relative(path) {
                out.push(violation(
                    "account-isolation",
                    format!("inventory path {path:?} is not a safe relative path beneath {root:?}"),
                ));
            }
        }
        // A verified trash record owns a historical identity, not the current
        // occupant of its former namespace slot. Its remote existence remains
        // mandatory below; every live occupant still needs its own live owner.
        if !item.confirmed_trash_tombstone() {
            if let (Some(remote_id), Some(path)) = (&item.identity.remote_id, &item.local_path) {
                by_remote
                    .entry(remote_id.0.clone())
                    .or_default()
                    .push(relative(path));
            }
        }
    }
    // Deletion is only ever trashing: whatever the Inventory ever paired must still exist remotely.
    for item in &inventory {
        if let Some(id) = &item.identity.remote_id {
            if !acct.remote.exists(&id.0) {
                out.push(violation(
                    "no-permanent-deletion",
                    format!("remote {} vanished", id.0),
                ));
            }
            if item.confirmed_trash_tombstone()
                && (!acct.remote.is_trashed(&id.0)
                    || local.iter().any(|entry| {
                        crate::models::Evidence::Known(acct.local.identity(&entry.path))
                            == item.identity.local_identity
                    }))
            {
                out.push(violation(
                    "tombstone-absence",
                    format!("confirmed trash identity {} reappeared", id.0),
                ));
            }
        }
    }
    let index = acct.remote.index(&acct.remote_root);
    for (path, id) in &index {
        match by_remote.get(id) {
            None => out.push(violation(
                "identity-correspondence",
                format!("remote {id} at {path} has no Inventory item"),
            )),
            Some(paths)
                if paths.len() != 1
                    || (paths[0] != *path
                        && !inventory.iter().any(|s| {
                            s.identity.remote_id.as_ref().is_some_and(|r| r.0 == *id)
                            && ((s.baseline.projection == Some(crate::inventory::models::ProjectionKind::RemoteOnlyShortcut)
                                && paths[0] == format!("{path}.dsync"))
                                || (s.baseline.projection == Some(crate::inventory::models::ProjectionKind::GoogleWorkspaceShortcut)
                                    && super::native_suffix(&acct.remote.mime(id)).is_some_and(|suffix| paths[0] == format!("{path}.{suffix}"))))
                        })) =>
            {
                out.push(violation(
                    "identity-correspondence",
                    format!("remote {id} at {path} maps to local {paths:?}"),
                ))
            }
            _ => {}
        }
    }
    let live: BTreeSet<_> = index.iter().map(|(_, id)| id.clone()).collect();
    for (id, paths) in &by_remote {
        if !live.contains(id) && paths.iter().any(|p| acct.local.exists(p)) {
            out.push(violation(
                "identity-correspondence",
                format!("Inventory pairs vanished remote {id} with existing local {paths:?}"),
            ));
        }
    }
    // Local identity recorded in the baseline must be the file that is actually there.
    for item in &inventory {
        if item.confirmed_trash_tombstone() {
            continue;
        }
        let (Some(path), Some(local_state)) = (&item.local_path, &item.baseline.local) else {
            continue;
        };
        let rel = relative(path);
        if let crate::models::Evidence::Known(identity) = &local_state.identity {
            if acct.local.exists(&rel) && acct.local.inode(&rel) != identity.inode {
                out.push(violation(
                    "local-identity",
                    format!(
                        "{rel} inode {} differs from baseline {}",
                        acct.local.inode(&rel),
                        identity.inode
                    ),
                ));
            }
        }
    }
    // The filesystem, provider and Inventory cannot be read atomically together. Re-read the
    // observable snapshots so a mixed-time result cannot pass; keep any violations already seen.
    between();
    let local_after = acct.local.tree();
    let remote_after = acct.remote.tree(&acct.remote_root);
    let inventory_after = match h.observe_inventory(label) {
        Ok(inventory) => inventory,
        Err(error) => {
            out.push(violation("inventory-observation-unavailable", error));
            return out;
        }
    };
    let private_after = acct.local.private_entries();
    let observation_finished_at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis())
        .unwrap_or_default();
    if local_after != local
        || remote_after != remote
        || inventory_after != inventory
        || private_after != private_before
    {
        h.trace.finding(format!("[{label}] temporally incompatible observations; first local={local:?} remote={remote:?} inventory={inventory:?} private={private_before:?}; second local={local_after:?} remote={remote_after:?} inventory={inventory_after:?} private={private_after:?}; first violations retained={out:?}; cross-source conclusions inconclusive"));
        retain_temporal_evidence(&mut out,
            format!(
                "started_at_unix_ms={observation_started_at} finished_at_unix_ms={observation_finished_at} local_changed={} remote_changed={} inventory_changed={} private_entries_changed={}",
                local_after != local,
                remote_after != remote,
                inventory_after != inventory,
                private_after != private_before
            ),
        );
    }
    out
}

/// A raced collection adds an inconclusive observation without erasing earlier evidence.
fn retain_temporal_evidence(violations: &mut Vec<Violation>, detail: String) {
    violations.push(violation("observation-raced", detail));
}

/// Counts of work already done, to prove later that monitoring produced none.
#[derive(Debug, PartialEq, Eq, Clone)]
pub(crate) struct Work {
    pub provider_mutations: usize,
    pub transfers: usize,
    pub creates: usize,
    pub updates: usize,
    pub local_tree: usize,
    pub local_ids: Vec<u64>,
}
impl Work {
    pub fn capture(h: &Harness, label: &str) -> Self {
        let l = &h.acct(label).local;
        Self {
            provider_mutations: h.api_mutations(label).len(),
            transfers: h.requests(label, Endpoint::Download)
                + h.requests(label, Endpoint::UploadChunk),
            creates: h.requests(label, Endpoint::Create) + h.requests(label, Endpoint::UploadStart),
            updates: h.requests(label, Endpoint::Update),
            local_tree: l.tree().len(),
            local_ids: l
                .tree()
                .iter()
                .filter(|e| !e.directory)
                .map(|e| l.inode(&e.path))
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        inventory::models::{Baseline, PendingOperation},
        models::{AccountId, Id, ItemId, SyncRootId, Timestamp},
    };

    fn operation(state: OperationState, created: i64, id: &str) -> PendingOperation {
        PendingOperation {
            id: Id(id.into()),
            item_id: ItemId("item".into()),
            action: OperationAction::Upload,
            state,
            remote_id: None,
            applied_effect: None,
            idempotency_key: None,
            recovery: None,
            recovery_diagnostic: None,
            created_at: Timestamp {
                unix_millis: created,
            },
            updated_at: Timestamp {
                unix_millis: created,
            },
        }
    }

    fn snapshot(pending_operations: Vec<PendingOperation>) -> InventorySnapshot {
        InventorySnapshot {
            identity: crate::models::FileIdentity {
                account_id: AccountId("account".into()),
                sync_root_id: SyncRootId("root".into()),
                item_id: Some(ItemId("item".into())),
                remote_id: None,
                local_identity: Evidence::NotCollected,
            },
            baseline: Baseline::never_synced(),
            local_path: None,
            pending_operations,
            prior_conflict: None,
            revision: 1,
        }
    }

    fn identity(device_id: u64, inode: u64) -> LocalIdentity {
        LocalIdentity {
            device_id,
            inode,
            mount_id: None,
            birth_ns: Some(1),
        }
    }

    fn artifact(path: &str, identity: LocalIdentity, bytes: &[u8]) -> PrivateEntry {
        PrivateEntry {
            path: path.into(),
            directory: false,
            size: Some(bytes.len() as u64),
            identity,
            checksum: Some(crate::models::Checksum {
                algorithm: "sha256".into(),
                value: super::super::drive::sha256_hex(bytes),
            }),
        }
    }

    fn owner(
        state: OperationState,
        action: OperationAction,
        prior: &PrivateEntry,
        checkpointed: bool,
    ) -> StageOwner {
        StageOwner {
            path: prior.path.clone(),
            operation_id: crate::models::Id("owner".into()),
            state,
            action,
            old_state: FileState::Present,
            old_identity: Evidence::Known(prior.identity.clone()),
            old_size: prior
                .size
                .map(Evidence::Known)
                .unwrap_or(Evidence::Unavailable),
            old_checksum: prior
                .checksum
                .clone()
                .map(Evidence::Known)
                .unwrap_or(Evidence::Unavailable),
            stage_checkpointed: checkpointed,
            effect_verified: true,
        }
    }

    #[tokio::test]
    async fn temporal_recollection_detects_change_and_preserves_first_violation_suite_regular() {
        use crate::connection::harness::{Mode, Scenario, Seed};
        let h = Scenario::new("diagnostic-race")
            .account("a", Seed::new())
            .launch(Mode::Plain)
            .await;
        h.converge("a").await;
        h.stop("a").await;
        h.local("a").write("changed.txt", b"first");
        let observations = check_with_observation_boundary(&h, "a", || {
            h.local("a").remove("changed.txt");
        });
        assert!(observations.iter().any(|v| v.invariant == "tree-equality"));
        assert!(observations
            .iter()
            .any(|v| v.invariant == "observation-raced"));
        assert!(check(&h, "a").is_empty());
        let findings = h.trace.findings().join("\n");
        assert!(findings.contains("first local="));
        assert!(findings.contains("second local=[]"));
        assert!(findings.contains("tree-equality"));
        h.finish().await;
    }

    #[test]
    fn earlier_unresolved_operation_is_not_hidden_by_a_later_confirmation_suite_regular() {
        let active = operation(OperationState::Running, 1, "active");
        let confirmed = operation(OperationState::Confirmed, 2, "confirmed");
        let item = snapshot(vec![active, confirmed]);
        assert_eq!(unfinished(&item).unwrap().id.0, "active");
    }

    #[test]
    fn failed_history_is_terminal_when_a_later_operation_is_confirmed_suite_regular() {
        let failed = operation(OperationState::Failed, 1, "failed");
        let confirmed = operation(OperationState::Confirmed, 2, "confirmed");
        assert!(unfinished(&snapshot(vec![failed, confirmed])).is_none());
    }

    #[test]
    fn active_transfer_stage_is_distinguished_from_an_abandoned_stage_suite_regular() {
        let artifact = artifact("dir/.drivesync-transfer-active", identity(1, 10), b"new");
        let active = owner(
            OperationState::Running,
            OperationAction::UpdateLocalContent,
            &artifact,
            false,
        );
        assert_eq!(
            stage_disposition(&artifact, &[active]),
            StageDisposition::ActiveTransfer
        );
        assert_eq!(
            stage_disposition(&artifact, &[]),
            StageDisposition::UnownedOrAbandoned
        );
    }

    #[test]
    fn confirmed_replacement_retention_requires_matching_prior_content_and_stage_checkpoint_suite_regular(
    ) {
        let artifact = artifact(".drivesync-transfer-update", identity(1, 10), b"old");
        let retained = owner(
            OperationState::Confirmed,
            OperationAction::UpdateLocalContent,
            &artifact,
            true,
        );
        assert_eq!(
            stage_disposition(&artifact, std::slice::from_ref(&retained)),
            StageDisposition::RetainedPriorVersion
        );

        let mut wrong_content = artifact.clone();
        wrong_content.checksum.as_mut().unwrap().value = "different".into();
        assert_eq!(
            stage_disposition(&wrong_content, &[retained]),
            StageDisposition::UnownedOrAbandoned
        );
        let no_published_receipt = owner(
            OperationState::Confirmed,
            OperationAction::UpdateLocalContent,
            &artifact,
            false,
        );
        assert_eq!(
            stage_disposition(&artifact, &[no_published_receipt]),
            StageDisposition::UnownedOrAbandoned
        );
    }

    #[test]
    fn non_update_operation_cannot_own_a_retained_replacement_suite_regular() {
        let artifact = artifact(".drivesync-transfer-update", identity(1, 10), b"old");
        let not_a_replacement = owner(
            OperationState::Confirmed,
            OperationAction::Download,
            &artifact,
            true,
        );
        assert_eq!(
            stage_disposition(&artifact, &[not_a_replacement]),
            StageDisposition::UnownedOrAbandoned
        );
    }

    #[test]
    fn equal_material_trees_with_a_missing_expected_file_are_rejected_suite_regular() {
        let actual = Vec::<Entry>::new();
        let expected = vec![Entry {
            path: "expected.txt".into(),
            directory: false,
            sha256: Some(super::super::drive::sha256_hex(b"expected")),
            size: Some(8),
        }];
        assert!(matches_expected_tree(&actual, &actual));
        assert!(!matches_expected_tree(&actual, &expected));
    }
}
