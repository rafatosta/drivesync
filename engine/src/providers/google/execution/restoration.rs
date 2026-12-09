//! Conditional recovery from provider trash after an explicit deletion refusal.
use super::*;
use crate::inventory::models::{LocalState, RecoveryIssue};
impl GoogleOperator {
    fn retained_local(fs: &Filesystem, local: &LocalState) -> Result<LocalState, OperatorError> {
        if local.kind == Evidence::Known(FileKind::Directory) {
            fs.check_remote_source(OperationAction::CreateRemoteDirectory, local)
        } else {
            fs.check(local)
        }
    }
    async fn restoration_snapshot(
        &self,
        session: &GoogleSession,
        id: &RemoteId,
        local: &LocalState,
    ) -> Result<GoogleFileSnapshot, OperatorError> {
        if matches!(
            local.representation,
            Evidence::Known(crate::placeholder::LocalRepresentation::Placeholder(_))
        ) {
            Box::pin(self.snapshot_metadata(session, id)).await
        } else {
            Box::pin(self.snapshot(session, id)).await
        }
    }
    pub(super) async fn restore_remote(
        &self,
        config: &OperatorConfig,
        r: &ExecuteOperationRequest,
        fs: &Filesystem,
        session: &GoogleSession,
        journal: Option<&dyn ExecutionJournal>,
    ) -> Result<AppliedEffect, OperatorError> {
        let id = r
            .operation
            .remote_id
            .as_ref()
            .ok_or_else(filesystem::stale)?;
        let pre = r
            .operation
            .preconditions
            .as_ref()
            .ok_or_else(filesystem::stale)?;
        if r.local.state != FileState::Present
            || r.remote.state != FileState::Absent
            || r.remote.trashed != Evidence::Known(true)
        {
            return Err(filesystem::stale());
        }
        let local = Self::retained_local(fs, &r.local)?;
        Box::pin(self.within(session, id, &config.remote_root_id)).await?;
        Box::pin(self.trash_root(config, session)).await?;
        let snapshot = self.restoration_snapshot(session, id, &local).await?;
        if !snapshot
            .file
            .capabilities
            .as_ref()
            .is_some_and(|c| c.can_untrash == Some(true))
        {
            return Err(filesystem::stale());
        }
        let before = normalize(&snapshot.file);
        if !crate::conflicts::remote_matches(&before, &r.remote)
            || pre.observed_remote_version
                != match before.version {
                    Evidence::Known(v) => Some(v),
                    _ => None,
                }
        {
            return Err(filesystem::stale());
        }
        let parents = snapshot
            .file
            .parents
            .as_ref()
            .filter(|p| p.len() == 1)
            .ok_or_else(filesystem::stale)?;
        self.destination(
            session,
            config,
            &RemoteId(parents[0].0.clone()),
            snapshot
                .file
                .name
                .as_deref()
                .ok_or_else(filesystem::stale)?,
            Some(id),
        )
        .await?;
        let journal = journal.ok_or_else(filesystem::stale)?;
        journal.check_current()?;
        let record = journal.record();
        if record.root_identity != fs.root_identity()?
            || record.parent_identity != fs.operation_parent_identity(&r.operation)?
        {
            return Err(filesystem::stale());
        }
        Self::retained_local(fs, &r.local)?;
        activity::mutation(
            Phase::Dispatch,
            self.client.files_update_conditional(
                session,
                &FileId(id.0.clone()),
                GoogleFileWrite {
                    trashed: GooglePatch::Set(false),
                    ..Default::default()
                },
                FileUpdateOptions {
                    supports_all_drives: Some(true),
                    fields: Some(FieldMask(FIELDS.into())),
                    ..Default::default()
                },
                snapshot.etag.as_deref().ok_or_else(filesystem::stale)?,
            ),
        )
        .await
        .map_err(mutation_error)?;
        let after = self
            .restoration_snapshot(session, id, &local)
            .await
            .map_err(OperatorError::uncertain)?;
        let remote = normalize(&after.file);
        if !restored_matches(&remote, &before) {
            return Err(filesystem::stale().uncertain());
        }
        self.within(session, id, &config.remote_root_id)
            .await
            .map_err(OperatorError::uncertain)?;
        let local = Self::retained_local(fs, &r.local).map_err(OperatorError::uncertain)?;
        Ok(AppliedEffect {
            local: Some(local),
            remote: Some(remote),
            remote_id: Some(id.clone()),
            verified: true,
        })
    }
    pub(super) async fn recover_restoration(
        &self,
        config: &OperatorConfig,
        record: &RecoveryRecord,
        fs: &Filesystem,
        session: &GoogleSession,
    ) -> RecoveryAssessment {
        let Some(id) = record.command.remote_id.as_ref() else {
            return RecoveryAssessment::unknown(RecoveryIssue::MissingCommand);
        };
        let Ok(local) = Self::retained_local(fs, &record.local) else {
            return RecoveryAssessment::unknown(RecoveryIssue::SourceChanged);
        };
        if self
            .within(session, id, &config.remote_root_id)
            .await
            .is_err()
        {
            return RecoveryAssessment::unknown(RecoveryIssue::ParentChanged);
        }
        let Ok(snapshot) = self.restoration_snapshot(session, id, &local).await else {
            return RecoveryAssessment::unknown(RecoveryIssue::RemoteInconclusive);
        };
        let remote = normalize(&snapshot.file);
        if restored_matches(&remote, &record.remote) {
            RecoveryAssessment {
                outcome: ExecutionEffect::Applied,
                issue: None,
                effect: Some(AppliedEffect {
                    local: Some(local),
                    remote: Some(remote),
                    remote_id: Some(id.clone()),
                    verified: true,
                }),
            }
        } else if crate::conflicts::remote_matches(&remote, &record.remote) {
            Self::pending_conditional_write(record)
        } else {
            RecoveryAssessment::unknown(RecoveryIssue::SourceChanged)
        }
    }
}
fn restored_matches(current: &RemoteState, before: &RemoteState) -> bool {
    if current.state != FileState::Present
        || current.trashed != Evidence::Known(false)
        || !matches!((&current.version, &before.version), (Evidence::Known(a), Evidence::Known(b)) if a > b)
    {
        return false;
    }
    let mut expected = before.clone();
    expected.state = FileState::Present;
    expected.trashed = Evidence::Known(false);
    expected.version = current.version.clone();
    crate::conflicts::remote_matches(current, &expected)
}
