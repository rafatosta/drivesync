//! Atomic Inventory state transitions and optimistic revision checks.

use crate::models::{Evidence, FileIdentity};
use rusqlite::{params, OptionalExtension, Transaction, TransactionBehavior};

use super::super::activity::SqliteFailure;
use super::{
    models::{
        BaselineState, InventorySnapshot, InventoryWrite, InventoryWriteResult, OperationState,
        PersistedEffect, WriteStatus,
    },
    Database,
};

pub(super) fn write(db: &mut Database, request: InventoryWrite) -> InventoryWriteResult {
    let mut rolled_back = false;
    write_observed(db, request, None, &mut rolled_back, &mut None)
}

pub(super) fn write_observed(
    db: &mut Database,
    request: InventoryWrite,
    mut activity: Option<&mut super::super::activity::Guard>,
    rolled_back: &mut bool,
    sqlite_failure: &mut Option<SqliteFailure>,
) -> InventoryWriteResult {
    let unavailable =
        || InventoryWriteResult::new(WriteStatus::Unavailable, None, request.recorded_at);
    if request.identity.account_id != db.account_id
        || request.identity.account_id.0.trim().is_empty()
        || request.identity.sync_root_id.0.trim().is_empty()
        || request.item_id.0.trim().is_empty()
        || request.identity.item_id.as_ref() != Some(&request.item_id)
        || request.operation_id.0.trim().is_empty()
    {
        return InventoryWriteResult::new(WriteStatus::Rejected, None, request.recorded_at);
    }

    if let Some(activity) = activity.as_deref_mut() {
        activity.phase(
            super::super::activity::Phase::Transaction,
            super::super::activity::State::Running,
        );
    }
    let transaction = match db
        .connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
    {
        Ok(transaction) => transaction,
        Err(error) => {
            record_sqlite_failure(sqlite_failure, &error);
            return unavailable();
        }
    };
    *rolled_back = true;
    let stored = match current_snapshot(&transaction, &db.account_id.0, &request, sqlite_failure) {
        Ok(stored) => stored,
        Err(()) => return unavailable(),
    };
    let (record_id, current_revision, mut snapshot) = match stored {
        Some((record_id, revision, snapshot)) => (Some(record_id), revision, snapshot),
        None => {
            if request.expected_revision != Some(0) {
                return InventoryWriteResult::new(WriteStatus::Rejected, None, request.recorded_at);
            }
            (
                None,
                0,
                InventorySnapshot {
                    identity: request.identity.clone(),
                    baseline: super::models::Baseline::never_synced(),
                    local_path: None,
                    pending_operations: Vec::new(),
                    prior_conflict: None,
                    revision: 0,
                },
            )
        }
    };

    if let Some(expected) = request.expected_revision {
        if expected != current_revision {
            return InventoryWriteResult::new(
                WriteStatus::RevisionConflict,
                Some(current_revision),
                request.recorded_at,
            );
        }
    }

    if !identity_matches_scope(&snapshot.identity, &request.identity, &request.item_id) {
        return InventoryWriteResult::new(
            WriteStatus::Rejected,
            Some(current_revision),
            request.recorded_at,
        );
    }
    if let PersistedEffect::ConvergenceConfirmed {
        parent: Some(parent),
        ..
    }
    | PersistedEffect::BaselineConfirmed {
        parent: Some(parent),
        ..
    } = &request.effect
    {
        let parent_record = transaction.query_row(
            "SELECT snapshot_json, revision FROM inventory_items WHERE account_id = ?1 AND sync_root_id = ?2 AND item_id = ?3",
            params![request.identity.account_id.0,request.identity.sync_root_id.0,parent.item_id.0],
            |row| Ok((row.get::<_,String>(0)?,row.get::<_,i64>(1)?)),
        );
        let current = match parent_record {
            Ok((json, revision)) => serde_json::from_str::<InventorySnapshot>(&json)
                .ok()
                .map(|snapshot| (snapshot, revision)),
            Err(error) => {
                record_sqlite_failure(sqlite_failure, &error);
                None
            }
        };
        if !current.is_some_and(|(snapshot, revision)| {
            revision > 0
                && snapshot.identity.account_id == request.identity.account_id
                && snapshot.identity.sync_root_id == request.identity.sync_root_id
                && snapshot.identity.item_id.as_ref() == Some(&parent.item_id)
                && revision as u64 == parent.revision
                && snapshot.identity.remote_id.as_ref() == Some(&parent.remote_id)
                && snapshot.local_path.as_ref() == Some(&parent.local_path)
        }) {
            return InventoryWriteResult::new(
                WriteStatus::RevisionConflict,
                Some(current_revision),
                request.recorded_at,
            );
        }
    }
    snapshot.revision = current_revision;
    merge_identity(&mut snapshot.identity, &request.identity);

    if !apply_effect(&mut snapshot, &request) {
        return InventoryWriteResult::new(
            WriteStatus::Rejected,
            Some(current_revision),
            request.recorded_at,
        );
    }
    if let Some(activity) = activity.as_deref_mut() {
        activity.phase(
            super::super::activity::Phase::Apply,
            super::super::activity::State::Running,
        );
    }

    let revision = match current_revision.checked_add(1) {
        Some(revision) => revision,
        None => return unavailable(),
    };
    let revision_sql = match i64::try_from(revision) {
        Ok(revision) => revision,
        Err(_) => return unavailable(),
    };
    snapshot.revision = revision;
    let payload = match serde_json::to_string(&snapshot) {
        Ok(payload) => payload,
        Err(_) => {
            return InventoryWriteResult::new(
                WriteStatus::Rejected,
                Some(current_revision),
                request.recorded_at,
            )
        }
    };
    let indexes = match IndexValues::from_snapshot(&snapshot) {
        Ok(indexes) => indexes,
        Err(()) => {
            return InventoryWriteResult::new(
                WriteStatus::Rejected,
                Some(current_revision),
                request.recorded_at,
            )
        }
    };

    let collision: rusqlite::Result<bool> = transaction.query_row(
        "SELECT EXISTS(SELECT 1 FROM inventory_items WHERE account_id = ?1 AND sync_root_id = ?2 AND item_id <> ?3 AND ((?4 IS NOT NULL AND remote_id = ?4) OR (?5 IS NOT NULL AND local_path = ?5)))",
        params![request.identity.account_id.0,request.identity.sync_root_id.0,request.item_id.0,indexes.remote_id,indexes.local_path], |row| row.get(0));
    if let Err(error) = &collision {
        record_sqlite_failure(sqlite_failure, error);
    }
    if !matches!(collision, Ok(false)) {
        return InventoryWriteResult::new(
            WriteStatus::RevisionConflict,
            Some(current_revision),
            request.recorded_at,
        );
    }
    let persisted = if let Some(record_id) = record_id {
        transaction.execute(
            "UPDATE inventory_items SET remote_id = ?1, local_device_id = ?2,
                local_inode = ?3, local_mount_id = ?4, local_path = ?5,
                snapshot_json = ?6, revision = ?7
             WHERE record_id = ?8 AND account_id = ?9 AND sync_root_id = ?10",
            params![
                indexes.remote_id,
                indexes.local_device_id,
                indexes.local_inode,
                indexes.local_mount_id,
                indexes.local_path,
                payload,
                revision_sql,
                record_id,
                request.identity.account_id.0,
                request.identity.sync_root_id.0
            ],
        )
    } else {
        transaction.execute(
            "INSERT INTO inventory_items (
                account_id, sync_root_id, item_id, remote_id, local_device_id,
                local_inode, local_mount_id, local_path, snapshot_json, revision
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                request.identity.account_id.0,
                request.identity.sync_root_id.0,
                request.item_id.0,
                indexes.remote_id,
                indexes.local_device_id,
                indexes.local_inode,
                indexes.local_mount_id,
                indexes.local_path,
                payload,
                revision_sql
            ],
        )
    };
    if let Err(error) = &persisted {
        record_sqlite_failure(sqlite_failure, error);
        return unavailable();
    }
    if let Some(activity) = activity {
        activity.phase(
            super::super::activity::Phase::Commit,
            super::super::activity::State::Running,
        );
    }
    if let Err(error) = transaction.commit() {
        record_sqlite_failure(sqlite_failure, &error);
        return unavailable();
    }
    *rolled_back = false;
    InventoryWriteResult::new(WriteStatus::Written, Some(revision), request.recorded_at)
}

