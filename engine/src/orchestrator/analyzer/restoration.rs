//! Undo a refused deletion without overwriting either replica or inventing convergence.
use super::*;
pub(super) fn analyze(file: &File, validation: Validation, changeset: Changeset) -> Decision {
    if complete(file) && file.baseline.state == BaselineState::Synced {
        if let (Some(local), Some(remote)) = (&file.baseline.local, &file.baseline.remote) {
            if file.local.state == FileState::Absent
                && crate::evidence::trash_source_matches(&file.remote, remote)
            {
                let mut original_replica = file.clone();
                original_replica.environment.on_demand = file.baseline.projection
                    == Some(crate::inventory::models::ProjectionKind::RemoteOnlyShortcut);
                if let Some(plan) =
                    initial_remote_plan(&original_replica, validation.clone(), changeset.clone())
                {
                    return plan;
                }
            }
            if file.local.state == FileState::Present
                && file.remote.state == FileState::Absent
                && file.remote.trashed == Evidence::Known(true)
                && crate::evidence::trash_local_matches(&file.local, local)
                && parents_correspond(file)
            {
                let mut retained = file.remote.clone();
                retained.state = FileState::Present;
                retained.trashed = Evidence::Known(false);
                if crate::evidence::trash_source_matches(&retained, remote) {
                    return metadata_plan(
                        file,
                        &file.local,
                        &file.remote,
                        OperationAction::RestoreRemote,
                        validation,
                        changeset,
                    );
                }
            }
        }
    }
    if complete(file) {
        let dimensions = conflicts::dimensions(file, &changeset);
        if !dimensions.is_empty() {
            return decision(
                DecisionStatus::Conflict,
                "Changed replicas require conflict review before deletion undo.",
                validation,
                changeset,
                vec![],
                ExecutionStatus::NotExecutable,
                vec![],
            )
            .with_dimensions(dimensions);
        }
    }
    decision(DecisionStatus::Defer, "Restoration waits for complete unchanged replicas, a free destination and restored parents.", validation, changeset, vec![], ExecutionStatus::NotExecutable, vec![]).with_cause(Reason::Parent)
}
