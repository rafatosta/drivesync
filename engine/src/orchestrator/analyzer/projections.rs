//! Native references reconcile metadata by confirmed identity, never by document content.
use super::*;
use crate::{inventory::models::ProjectionKind, projections};
pub(super) fn analyze(
    file: &File,
    validation: Validation,
    changeset: Changeset,
) -> Option<Decision> {
    let projected = file.baseline.projection == Some(ProjectionKind::GoogleWorkspaceShortcut);
    if !projected && file.baseline.state == BaselineState::Synced {
        return None;
    }
    if !projections::workspace(&file.remote) && !projected {
        return None;
    }
    let blocked = |reason: &str, cause, status| {
        decision(
            status,
            reason,
            validation.clone(),
            changeset.clone(),
            vec![],
            ExecutionStatus::NotExecutable,
            vec![],
        )
        .with_cause(cause)
    };
    if !complete(file) {
        return Some(blocked(
            "Workspace projection requires complete current scope evidence.",
            Reason::IncompleteCoverage,
            DecisionStatus::Defer,
        ));
    }
    if !projections::workspace(&file.remote) {
        return Some(blocked(
            "The projection remote kind changed or is not fully observed.",
            Reason::RemoteKind,
            if matches!(file.remote.mime_type, Evidence::Known(_)) {
                DecisionStatus::Unsupported
            } else {
                DecisionStatus::Defer
            },
        ));
    }
    if file.baseline.state == BaselineState::NeverSynced {
        return Some(
            initial_remote_plan(file, validation.clone(), changeset.clone()).unwrap_or_else(|| {
                blocked(
                    "Workspace projection requires an empty slot and a confirmed parent.",
                    Reason::DestinationOrParent,
                    DecisionStatus::Defer,
                )
            }),
        );
    }
    if !projected {
        return Some(blocked(
            "Existing native replicas are not converted into Workspace projections.",
            Reason::Other,
            DecisionStatus::Unsupported,
        ));
    }
    let (Some(id), Some(old_local), Some(old_remote), Evidence::Known(name), Evidence::Known(mime)) = (
        &file.remote.id,
        &file.baseline.local,
        &file.baseline.remote,
        &file.remote.name,
        &file.remote.mime_type,
    ) else {
        return Some(blocked(
            "Projection evidence is incomplete.",
            Reason::ProjectionEvidence,
            DecisionStatus::Defer,
        ));
    };
    if projections::managed_legacy(file) {
        if file.remote.name != old_remote.name || file.remote.parents != old_remote.parents {
            return Some(blocked(
                "Legacy migration waits for unchanged associated remote metadata.",
                Reason::ProjectionEvidence,
                DecisionStatus::Defer,
            ));
        }
        let Some(target_name) = projections::local_name(name, mime) else {
            return Some(blocked(
                "Native reference destination cannot be represented.",
                Reason::Other,
                DecisionStatus::Unsupported,
            ));
        };
        let Some(item) = file.identity.item_id.clone() else {
            return Some(blocked(
                "Legacy migration requires Inventory identity.",
                Reason::Identity,
                DecisionStatus::Defer,
            ));
        };
        let Some(mut op) = operation_for(file, item, OperationAction::RenameLocal, false) else {
            return Some(blocked(
                "Legacy migration destination is unresolved or occupied.",
                Reason::DestinationOrParent,
                DecisionStatus::Defer,
            ));
        };
        if file.environment.destination_local_occupied != Evidence::Known(false) {
            return Some(blocked(
                "Legacy migration destination is occupied or unverified.",
                Reason::DestinationOrParent,
                DecisionStatus::Defer,
            ));
        }
        op.action = OperationAction::MigrateNativeReference;
        op.step = 1;
        if let Some(pre) = &mut op.preconditions {
            pre.destination_free = Evidence::Known(true);
        }
        op.name = Some(target_name);
        let (execution, checks) = assess_execution(file, std::slice::from_ref(&op));
        let ready = execution == ExecutionStatus::Executable;
        return Some(decision(
            if ready {
                DecisionStatus::Ready
            } else {
                DecisionStatus::Defer
            },
            "Migrate only verified managed HTML through staged publication and recoverable trash.",
            validation,
            changeset,
            if ready { vec![op] } else { vec![] },
            execution,
            checks,
        ));
    }
    if (file.local.identity != old_local.identity
        && file.environment.local_replacement != Evidence::Known(true))
        || !projections::content_matches(&file.local, id)
    {
        return Some(blocked(
            "Edited, replaced or absent local projections are preserved and never uploaded.",
            Reason::Other,
            DecisionStatus::Unsupported,
        ));
    }
    let expected_descriptor = crate::providers::google::workspace::reference(&file.identity, mime);
    if !matches!((&file.local.representation, expected_descriptor),
        (Evidence::Known(crate::placeholder::LocalRepresentation::NativeReference(actual)), Some(expected)) if actual.as_ref() == &expected)
    {
        return Some(blocked(
            "Native reference scope or category does not match its Inventory association.",
            Reason::Identity,
            DecisionStatus::Unsupported,
        ));
    }
    let Evidence::Known(local_name) = &file.local.name else {
        return Some(blocked(
            "Native reference name is unavailable.",
            Reason::Other,
            DecisionStatus::Defer,
        ));
    };
    let Some(logical_name) = crate::providers::google::workspace::logical_name(local_name, mime)
    else {
        return Some(blocked(
            "Native reference suffix must be preserved.",
            Reason::Other,
            DecisionStatus::Unsupported,
        ));
    };
    let Some(name) = projections::local_name(name, mime) else {
        return Some(blocked(
            "Projection name is not representable.",
            Reason::Other,
            DecisionStatus::Unsupported,
        ));
    };
    let corresponding = parents_correspond(file);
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
        && ((local_rename && remote_rename && local_name != &name)
            || (local_move && remote_move && !corresponding))
    {
        return Some(blocked(
            "Concurrent native-reference location changes require conflict resolution.",
            Reason::Other,
            DecisionStatus::Conflict,
        ));
    }
    let Some(item) = file.identity.item_id.clone() else {
        return Some(blocked(
            "Projection identity is missing.",
            Reason::Identity,
            DecisionStatus::Defer,
        ));
    };
    let mut operations = Vec::new();
    if file.local.name != Evidence::Known(name.clone()) {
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
                "Projection rename destination is unresolved.",
                Reason::DestinationOrParent,
                DecisionStatus::Defer,
            ));
        };
        op.name = Some(if from_local {
            logical_name.to_owned()
        } else {
            name
        });
        operations.push(op);
    }
    if !corresponding {
        let from_local = if authorized { prefer_local } else { local_move };
        let action = if from_local {
            OperationAction::MoveRemote
        } else {
            OperationAction::MoveLocal
        };
        let Some(op) = operation_for(file, item, action, from_local) else {
            return Some(blocked(
                "Projection move destination is unresolved or occupied.",
                Reason::DestinationOrParent,
                DecisionStatus::Defer,
            ));
        };
        operations.push(op);
    }
    if operations.is_empty() {
        if file.remote.version != old_remote.version
            || file.local.path != old_local.path
            || file.environment.local_replacement == Evidence::Known(true)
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
            "Workspace projection matches its confirmed remote metadata.",
            Reason::Other,
            DecisionStatus::NoOp,
        ));
    }
    for (i, op) in operations.iter_mut().enumerate() {
        if authorized {
            op.conflict_id = file.prior_conflict.as_ref().map(|c| c.id.clone());
        }
        op.step = i as u64 + 1;
        op.depends_on = if i == 0 { vec![] } else { vec![i as u64] };
    }
    let (execution, checks) = assess_execution(file, &operations);
    Some(decision(
        if execution == ExecutionStatus::Executable {
            DecisionStatus::Ready
        } else {
            DecisionStatus::Defer
        },
        "Update only the derived link location from verified remote metadata.",
        validation,
        changeset,
        if execution == ExecutionStatus::Executable {
            operations
        } else {
            vec![]
        },
        execution,
        checks,
    ))
}