fn current_snapshot(
    transaction: &Transaction<'_>,
    account_id: &str,
    request: &InventoryWrite,
    sqlite_failure: &mut Option<SqliteFailure>,
) -> Result<Option<(i64, u64, InventorySnapshot)>, ()> {
    let row = transaction
        .query_row(
            "SELECT record_id, revision, snapshot_json FROM inventory_items
             WHERE account_id = ?1 AND sync_root_id = ?2 AND item_id = ?3",
            params![
                account_id,
                request.identity.sync_root_id.0,
                request.item_id.0
            ],
            |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, String>(2)?,
                ))
            },
        )
        .optional()
        .map_err(|error| {
            record_sqlite_failure(sqlite_failure, &error);
        })?;
    row.map(|(id, revision, json)| {
        let snapshot = serde_json::from_str(&json).map_err(|_| ())?;
        let revision = u64::try_from(revision).map_err(|_| ())?;
        Ok((id, revision, snapshot))
    })
    .transpose()
}

fn record_sqlite_failure(target: &mut Option<SqliteFailure>, error: &rusqlite::Error) {
    if let Some(failure) = SqliteFailure::classify(error) {
        *target = Some(failure);
    }
}

fn identity_matches_scope(
    stored: &FileIdentity,
    incoming: &FileIdentity,
    item_id: &crate::models::ItemId,
) -> bool {
    stored.account_id == incoming.account_id
        && stored.sync_root_id == incoming.sync_root_id
        && stored.item_id.as_ref() == Some(item_id)
}

