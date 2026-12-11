//! Placeholder reconciliation uses the existing operation plan and synchronization baseline.
use super::*;
use crate::{
    inventory::models::ProjectionKind,
    placeholder::{self, LocalRepresentation},
};

pub(super) fn analyze(
    file: &File,
    validation: Validation,
    changeset: Changeset,
) -> Option<Decision> {
    let representation = &file.local.representation;
    if matches!(
        representation,
        Evidence::Known(LocalRepresentation::NativeReference(_))
    ) && file.baseline.projection == Some(ProjectionKind::GoogleWorkspaceShortcut)
    {
        return None;
    }
    let projected = file.baseline.projection == Some(ProjectionKind::RemoteOnlyShortcut);
    if !projected
        && matches!(
            representation,
            Evidence::Known(LocalRepresentation::Content)
                | Evidence::NotApplicable
                | Evidence::NotCollected
        )
    {
        return None;
    }
    let blocked = |status, message: &str| {
        decision(
            status,
            message,
            validation.clone(),
            changeset.clone(),
            vec![],
            ExecutionStatus::NotExecutable,
            vec![],
        )
    };
    let Evidence::Known(LocalRepresentation::Placeholder(descriptor)) = representation else {
        return Some(blocked(
            DecisionStatus::Unsupported,
            "The placeholder was edited or cannot be read. Preserve it for recovery.",
        ));
    };
    if !projected
        || file.identity.item_id.as_ref() != Some(&descriptor.identity().item_id)
        || file.identity.account_id != descriptor.identity().account_id
        || file.identity.sync_root_id != descriptor.identity().sync_root_id
        || file.identity.remote_id.as_ref() != Some(&descriptor.identity().remote_id)
        || !file.baseline.local.as_ref().is_some_and(|old| {
            (old.identity == file.local.identity
                || file.environment.local_replacement == Evidence::Known(true))
                && old.representation == file.local.representation
                && old.checksum == file.local.checksum
        })
        || !placeholder::matches(&file.local, &file.remote)
    {
        return Some(blocked(DecisionStatus::Unsupported, "Unassociated, copied or modified placeholders are never uploaded or used to assign identity."));
    }
    if !complete(file) {
        return Some(blocked(
            DecisionStatus::Defer,
            "Placeholder reconciliation requires complete current scope evidence.",
        ));
    }
    if file.environment.local_replacement == Evidence::Known(true) {
        return Some(metadata_plan(
            file,
            &file.local,
            &file.remote,
            OperationAction::ConfirmBaseline,
            validation,
            changeset,
        ));
    }
    let (
        Some(old_local),
        Some(old_remote),
        Some(item),
        Evidence::Known(remote_name),
        Evidence::Known(local_name),
    ) = (
        &file.baseline.local,
        &file.baseline.remote,
        &file.identity.item_id,
        &file.remote.name,
        &file.local.name,
    )
    else {
        return Some(blocked(
            DecisionStatus::Defer,
            "Placeholder identity and baseline evidence are incomplete.",
        ));
    };
    let Some(content_name) = local_name
        .strip_suffix(".dsync")
        .filter(|name| crate::projections::valid_name(name))
    else {
        return Some(blocked(
            DecisionStatus::Unsupported,
            "A placeholder rename must preserve its .dsync suffix.",
        ));
    };
    let expected_name = format!("{remote_name}.dsync");
    let local_rename = file.local.name != old_local.name;
    let remote_rename = file.remote.name != old_remote.name;
    let local_move = file.local.parent != old_local.parent;
    let remote_move = file.remote.parents != old_remote.parents;
    let authorized = conflicts::authorized(file);
    let prefer_local = file
        .prior_conflict
        .as_ref()
        .and_then(|c| c.resolution.as_ref())
        .is_some_and(|r| r.choice == crate::conflicts::ConflictChoice::KeepLocal);
    if !authorized
        && ((local_rename && remote_rename && local_name != &expected_name)
            || (local_move && remote_move && !parents_correspond(file)))
    {
        return Some(blocked(
            DecisionStatus::Conflict,
            "Concurrent placeholder location changes require conflict resolution.",
        ));
    }
    let mut operations = vec![];
    if local_name != &expected_name {
        let from_local = if authorized {
            prefer_local
        } else {
            local_rename
        };
        let action = if from_local {
            OperationAction::RenameRemote
        } else {
            OperationAction::RenameLocal
        };
        let Some(mut op) = operation_for(file, item.clone(), action, from_local) else {
            return Some(blocked(
                DecisionStatus::Defer,
                "Placeholder rename destination is unresolved.",
            ));
        };
        op.name = Some(if from_local {
            content_name.to_owned()
        } else {
            expected_name
        });
        operations.push(op);
    }
    if !parents_correspond(file) {
        let from_local = if authorized { prefer_local } else { local_move };
        let action = if from_local {
            OperationAction::MoveRemote
        } else {
            OperationAction::MoveLocal
        };
        let Some(op) = operation_for(file, item.clone(), action, from_local) else {
            return Some(blocked(
                DecisionStatus::Defer,
                "Placeholder move destination is unresolved or occupied.",
            ));
        };
        operations.push(op);
    }
    if operations.is_empty() && (!file.environment.on_demand || file.environment.materialize) {
        if remote_download_capability(file) != Evidence::Known(true)
            || !matches!(&file.remote.checksum, Evidence::Known(hash) if crate::providers::valid_checksum(hash))
            || !matches!(file.remote.size, Evidence::Known(_))
        {
            return Some(blocked(
                DecisionStatus::Defer,
                "Materialization requires permission and verified current remote content evidence.",
            ));
        }
        let Some(mut op) = operation_for(
            file,
            item.clone(),
            OperationAction::UpdateLocalContent,
            false,
        ) else {
            return Some(blocked(
                DecisionStatus::Defer,
                "Materialization destination is unresolved.",
            ));
        };
        op.action = OperationAction::Materialize;
        op.name = Some(remote_name.clone());
        operations.push(op);
    }
    if operations.is_empty() {
        if file.local.path != old_local.path
            || file.local.name != old_local.name
            || file.local.parent != old_local.parent
            || !crate::conflicts::remote_matches(&file.remote, old_remote)
        {
            return Some(metadata_plan(
                file,
                &file.local,
                &file.remote,
                OperationAction::ConfirmBaseline,
                validation,
                changeset,
            ));
        }
        return Some(blocked(
            DecisionStatus::NoOp,
            "Remote-only content matches its confirmed placeholder representation.",
        ));
    }
    for (index, op) in operations.iter_mut().enumerate() {
        if authorized {
            op.conflict_id = file.prior_conflict.as_ref().map(|c| c.id.clone());
        }
        op.step = index as u64 + 1;
        op.depends_on = if index == 0 {
            vec![]
        } else {
            vec![index as u64]
        };
    }
    let (execution, checks) = assess_execution(file, &operations);
    let ready = execution == ExecutionStatus::Executable;
    Some(decision(
        if ready {
            DecisionStatus::Ready
        } else {
            DecisionStatus::Defer
        },
        "Reconcile the placeholder or materialize through the verified transfer pipeline.",
        validation,
        changeset,
        if ready { operations } else { vec![] },
        execution,
        checks,
    ))
}
