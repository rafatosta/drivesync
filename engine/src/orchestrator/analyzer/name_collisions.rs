//! Automatic, identity-preserving resolution for duplicate remote file names.
use super::*;
use crate::{inventory::models::ProjectionKind, providers::RemoteKind};
use std::collections::BTreeSet;

/// Detect a fully observed duplicate group and plan one safe rename for each loser.
/// The stable winner is chosen from Inventory associations first, then remote identity.
pub(super) fn analyze(
    file: &File,
    validation: Validation,
    changeset: Changeset,
) -> Option<Decision> {
    if !recognized_group(file) {
        return None;
    }
    let (Some(id), Evidence::Known(ids), Evidence::Known(name), Evidence::Known(mime)) = (
        &file.identity.remote_id,
        &file.environment.destination_remote_matches,
        &file.remote.name,
        &file.remote.mime_type,
    ) else {
        return None;
    };
    let kind = crate::providers::kind(mime);
    if ids.len() < 2 || !ids.contains(id) || kind == RemoteKind::Directory {
        return None;
    }
    if !matches!(kind, RemoteKind::Binary | RemoteKind::Workspace) {
        return None;
    }
    let (Evidence::Known(remote_names), Evidence::Known(local_names), Evidence::Known(associated)) = (
        &file.environment.destination_remote_names,
        &file.environment.destination_local_names,
        &file.environment.destination_remote_associations,
    ) else {
        return Some(blocked(
            validation,
            changeset,
            "Name collision waits for complete local and remote sibling evidence.",
        ));
    };
    let mut group = ids.clone();
    group.sort();
    group.dedup();
    let mut associated_group: Vec<_> = associated
        .iter()
        .filter(|candidate| group.contains(candidate))
        .cloned()
        .collect();
    associated_group.sort();
    let winner = associated_group.first().or_else(|| group.first())?;
    if id == winner {
        return None;
    }
    if validation.status != ValidationStatus::Valid {
        return Some(blocked(
            validation,
            changeset,
            "Name collision resolution waits for valid Inventory and identity evidence.",
        ));
    }
    let Some(item) = file
        .identity
        .item_id
        .clone()
        .or_else(|| file.registration_id.clone())
    else {
        return Some(blocked(
            validation,
            changeset,
            "The colliding remote identity is not yet represented in Inventory.",
        ));
    };
    let deferred = file.environment.on_demand
        && (file.baseline.state != crate::inventory::models::BaselineState::Synced
            || file.baseline.projection == Some(ProjectionKind::RemoteOnlyShortcut));
    let mut occupied_remote: BTreeSet<_> = remote_names.iter().cloned().collect();
    let mut occupied_local: BTreeSet<_> = local_names.iter().cloned().collect();
    let mut target = None;
    for loser in group.iter().filter(|candidate| *candidate != winner) {
        let Some(candidate) = available_name(
            name,
            mime,
            deferred,
            &mut occupied_remote,
            &mut occupied_local,
        ) else {
            return Some(blocked(
                validation,
                changeset,
                "No available projected name fits the local filesystem constraints.",
            ));
        };
        if loser == id {
            target = Some(candidate);
        }
    }
    let Some(target) = target else {
        return Some(blocked(
            validation,
            changeset,
            "No available projected name fits the local filesystem constraints.",
        ));
    };
    let Some(mut operation) =
        super::operation_for(file, item, OperationAction::RenameRemote, false)
    else {
        return Some(blocked(
            validation,
            changeset,
            "The remote rename cannot be planned from current identity evidence.",
        ));
    };
    let mut operations = Vec::new();
    if file.identity.item_id.is_none() {
        let registration = super::metadata_plan(
            file,
            &file.local,
            &file.remote,
            OperationAction::RegisterIdentity,
            validation.clone(),
            changeset.clone(),
        );
        let Some(mut registration) = registration.operations.into_iter().next() else {
            return Some(blocked(
                validation,
                changeset,
                "The remote duplicate cannot be registered before renaming.",
            ));
        };
        if file.local.path.is_none() && file.local.state != FileState::Present {
            registration.preconditions.as_mut().unwrap().local_unchanged = Evidence::NotApplicable;
        }
        registration.step = 1;
        operations.push(registration);
        operation.step = 2;
        operation.depends_on = vec![1];
    } else {
        operation.step = 1;
    }
    operation.name = Some(target);
    if let Some(preconditions) = &mut operation.preconditions {
        preconditions.destination_free = Evidence::Known(true);
        if file.local.path.is_none() && file.local.state != FileState::Present {
            preconditions.local_unchanged = Evidence::NotApplicable;
        }
    }
    let (execution, checks) = super::assess_execution(file, std::slice::from_ref(&operation));
    let ready = execution == ExecutionStatus::Executable;
    if ready {
        operations.push(operation);
    }
    Some(super::decision(
        if ready {
            DecisionStatus::Ready
        } else {
            DecisionStatus::Defer
        },
        "Rename this remote duplicate while preserving its identity and content.",
        validation,
        changeset,
        if ready { operations } else { Vec::new() },
        execution,
        checks,
    ))
}

fn available_name(
    original: &str,
    mime: &str,
    deferred: bool,
    occupied_remote: &mut BTreeSet<String>,
    occupied_local: &mut BTreeSet<String>,
) -> Option<String> {
    for _ in 0..=occupied_local.len() {
        let candidate = crate::projections::collision_name(original, occupied_remote)?;
        let local_candidate = crate::placeholder::local_name(&candidate, mime, deferred)?;
        occupied_remote.insert(candidate.clone());
        if occupied_local.insert(local_candidate) {
            return Some(candidate);
        }
    }
    None
}

pub(super) fn recognized_group(file: &File) -> bool {
    let (Some(id), Evidence::Known(ids), Evidence::Known(mime)) = (
        &file.identity.remote_id,
        &file.environment.destination_remote_matches,
        &file.remote.mime_type,
    ) else {
        return false;
    };
    ids.len() > 1
        && ids.contains(id)
        && matches!(
            crate::providers::kind(mime),
            RemoteKind::Binary | RemoteKind::Workspace
        )
}

fn blocked(validation: Validation, changeset: Changeset, reason: &str) -> Decision {
    let status = match validation.status {
        ValidationStatus::Valid | ValidationStatus::Defer => DecisionStatus::Defer,
        ValidationStatus::InvalidInput => DecisionStatus::InvalidInput,
        ValidationStatus::Conflict => DecisionStatus::Conflict,
    };
    super::decision(
        status,
        reason,
        validation,
        changeset,
        Vec::new(),
        ExecutionStatus::Blocked,
        Vec::new(),
    )
}