fn merge_identity(stored: &mut FileIdentity, incoming: &FileIdentity) {
    if incoming.remote_id.is_some() {
        stored.remote_id.clone_from(&incoming.remote_id);
    }
    if matches!(incoming.local_identity, Evidence::Known(_)) {
        stored.local_identity.clone_from(&incoming.local_identity);
    }
}

fn advance_conflict(snapshot: &mut InventorySnapshot, effect: &super::models::AppliedEffect) {
    if !effect.verified {
        return;
    }
    if let Some(resolution) = snapshot
        .prior_conflict
        .as_mut()
        .filter(|c| !c.resolved)
        .and_then(|c| c.resolution.as_mut())
    {
        if let Some(local) = &effect.local {
            resolution.expected_local = local.clone();
        }
        if let Some(remote) = &effect.remote {
            resolution.expected_remote = remote.clone();
        }
    }
}
fn finish_conflict(snapshot: &mut InventorySnapshot, recorded_at: crate::models::DateTime) {
    if let Some(c) = snapshot.prior_conflict.as_mut() {
        c.resolved = true;
        c.updated_at = recorded_at;
        c.resolution = None;
    }
}
fn apply_effect(snapshot: &mut InventorySnapshot, request: &InventoryWrite) -> bool {
    let authorized = snapshot
        .pending_operations
        .iter()
        .find(|op| op.id == request.operation_id)
        .and_then(|op| op.recovery.as_ref())
        .is_some_and(|record| {
            record.command.conflict_id.as_ref() == snapshot.prior_conflict.as_ref().map(|c| &c.id)
        });
    if authorized {
        match &request.effect {
            PersistedEffect::OperationApplied(effect) => advance_conflict(snapshot, effect),
            PersistedEffect::RecoveryObserved {
                effect: Some(effect),
                ..
            } => advance_conflict(snapshot, effect),
            _ => {}
        }
    }
    match &request.effect {
        PersistedEffect::ItemRegistered { local_path } => {
            if snapshot.revision != 0 {
                return false;
            }
            snapshot.local_path = local_path.clone();
            true
        }
        PersistedEffect::ConvergenceConfirmed {
            baseline, effect, ..
        } => {
            if !effect.verified
                || baseline.state != BaselineState::Synced
                || baseline.confirmed_at.is_none()
                || baseline.local.is_none()
                || baseline.remote.is_none()
                || baseline.local != effect.local
                || baseline.remote != effect.remote
                || snapshot.pending_operations.iter().any(|op| {
                    matches!(
                        op.state,
                        OperationState::Pending
                            | OperationState::Running
                            | OperationState::AppliedUnconfirmed
                    )
                })
            {
                return false;
            }
            snapshot.local_path = baseline.local.as_ref().and_then(|local| local.path.clone());
            snapshot.baseline = baseline.clone();
            finish_conflict(snapshot, request.recorded_at);
            true
        }
        PersistedEffect::RecoveryCheckpoint(checkpoint) => {
            let Some(operation) = snapshot
                .pending_operations
                .iter_mut()
                .find(|op| op.id == request.operation_id)
            else {
                return false;
            };
            if operation.state != OperationState::Running
                && !(operation.state == OperationState::AppliedUnconfirmed
                    && !operation
                        .applied_effect
                        .as_ref()
                        .is_some_and(|effect| effect.verified)
                    && matches!(
                        checkpoint,
                        super::models::RecoveryCheckpoint::Transfer(_)
                            | super::models::RecoveryCheckpoint::RestartTransfer(_)
                    )
                    || (operation.state == OperationState::AppliedUnconfirmed
                        && operation.action
                            == super::models::OperationAction::MigrateNativeReference
                        && matches!(checkpoint, super::models::RecoveryCheckpoint::LocalTrash(_))))
            {
                return false;
            }
            let Some(record) = operation.recovery.as_mut() else {
                return false;
            };
            match checkpoint {
                super::models::RecoveryCheckpoint::LocalTrash(reference) => {
                    if !matches!(
                        record.command.action,
                        super::models::OperationAction::RemoveLocal
                            | super::models::OperationAction::MigrateNativeReference
                    ) || record.local_trash.is_some()
                        || !reference.destination.is_absolute()
                    {
                        return false;
                    }
                    record.local_trash = Some(reference.clone());
                }
                super::models::RecoveryCheckpoint::ConflictArchive(id) => {
                    if record.command.conflict_id.as_ref() != Some(id)
                        || record
                            .conflict_archive
                            .as_ref()
                            .is_some_and(|old| old != id)
                    {
                        return false;
                    }
                    record.conflict_archive = Some(id.clone());
                }

                super::models::RecoveryCheckpoint::RemoteAncestry(ancestors) => {
                    if record.remote_ancestry.is_some() || ancestors.len() > 256 {
                        return false;
                    }
                    record.remote_ancestry = Some(ancestors.clone());
                }
                super::models::RecoveryCheckpoint::LocalStage(identity) => {
                    if record.stage_path.is_none()
                        || record
                            .stage_identity
                            .as_ref()
                            .is_some_and(|old| old != identity)
                    {
                        return false;
                    }
                    record.stage_identity = Some(identity.clone());
                }
                super::models::RecoveryCheckpoint::RestartTransfer(transfer) => {
                    if record.command.action != super::models::OperationAction::Upload
                        || record.reserved_remote_id.is_none()
                        || transfer.confirmed_offset != 0
                        || transfer.session_uri.is_empty()
                        || !record.transfer.as_ref().is_some_and(|old| {
                            old.session_uri != transfer.session_uri
                                && old.total_bytes == transfer.total_bytes
                        })
                    {
                        return false;
                    }
                    record.transfer = Some(transfer.clone());
                }
                super::models::RecoveryCheckpoint::Transfer(transfer) => {
                    if transfer.confirmed_offset > transfer.total_bytes
                        || transfer.session_uri.is_empty()
                        || record.transfer.as_ref().is_some_and(|old| {
                            old.session_uri != transfer.session_uri
                                || old.total_bytes != transfer.total_bytes
                                || old.confirmed_offset > transfer.confirmed_offset
                        })
                    {
                        return false;
                    }
                    record.transfer = Some(transfer.clone());
                }
            }
            operation.updated_at = request.recorded_at;
            true
        }
        PersistedEffect::RecoveryObserved {
            outcome,
            issue,
            effect,
        } => {
            let Some(operation) = snapshot
                .pending_operations
                .iter_mut()
                .find(|op| op.id == request.operation_id)
            else {
                return false;
            };
            if !matches!(
                operation.state,
                OperationState::Pending
                    | OperationState::Running
                    | OperationState::AppliedUnconfirmed
            ) {
                return false;
            }
            match outcome {
                crate::models::ExecutionEffect::Unknown => {
                    if effect.is_some() {
                        return false;
                    }
                }
                crate::models::ExecutionEffect::NotApplied => {
                    if effect.is_some() {
                        return false;
                    }
                    operation.state = OperationState::Failed;
                }
                crate::models::ExecutionEffect::Applied => {
                    let Some(effect) = effect.as_ref().filter(|effect| effect.verified) else {
                        return false;
                    };
                    if operation.state == OperationState::Pending {
                        return false;
                    }
                    operation.state = OperationState::AppliedUnconfirmed;
                    operation.applied_effect = Some((**effect).clone());
                    operation.remote_id = effect.remote_id.clone();
                    if effect.remote_id.is_some() {
                        snapshot.identity.remote_id = effect.remote_id.clone();
                    }
                    if let Some(local) = &effect.local {
                        snapshot.local_path = local.path.clone();
                        snapshot.identity.local_identity = local.identity.clone();
                    }
                }
            }
            operation.recovery_diagnostic = Some(super::models::RecoveryDiagnostic {
                outcome: *outcome,
                issue: *issue,
                checked_at: request.recorded_at,
            });
            operation.updated_at = request.recorded_at;
            true
        }
        PersistedEffect::Pending(operation) => {
            if operation.id != request.operation_id
                || operation.item_id != request.item_id
                || operation.applied_effect.is_some()
                || operation.recovery.as_ref().is_some_and(|record| {
                    record.execution_id != operation.id
                        || record.command.item_ref != operation.item_id
                        || record.command.action != operation.action
                        || record.identity != request.identity
                        || record.account_id != request.identity.account_id
                        || record.sync_root_id != request.identity.sync_root_id
                        || record.command.remote_id != record.identity.remote_id
                })
            {
                return false;
            }
            if let Some(existing) = snapshot
                .pending_operations
                .iter_mut()
                .find(|existing| existing.id == operation.id)
            {
                if existing.item_id != operation.item_id
                    || existing.recovery != operation.recovery
                    || existing.idempotency_key != operation.idempotency_key
                    || existing.action != operation.action
                    || existing.state != OperationState::Pending
                    || operation.state != OperationState::Running
                {
                    return false;
                }
                existing.state = OperationState::Running;
                existing.updated_at = request.recorded_at;
            } else {
                if operation.state != OperationState::Pending
                    || snapshot.pending_operations.iter().any(|existing| {
                        existing.idempotency_key.is_some()
                            && existing.idempotency_key == operation.idempotency_key
                    })
                {
                    return false;
                }
                let mut operation = operation.clone();
                operation.created_at = request.recorded_at;
                operation.updated_at = request.recorded_at;
                snapshot.pending_operations.push(operation);
            }
            true
        }
        PersistedEffect::OperationApplied(effect) => {
            let Some(operation) = snapshot
                .pending_operations
                .iter_mut()
                .find(|operation| operation.id == request.operation_id)
            else {
                return false;
            };
            if operation.state != OperationState::Running {
                return false;
            }
            if effect.verified {
                if let Some(local) = &effect.local {
                    snapshot.local_path = local.path.clone();
                }
            }
            operation.state = OperationState::AppliedUnconfirmed;
            operation.remote_id.clone_from(&effect.remote_id);
            operation.applied_effect = Some(effect.clone());
            operation.updated_at = request.recorded_at;
            if effect.remote_id.is_some() {
                snapshot.identity.remote_id.clone_from(&effect.remote_id);
            }
            true
        }
        PersistedEffect::OperationConfirmed => {
            let Some(operation) = snapshot
                .pending_operations
                .iter_mut()
                .find(|op| op.id == request.operation_id)
            else {
                return false;
            };
            if operation.state != OperationState::AppliedUnconfirmed
                || !operation
                    .applied_effect
                    .as_ref()
                    .is_some_and(|e| e.verified)
            {
                return false;
            }
            operation.state = OperationState::Confirmed;
            operation.updated_at = request.recorded_at;
            true
        }
        PersistedEffect::BaselineConfirmed { baseline, .. } => {
            let Some(operation) = snapshot
                .pending_operations
                .iter_mut()
                .find(|operation| operation.id == request.operation_id)
            else {
                return false;
            };
            if operation.state != OperationState::AppliedUnconfirmed
                || !operation
                    .applied_effect
                    .as_ref()
                    .is_some_and(|effect| effect.verified)
                || baseline.state != BaselineState::Synced
                || baseline.confirmed_at.is_none()
                || baseline.local.is_none()
                || baseline.remote.is_none()
            {
                return false;
            }
            snapshot.local_path = baseline.local.as_ref().and_then(|local| local.path.clone());
            snapshot.baseline = baseline.clone();
            operation.state = OperationState::Confirmed;
            operation.updated_at = request.recorded_at;
            finish_conflict(snapshot, request.recorded_at);
            true
        }
        PersistedEffect::OperationFailed => {
            let Some(operation) = snapshot
                .pending_operations
                .iter_mut()
                .find(|operation| operation.id == request.operation_id)
            else {
                return false;
            };
            if !matches!(
                operation.state,
                OperationState::Pending | OperationState::Running
            ) {
                return false;
            }
            operation.state = OperationState::Failed;
            operation.updated_at = request.recorded_at;
            true
        }
        PersistedEffect::ConflictUpdated(conflict) => {
            if conflict
                .as_ref()
                .is_some_and(|conflict| conflict.item_id != request.item_id)
            {
                return false;
            }
            if snapshot.local_path.is_none() {
                snapshot.local_path = conflict.as_ref().and_then(|c| c.local.path.clone());
            }
            snapshot.prior_conflict.clone_from(conflict);
            true
        }
    }
}

