//! Admission for explicit deletion undo, bound to an existing unchanged baseline.
use super::*;
impl PersistingOperator {
    pub(super) fn validate_restoration(
        &self,
        r: &ExecuteOperationRequest,
        stored: &InventorySnapshot,
        context: Option<&ActivityContext>,
    ) -> Result<(), OperatorError> {
        if r.operation
            .deletion_refusal
            .as_ref()
            .is_none_or(|id| id.0.is_empty())
            || stored.baseline.state != BaselineState::Synced
        {
            return Err(filesystem::stale());
        }
        let (Some(local), Some(remote)) = (&stored.baseline.local, &stored.baseline.remote) else {
            return Err(filesystem::stale());
        };
        if local.state != FileState::Present
            || remote.state != FileState::Present
            || remote.trashed != Evidence::Known(false)
        {
            return Err(filesystem::stale());
        }
        if r.operation.action == OperationAction::ConfirmBaseline {
            return Ok(());
        }
        self.confirmed_parent_with_context(
            &match &r.local.parent {
                Evidence::Known(p) => p.clone(),
                _ => return Err(filesystem::stale()),
            },
            &match &r.remote.parents {
                Evidence::Known(p) => p.clone(),
                _ => return Err(filesystem::stale()),
            },
            context,
        )
        .ok_or_else(filesystem::stale)?;
        if r.operation.action == OperationAction::RestoreRemote {
            let mut retained = r.remote.clone();
            retained.state = FileState::Present;
            retained.trashed = Evidence::Known(false);
            if r.local.state != FileState::Present
                || r.remote.state != FileState::Absent
                || r.remote.trashed != Evidence::Known(true)
                || !crate::evidence::trash_local_matches(&r.local, local)
                || !crate::evidence::trash_source_matches(&retained, remote)
            {
                return Err(filesystem::stale());
            }
        } else {
            if r.local.state != FileState::Absent
                || !crate::evidence::trash_source_matches(&r.remote, remote)
            {
                return Err(filesystem::stale());
            }
            self.filesystem.confirm_scope_absence(
                local,
                &self.config.sync_root_id,
                &self.config.provider_id,
            )?;
        }
        Ok(())
    }
}