struct IndexValues {
    remote_id: Option<String>,
    local_device_id: Option<String>,
    local_inode: Option<String>,
    local_mount_id: Option<String>,
    local_path: Option<Vec<u8>>,
}

impl IndexValues {
    fn from_snapshot(snapshot: &InventorySnapshot) -> Result<Self, ()> {
        let local_identity = match &snapshot.identity.local_identity {
            Evidence::Known(identity) => Some(identity),
            _ => None,
        };
        // A confirmed trash baseline retains its historical location in the
        // snapshot, but no longer owns the live namespace. Identity indexes and
        // the tombstone itself remain available for restoration/recovery.
        let local_path = if snapshot.confirmed_trash_tombstone() {
            None
        } else {
            snapshot.local_path.as_ref().map(path_bytes).transpose()?
        };
        Ok(Self {
            remote_id: snapshot.identity.remote_id.as_ref().map(|id| id.0.clone()),
            local_device_id: local_identity.map(|identity| identity.device_id.to_string()),
            local_inode: local_identity.map(|identity| identity.inode.to_string()),
            local_mount_id: local_identity
                .and_then(|identity| identity.mount_id)
                .map(|id| id.to_string()),
            local_path,
        })
    }
}

fn path_bytes(path: &crate::models::Path) -> Result<Vec<u8>, ()> {
    if path.is_absolute()
        || path.components().any(|part| {
            matches!(
                part,
                std::path::Component::ParentDir
                    | std::path::Component::RootDir
                    | std::path::Component::Prefix(_)
            )
        })
    {
        return Err(());
    }
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        Ok(path.as_os_str().as_bytes().to_vec())
    }
    #[cfg(not(unix))]
    {
        path.to_str()
            .map(|value| value.as_bytes().to_vec())
            .ok_or(())
    }
}
